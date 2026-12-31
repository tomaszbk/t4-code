import type {
  CommitGraphNode,
  VcsCommitGraphInput,
  VcsCommitGraphResult,
} from "@t3tools/contracts/git";
import * as Effect from "effect/Effect";
import type { GitVcsDriver } from "./GitVcsDriver.ts";

export const gitCommitGraph = Effect.fn("ReviewService.gitCommitGraph")(function* (
  git: GitVcsDriver["Service"],
  { cwd, offset, limit }: VcsCommitGraphInput,
  repoName: string,
) {
  const exec = (args: string[]) =>
    git.execute({
      cwd,
      operation: "ReviewService.gitCommitGraph",
      args,
      maxOutputBytes: 4_000_000,
    });
  const { stdout } = yield* exec([
    "--no-optional-locks",
    "status",
    "--porcelain=v2",
    "--branch",
    "-uno",
    "--ignore-submodules=all",
  ]);
  const branch = /^# branch.head (.+)$/m.exec(stdout)?.[1] ?? "";
  const head = /^# branch.oid (.+)$/m.exec(stdout)?.[1];
  const counts = /^# branch.ab \+(\d+) -(\d+)$/m.exec(stdout);
  const commits: CommitGraphNode[] = [];
  if (head && head !== "(initial)") {
    const log = yield* exec([
      "log",
      "--topo-order",
      "--parents",
      "--decorate=short",
      "--no-show-signature",
      "--no-color",
      "-z",
      "--format=%H%x00%h%x00%P%x00%s%x00%an%x00%aI%x00%D",
      "--skip=" + offset,
      "-n",
      String(limit + 1),
      head,
      "--",
    ]);
    const fields = log.stdout.split("\0");
    for (let i = 0; i + 6 < fields.length; i += 7) {
      const hash = fields[i]!;
      commits.push({
        hash,
        shortHash: fields[i + 1]!,
        parents: fields[i + 2]!.split(" ").filter(Boolean),
        subject: fields[i + 3]!,
        author: fields[i + 4]!,
        dateISO: fields[i + 5]!,
        refs: fields[i + 6]!.split(", ")
          .map((s) => s.replace(/^HEAD -> /, ""))
          .filter((s) => s && s !== "HEAD"),
        isHead: hash === head,
      });
    }
  }
  return {
    vcsKind: "git",
    repoName,
    branch,
    ahead: Number(counts?.[1] ?? 0),
    behind: Number(counts?.[2] ?? 0),
    commits: commits.slice(0, limit),
    hasMore: commits.length > limit,
  } satisfies VcsCommitGraphResult;
});
