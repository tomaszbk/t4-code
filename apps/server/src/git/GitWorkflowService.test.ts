import { gitCommitGraph } from "../vcs/commitGraph.ts";
import { kaiDiff } from "../vcs/kaiDiff.ts";
import * as Kai from "../vcs/KaiVcsDriver.ts";
import { assert, it } from "@effect/vitest";
import * as Deferred from "effect/Deferred";
import * as Effect from "effect/Effect";
import * as Fiber from "effect/Fiber";
import * as Layer from "effect/Layer";
import * as Path from "effect/Path";

import * as NodeCrypto from "@effect/platform-node/NodeCrypto";
import * as NodeServices from "@effect/platform-node/NodeServices";
import * as HostProcess from "@t3tools/shared/HostProcess";
import * as FileSystem from "effect/FileSystem";
import * as ChildProcess from "effect/process/ChildProcess";
import * as ChildProcessSpawner from "effect/process/ChildProcessSpawner";
import * as TestClock from "effect/testing/TestClock";

import * as ServerConfig from "../config.ts";
import * as VcsProcess from "../vcs/VcsProcess.ts";
import * as GitWorkflowService from "./GitWorkflowService.ts";
import * as GitVcsDriver from "../vcs/GitVcsDriver.ts";
import * as VcsDriverRegistry from "../vcs/VcsDriverRegistry.ts";

const layerGitWorkflow = (platformLayer: Layer.Layer<never> = Layer.empty) =>
  GitWorkflowService.layerGitOnly.pipe(
    Layer.provide(VcsDriverRegistry.layer),
    Layer.provideMerge(GitVcsDriver.layer),
    Layer.provideMerge(VcsProcess.layer),
    Layer.provideMerge(
      ServerConfig.layerTest(process.cwd(), { prefix: "t3-git-workflow-" }).pipe(
        Layer.provide(Layer.mergeAll(NodeServices.layer, NodeCrypto.layer)),
      ),
    ),
    Layer.provideMerge(platformLayer),
    Layer.provideMerge(Layer.mergeAll(NodeServices.layer, NodeCrypto.layer)),
  );

it.layer(Layer.mergeAll(NodeServices.layer, NodeCrypto.layer))("GitWorkflowService", (it) => {
  it.effect("pages Git history without losing parents, decorations or an unborn branch", () =>
    Effect.gen(function* () {
      const fs = yield* FileSystem.FileSystem;
      const cwd = yield* fs.makeTempDirectoryScoped({ prefix: "t4-graph-" });
      const git = yield* GitVcsDriver.GitVcsDriver;
      const run = (...args: string[]) => git.execute({ cwd, args, operation: "test.graph" });
      const page = (offset: number) => gitCommitGraph(git, { cwd, offset, limit: 1 }, "example");
      yield* run("init", "-b", "main");
      assert.deepEqual((yield* page(0)).commits, []);
      for (const title of ["base", "second | nombre"])
        yield* run(
          "-c",
          "user.name=Testing",
          "-c",
          "user.email=test@example.org",
          "commit",
          "--allow-empty",
          "-m",
          title,
        );
      yield* run("tag", "v1");
      const first = yield* page(0);
      const second = yield* page(1);
      assert.equal(first.branch, "main");
      assert.equal(first.hasMore, true);
      assert.equal(second.hasMore, false);
      assert.equal(first.commits[0]?.subject, "second | nombre");
      assert.equal(first.commits[0]?.isHead, true);
      assert.include(first.commits[0]!.refs, "tag: v1");
      assert.deepEqual(first.commits[0]?.parents, [second.commits[0]!.hash]);
      assert.equal(second.commits[0]?.isHead, false);
    }).pipe(Effect.scoped, Effect.provide(layerGitWorkflow())),
  );

  it.effect("routes Kai actions, history and working changes to the same workspace", () =>
    Effect.gen(function* () {
      const fs = yield* FileSystem.FileSystem;
      const path = yield* Path.Path;
      const cwd = yield* fs.makeTempDirectoryScoped({ prefix: "t4-kai-" });
      yield* fs.makeDirectory(path.join(cwd, ".kai"));
      yield* fs.makeDirectory(path.join(cwd, "src"));
      const calls: string[][] = [];
      const files = [
        {
          path: "note",
          change: "modified",
          added: 1,
          removed: 1,
          rows: [
            { change: "removed", text: "old", old: 1, new: 0 },
            { change: "added", text: "new", old: 0, new: 1 },
          ],
        },
      ];
      const replies: Record<string, unknown> = {
        status: { branch: "main", ahead: 2, behind: 1, server: "example", files },
        diff: { files },
        log: [
          { revision: "working", parents: ["rev1"], working: true },
          { revision: "rev1", commit: "id1", description: "First", branches: ["main"] },
        ],
        branch: {
          branches: [
            { name: "main", current: true },
            { name: "other", current: false },
          ],
        },
        commit: { revision: "new" },
        switch: {},
        push: {},
        pull: {},
      };
      const adapter = yield* Kai.make.pipe(
        Effect.provideService(VcsProcess.VcsProcess, {
          run: (input) =>
            Effect.sync(() => {
              assert.equal(input.command, "kai");
              calls.push([...input.args]);
              return {
                stdout: JSON.stringify(replies[input.args[0]!] ?? {}),
                stderr: "",
                exitCode: ChildProcessSpawner.ExitCode(0),
                stdoutTruncated: false,
                stderrTruncated: false,
              };
            }),
        }),
      );
      const handle = yield* adapter.driver.detectRepository(path.join(cwd, "src"));
      assert.equal(handle?.kind, "kai");
      const kai = adapter.workspace(handle!.rootPath);
      const graph = yield* kai.graph({ cwd, offset: 0, limit: 1 });
      assert.equal(graph.hasMore, true);
      assert.deepEqual(graph.commits[0]?.parents, ["rev1"]);
      assert.equal(graph.commits[0]?.subject, "Working copy");
      assert.equal(graph.ahead, 2);
      const preview = yield* kaiDiff(kai, { cwd });
      assert.include(preview.sources[0]!.diff, "-old\n+new");
      assert.equal((yield* kai.refs({ cwd, limit: 1 })).nextCursor, 1);
      yield* kai.checkout("topic", true, false);
      yield* kai.pull();
      const result = yield* kai.action({
        actionId: "test",
        cwd,
        action: "commit_push",
        commitMessage: "Edit",
        filePaths: ["note"],
      });
      assert.equal(result.commit.commitSha, "new");
      assert.deepEqual(
        calls.filter(([name]) => !["status", "log", "diff"].includes(name!)),
        [
          ["branch", "--json"],
          ["branch", "topic", "--here"],
          ["switch", "main"],
          ["pull", "--json"],
          ["commit", "-m", "Edit", "--json"],
          ["push", "--json"],
        ],
      );
    }).pipe(Effect.scoped),
  );

  it.effect(
    "serializes Kai reads and reuses only recent status after the third busy response",
    () =>
      Effect.gen(function* () {
        let calls = 0;
        let active = 0;
        let peak = 0;
        const adapter = yield* Kai.make.pipe(
          Effect.provideService(VcsProcess.VcsProcess, {
            run: () =>
              Effect.gen(function* () {
                peak = Math.max(peak, ++active);
                yield* Effect.yieldNow;
                active--;
                const reason = [
                  "",
                  "another process holds the branch",
                  '{"error":"branch_busy"}',
                  "busy",
                  "unrelated",
                ][calls++]!;
                return {
                  exitCode: ChildProcessSpawner.ExitCode(reason ? 1 : 0),
                  stdout: reason ? "" : '{"branch":"main","ahead":null,"behind":null,"files":[]}',
                  stderr: reason,
                  stdoutTruncated: false,
                  stderrTruncated: false,
                };
              }),
          }),
        );
        const kai = adapter.workspace("test");
        const [initial] = yield* Effect.all([kai.status(), kai.status()], {
          concurrency: "unbounded",
        });
        assert.equal(peak, 1);
        assert.equal(calls, 1);
        yield* TestClock.adjust(500);
        const read = yield* kai.status().pipe(Effect.forkChild);
        yield* TestClock.adjust(200);
        assert.deepEqual(yield* Fiber.join(read), initial);
        assert.equal(calls, 4);
        assert.equal((yield* kai.status().pipe(Effect.flip))._tag, "GitCommandError");
      }),
  );

  it.effect("finds a name among the refs of every namespace", () =>
    Effect.gen(function* () {
      const fileSystem = yield* FileSystem.FileSystem;
      const cwd = yield* fileSystem.makeTempDirectoryScoped({ prefix: "t3-ref-named-" });
      const workflow = yield* GitWorkflowService.GitWorkflowService;
      const driver = yield* GitVcsDriver.GitVcsDriver;
      for (const args of [
        ["init", "-b", "main"],
        ["-c", "user.email=t@t", "-c", "user.name=t", "commit", "--allow-empty", "-m", "init"],
        ["update-ref", "refs/remotes/upstream/feature/topic", "HEAD"],
        ["symbolic-ref", "refs/remotes/origin/alias", "refs/heads/main"],
        ["update-ref", "refs/mirror/origin/mirrored", "HEAD"],
      ]) {
        yield* driver.execute({ operation: "test.setupRepo", cwd, args });
      }
      const found = yield* Effect.forEach(
        ["main", "feature/topic", "alias", "mirrored", "t3/renamed", "feature/*"],
        (refName) => workflow.hasRefNamed({ cwd, refName }),
      );
      assert.deepEqual(found, [true, true, true, true, false, false]);
    }).pipe(Effect.scoped, Effect.provide(layerGitWorkflow())),
  );

  // Status polls on a WSL drive mount relax the stat check while the index refresh runs.
  it.effect.skipIf(HostProcess.Platform.defaultValue() === "win32")(
    "shows a WSL drive checkout's hidden edit once a slow refresh finishes, and never pulls over it",
    () =>
      Effect.gen(function* () {
        const fileSystem = yield* FileSystem.FileSystem;
        const remote = yield* fileSystem.makeTempDirectoryScoped({ prefix: "t3-wsl-remote-" });
        const mountPoint = yield* fileSystem.realPath(
          yield* fileSystem.makeTempDirectoryScoped({ prefix: "t3-wsl-drive-" }),
        );
        // The first refresh is held until released; any later one counts as slow and never ends.
        const refreshHeld = yield* Deferred.make<void>();
        const releaseRefresh = yield* Deferred.make<void>();
        const laterRefreshStarted = yield* Deferred.make<void>();
        const testDone = yield* Deferred.make<void>();
        let refreshes = 0;
        let released = false;
        const holdRefreshes = Layer.effect(
          ChildProcessSpawner.ChildProcessSpawner,
          Effect.map(ChildProcessSpawner.ChildProcessSpawner, (delegate) =>
            ChildProcessSpawner.make((command) =>
              Effect.map(delegate.spawn(command), (handle) => {
                if (!ChildProcess.isStandardCommand(command) || !command.args.includes("--refresh"))
                  return handle;
                const hold =
                  ++refreshes === 1
                    ? Deferred.succeed(refreshHeld, undefined).pipe(
                        Effect.andThen(Deferred.await(releaseRefresh)),
                      )
                    : released
                      ? Deferred.succeed(laterRefreshStarted, undefined).pipe(
                          Effect.andThen(Deferred.await(testDone)),
                        )
                      : Effect.void;
                return ChildProcessSpawner.makeHandle({
                  ...handle,
                  exitCode: hold.pipe(Effect.andThen(handle.exitCode)),
                });
              }),
            ),
          ),
        );
        const onWslDrive = Layer.mergeAll(
          holdRefreshes,
          Layer.succeed(HostProcess.Platform, "linux"),
          Layer.effect(
            FileSystem.FileSystem,
            Effect.map(FileSystem.FileSystem, (delegate) => ({
              ...delegate,
              readFileString: (path: string, encoding?: string) =>
                path === "/proc/self/mountinfo"
                  ? Effect.succeed(
                      [
                        "1 0 8:32 / / rw,relatime - ext4 /dev/sdc rw",
                        `2 1 0:52 / ${mountPoint} rw - 9p C:\\134 rw,aname=drvfs;path=C:\\`,
                      ].join("\n"),
                    )
                  : delegate.readFileString(path, encoding),
            })),
          ),
        ).pipe(Layer.provide(Layer.mergeAll(NodeServices.layer, NodeCrypto.layer)));

        yield* Effect.gen(function* () {
          const driver = yield* GitVcsDriver.GitVcsDriver;
          const workflow = yield* GitWorkflowService.GitWorkflowService;
          const path = yield* Path.Path;
          const git = (cwd: string, args: ReadonlyArray<string>) =>
            driver
              .execute({
                operation: "test.setupRepo",
                cwd,
                args: ["-c", "user.email=t@t", "-c", "user.name=t", ...args],
              })
              .pipe(Effect.map((result) => result.stdout.trim()));
          const cwd = path.join(mountPoint, "repo");
          const assetPath = path.join(cwd, "asset.txt");
          yield* git(remote, ["init", "--bare", "-b", "main"]);
          yield* git(mountPoint, ["init", "-b", "main", "repo"]);
          // The host's own Git config may already relax the stat check; pin Git's default.
          yield* git(cwd, ["config", "core.checkStat", "default"]);
          yield* git(cwd, ["config", "core.trustctime", "true"]);
          yield* fileSystem.writeFileString(assetPath, "original\n");
          // An mtime older than the index keeps Git's racy-entry check from reading the file anyway.
          yield* fileSystem.utimes(assetPath, 1, 1);
          yield* git(cwd, ["add", "."]);
          yield* git(cwd, ["commit", "-m", "asset"]);
          yield* git(cwd, ["remote", "add", "origin", remote]);
          yield* git(cwd, ["commit", "--allow-empty", "-m", "upstream"]);
          yield* git(cwd, ["push", "-u", "origin", "main"]);
          yield* git(cwd, ["reset", "--keep", "HEAD~1"]);
          const head = yield* git(cwd, ["rev-parse", "HEAD"]);
          // Same size and mtime, new inode and contents.
          yield* fileSystem.writeFileString(`${assetPath}.copy`, "modified\n");
          yield* fileSystem.utimes(`${assetPath}.copy`, 1, 1);
          yield* fileSystem.rename(`${assetPath}.copy`, assetPath);

          const poll = yield* driver
            .statusDetailsLocal(cwd, { includeNumstat: false })
            .pipe(Effect.forkChild);
          yield* Deferred.await(refreshHeld);
          yield* TestClock.adjust("3 seconds");
          assert.isFalse((yield* Fiber.join(poll)).hasWorkingTreeChanges);

          assert.equal(yield* workflow.autoPullDefaultBranch(cwd, "main"), "working-tree-changes");
          assert.equal(yield* git(cwd, ["rev-parse", "HEAD"]), head);

          // The refresh leaves the dirty entry stale, so the index stays byte for byte the same.
          released = true;
          yield* Deferred.succeed(releaseRefresh, undefined);
          for (const _ of [1, 2]) {
            const status = yield* Effect.raceFirst(
              driver.statusDetailsLocal(cwd),
              Deferred.await(laterRefreshStarted).pipe(
                Effect.andThen(Effect.die("a poll waited on another timed index refresh")),
              ),
            );
            assert.deepStrictEqual(status.workingTree.files, [
              { path: "asset.txt", insertions: 1, deletions: 1 },
            ]);
          }
        }).pipe(
          Effect.ensuring(
            Deferred.succeed(releaseRefresh, undefined).pipe(
              Effect.andThen(Deferred.succeed(testDone, undefined)),
            ),
          ),
          Effect.provide(layerGitWorkflow(onWslDrive)),
        );
      }).pipe(Effect.scoped),
  );
});
