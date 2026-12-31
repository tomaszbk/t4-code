import * as Clock from "effect/Clock";
import * as DateTime from "effect/DateTime";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import * as Option from "effect/Option";
import * as Path from "effect/Path";
import * as Schema from "effect/Schema";
import {
  GitCommandError,
  type GitRunStackedActionInput,
  type GitRunStackedActionResult,
  type VcsCommitGraphInput,
  type VcsListRefsInput,
  type VcsStatusResult,
} from "@t3tools/contracts/git";
import { VcsUnsupportedOperationError } from "@t3tools/contracts/vcs";
import { withKaiLease } from "../workspace/workspaceLease.ts";
import * as VcsDriver from "./VcsDriver.ts";
import * as VcsProcess from "./VcsProcess.ts";

const text = Schema.optional(Schema.String);
const count = Schema.optional(Schema.Number);
const nullableCount = Schema.optional(Schema.NullOr(Schema.Number));
const file = Schema.Struct({
  path: Schema.String,
  from: text,
  change: Schema.String,
  added: count,
  removed: count,
  rows_cut: count,
  rows: Schema.optional(
    Schema.Array(
      Schema.Struct({ change: Schema.String, old: count, new: count, text, skipped: count }),
    ),
  ),
});
const files = Schema.Array(file);
const decodeDiff = Schema.decodeUnknownEffect(Schema.fromJsonString(Schema.Struct({ files })));
const decodeStatus = Schema.decodeUnknownEffect(
  Schema.fromJsonString(
    Schema.Struct({
      branch: Schema.String,
      ahead: nullableCount,
      behind: nullableCount,
      server: text,
      sync: text,
      files,
      working: Schema.optional(
        Schema.Struct({ revision: text, parents: Schema.optional(Schema.Array(Schema.String)) }),
      ),
    }),
  ),
);
const decodeBranches = Schema.decodeUnknownEffect(
  Schema.fromJsonString(
    Schema.Struct({
      branches: Schema.Array(Schema.Struct({ name: Schema.String, current: Schema.Boolean })),
      server: text,
    }),
  ),
);
const decodeLog = Schema.decodeUnknownEffect(
  Schema.fromJsonString(
    Schema.Array(
      Schema.Struct({
        revision: Schema.String,
        commit: text,
        description: text,
        author: text,
        created: count,
        written: count,
        working: Schema.optional(Schema.Boolean),
        parents: Schema.optional(Schema.Array(Schema.String)),
        branches: Schema.optional(Schema.Array(Schema.String)),
      }),
    ),
  ),
);
const decodeCommit = Schema.decodeUnknownEffect(
  Schema.fromJsonString(Schema.Struct({ revision: Schema.String, description: text })),
);
const busy =
  /another process holds the (?:workspace|branch)|\blocked\b|\b(?:branch_|workspace_)?busy\b/i;

export const make = Effect.gen(function* () {
  const fs = yield* FileSystem.FileSystem;
  const path = yield* Path.Path;
  const process = yield* VcsProcess.VcsProcess;
  const cache = new Map<string, { at: number; status: VcsStatusResult }>();
  const findRoot = Effect.fn("Kai.findRoot")(function* (cwd: string) {
    let folder = path.resolve(cwd);
    while (true) {
      const marker = yield* fs.stat(path.join(folder, ".kai")).pipe(Effect.option);
      if (Option.isSome(marker) && marker.value.type === "Directory")
        return yield* fs.realPath(folder).pipe(Effect.orElseSucceed(() => folder));
      const parent = path.dirname(folder);
      if (
        parent === folder ||
        (yield* fs.exists(path.join(folder, ".git")).pipe(Effect.orElseSucceed(() => false)))
      )
        return null;
      folder = parent;
    }
  });
  const unsupported = () =>
    Effect.fail(
      new VcsUnsupportedOperationError({
        kind: "kai",
        operation: "Kai",
        detail: "Kai does not support this Git operation.",
      }),
    );
  const driver = VcsDriver.VcsDriver.of({
    detectRepository: Effect.fn("Kai.detectRepository")(function* (cwd) {
      const rootPath = yield* findRoot(cwd);
      return rootPath
        ? {
            kind: "kai" as const,
            rootPath,
            metadataPath: path.join(rootPath, ".kai"),
            freshness: {
              source: "live-local" as const,
              observedAt: yield* DateTime.now,
              expiresAt: Option.none<DateTime.Utc>(),
            },
          }
        : null;
    }),
    execute: unsupported,
    isInsideWorkTree: Effect.fn("Kai.isInsideWorkTree")((cwd) =>
      findRoot(cwd).pipe(Effect.map((root) => root !== null)),
    ),
    listWorkspaceFiles: unsupported,
    filterIgnoredPaths: unsupported,
    initRepository: unsupported,
    listRemotes: Effect.fn("Kai.listRemotes")(function* () {
      return {
        remotes: [],
        freshness: {
          source: "live-local" as const,
          observedAt: yield* DateTime.now,
          expiresAt: Option.none<DateTime.Utc>(),
        },
      };
    }),
    checkpoints: {
      captureCheckpoint: unsupported,
      captureHeadCheckpoint: unsupported,
      resolveCleanHead: unsupported,
      hasCheckpointRef: unsupported,
      copyCheckpointRef: unsupported,
      copyCheckpointRefIfUnchanged: unsupported,
      restoreCheckpoint: unsupported,
      saveIndex: () => Effect.succeed(Effect.void),
      diffCheckpoints: unsupported,
      listAuthoredPaths: unsupported,
      deleteCheckpointRefs: unsupported,
    },
  });
  const workspace = (cwd: string) => {
    const error = (command: string, detail: string) =>
      new GitCommandError({ operation: "Kai." + command, command: "kai " + command, cwd, detail });
    const run = Effect.fn("Kai.run")(function* (command: string, ...args: string[]) {
      for (let attempt = 0; ; attempt++) {
        const output = yield* process
          .run({
            cwd,
            command: "kai",
            operation: "Kai." + command,
            args: [command, ...args],
            allowNonZeroExit: true,
            maxOutputBytes: 8_000_000,
          })
          .pipe(
            Effect.mapError(() =>
              error(command, "Could not run Kai. Check the Kai installation and workspace."),
            ),
          );
        if (output.exitCode === 0 && !output.stdoutTruncated) return output.stdout;
        if (!busy.test(output.stderr + "\n" + output.stdout))
          return yield* error(command, "Kai could not complete the " + command + " operation.");
        if (attempt === 2)
          return yield* error(command, "The Kai workspace is busy. Try again shortly.");
        yield* Effect.sleep(50 * (attempt + 1));
      }
    });
    const invalid = () => error("read", "Unexpected response from Kai.");
    const readDiff = (stats: boolean, revision?: string) =>
      run("diff", ...(revision ? [revision] : []), ...(stats ? ["--stat"] : []), "--json").pipe(
        Effect.flatMap((raw) => decodeDiff(raw).pipe(Effect.mapError(invalid))),
      );
    const readStatus = Effect.fn("Kai.readStatus")(function* () {
      const st = yield* decodeStatus(yield* run("status", "--json")).pipe(Effect.mapError(invalid));
      const changes = st.files.length ? (yield* readDiff(true)).files : st.files;
      const entries = changes.map((f) => ({
        path: f.path,
        insertions: f.added ?? 0,
        deletions: f.removed ?? 0,
      }));
      const linked = Boolean(st.server || (st.sync && st.sync !== "unlinked"));
      const headSha = st.working?.parents?.[0] ?? st.working?.revision;
      const status: VcsStatusResult = {
        vcsKind: "kai",
        isRepo: true,
        hasPrimaryRemote: linked,
        isDefaultRef: st.branch === "main",
        refName: st.branch || null,
        ...(headSha ? { headSha } : {}),
        hasWorkingTreeChanges: entries.length > 0,
        workingTree: {
          rootPath: cwd,
          files: entries,
          insertions: entries.reduce((n, f) => n + f.insertions, 0),
          deletions: entries.reduce((n, f) => n + f.deletions, 0),
        },
        hasUpstream: linked,
        aheadCount: st.ahead ?? 0,
        behindCount: st.behind ?? 0,
        pr: null,
      };
      cache.set(cwd, { status, at: yield* Clock.currentTimeMillis });
      if (cache.size > 128) cache.delete(cache.keys().next().value!);
      return status;
    });
    const status = () =>
      withKaiLease(
        cwd,
        Effect.gen(function* () {
          const cached = cache.get(cwd);
          const age = (yield* Clock.currentTimeMillis) - (cached?.at ?? 0);
          if (cached && age < 250) return cached.status;
          if (!cached || age >= 30_000) return yield* readStatus();
          return yield* readStatus().pipe(
            Effect.catchIf(
              (e) => busy.test(e.detail),
              () => Effect.succeed(cached.status),
            ),
          );
        }),
      );
    const graph = Effect.fn("Kai.graph")(function* ({ limit, offset }: VcsCommitGraphInput) {
      const state = yield* status();
      const raw = yield* withKaiLease(cwd, run("log", "-n", String(offset + limit + 1), "--json"));
      const rows = yield* decodeLog(raw).pipe(Effect.mapError(invalid));
      return {
        vcsKind: "kai" as const,
        repoName: path.basename(cwd),
        branch: state.refName ?? "",
        ahead: state.aheadCount,
        behind: state.behindCount,
        hasMore: rows.length > offset + limit,
        commits: rows.slice(offset, offset + limit).map((r) => ({
          hash: r.revision,
          shortHash: r.commit || r.revision.slice(0, 8),
          parents: r.parents ?? [],
          subject: r.description?.trim().split("\n")[0] || (r.working ? "Working copy" : ""),
          author: r.author ?? "",
          dateISO:
            r.created || r.written
              ? DateTime.formatIso(DateTime.makeUnsafe(r.created || r.written!))
              : "",
          refs: r.branches ?? [],
          isHead: r.working ?? false,
        })),
      };
    });
    const refs = Effect.fn("Kai.refs")(function* (input: VcsListRefsInput) {
      const data = yield* decodeBranches(yield* withKaiLease(cwd, run("branch", "--json"))).pipe(
        Effect.mapError(invalid),
      );
      const branches = data.branches.filter(
        (b) =>
          input.refKind !== "remote" &&
          b.name.toLowerCase().includes(input.query?.toLowerCase() ?? ""),
      );
      const start = input.cursor ?? 0,
        end = start + (input.limit ?? 100);
      return {
        isRepo: true,
        isAtRepositoryRoot: path.resolve(input.cwd) === cwd,
        hasPrimaryRemote: !!data.server,
        totalCount: branches.length,
        nextCursor: end < branches.length ? end : null,
        refs: branches.slice(start, end).map((b) => ({
          name: b.name,
          current: b.current,
          isDefault: b.name === "main",
          worktreePath: null,
        })),
      };
    });
    const mutate = <A>(effect: Effect.Effect<A, GitCommandError>) =>
      withKaiLease(
        cwd,
        effect.pipe(
          Effect.ensuring(
            Effect.sync(() => {
              cache.delete(cwd);
            }),
          ),
        ),
      );
    const checkout = (refName: string, create: boolean, switchRef = true) =>
      mutate(
        Effect.gen(function* () {
          if (refName.startsWith("-")) return yield* error("branch", "Invalid Kai branch name.");
          const previous = create && !switchRef ? (yield* readStatus()).refName : null;
          yield* create ? run("branch", refName, "--here") : run("switch", refName);
          // `kai branch --here` checks out the new branch in-place without creating a separate CoW folder.
          if (previous) yield* run("switch", previous);
          return { refName };
        }),
      );
    const pull = () =>
      mutate(
        Effect.gen(function* () {
          const refName = (yield* readStatus()).refName;
          if (!refName) return yield* error("pull", "Switch to a branch first.");
          yield* run("pull", "--json");
          return { status: "pulled" as const, refName, upstreamRef: refName };
        }),
      );
    const action = (
      input: GitRunStackedActionInput,
    ): Effect.Effect<GitRunStackedActionResult, GitCommandError> =>
      mutate(
        Effect.gen(function* () {
          if (input.featureBranch || input.action.includes("pr"))
            return yield* error("commit", "Use a Kai branch or proposal for this operation.");
          const state = yield* readStatus();
          if (input.expectedBranch && input.expectedBranch !== state.refName)
            return yield* error("commit", "The current branch changed.");
          const paths = input.filePaths ?? [];
          if (
            paths.some(
              (p) => p.startsWith("-") || !state.workingTree.files.some((file) => file.path === p),
            )
          )
            return yield* error("commit", "Select changed paths in this workspace.");
          // Paths select a split commit. Kai rejects a split with nothing left over.
          const selected = new Set(paths);
          const split = state.workingTree.files.every((file) => selected.has(file.path))
            ? []
            : paths;
          const commit = input.action !== "push";
          const push = input.action !== "commit";
          const message = input.commitMessage ?? "Update workspace";
          const result = commit
            ? yield* decodeCommit(yield* run("commit", "-m", message, ...split, "--json")).pipe(
                Effect.mapError(invalid),
              )
            : null;
          if (push) yield* run("push", "--json");
          return {
            action: input.action,
            branch: { status: "skipped_not_requested" as const },
            commit: result
              ? {
                  status: "created" as const,
                  commitSha: result.revision,
                  subject: message.split("\n")[0]!,
                }
              : { status: "skipped_not_requested" as const },
            push: { status: push ? ("pushed" as const) : ("skipped_not_requested" as const) },
            pr: { status: "skipped_not_requested" as const },
            toast: {
              title: push ? "Pushed changes" : "Created commit",
              cta: { kind: "none" as const },
            },
          };
        }),
      );
    return {
      status,
      graph,
      refs,
      checkout,
      pull,
      action,
      diff: (revision?: string) =>
        revision && !/^[0-9a-f]{8,64}$/i.test(revision)
          ? Effect.fail(error("diff", "Invalid Kai revision."))
          : withKaiLease(cwd, readDiff(false, revision)),
    };
  };
  return { driver, workspace };
});
export type KaiWorkspace = ReturnType<Effect.Success<typeof make>["workspace"]>;
