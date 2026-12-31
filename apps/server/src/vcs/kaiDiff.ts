import * as DateTime from "effect/DateTime";
import * as Effect from "effect/Effect";
import * as Hash from "effect/Hash";
import type {
  ReviewDiffPreviewInput,
  ReviewDiffPreviewResult,
  ReviewDiffFileStat,
} from "@t3tools/contracts/review";
import type { KaiWorkspace } from "./KaiVcsDriver.ts";

export const kaiDiff = Effect.fn("ReviewService.kaiDiff")(function* (
  kai: KaiWorkspace,
  input: ReviewDiffPreviewInput,
) {
  const { files } = yield* kai.diff(input.commitSha);
  const requested = input.file ? [input.file] : input.files;
  const changes = files.filter((file) => !requested || requested.some((r) => r.path === file.path));
  const stats: ReviewDiffFileStat[] = changes.map((f) => ({
    path: f.path,
    previousPath: f.from || null,
    additions: f.added ?? 0,
    deletions: f.removed ?? 0,
    changeType:
      f.change === "added"
        ? "new"
        : f.change === "removed"
          ? "deleted"
          : f.change === "moved"
            ? "rename-changed"
            : "change",
  }));
  const diff = changes
    .map((f) => {
      const old = "a/" + (f.from || f.path),
        next = "b/" + f.path;
      const lines = [
        "diff --git " + old + " " + next,
        "--- " + (f.change === "added" ? "/dev/null" : old),
        "+++ " + (f.change === "removed" ? "/dev/null" : next),
      ];
      const rows = f.rows ?? [];
      for (let start = 0; start < rows.length;) {
        if (rows[start]!.skipped) {
          start++;
          continue;
        }
        let end = start;
        while (end < rows.length && !rows[end]!.skipped) end++;
        const chunk = rows.slice(start, end);
        const left = chunk.filter((row) => row.old),
          right = chunk.filter((row) => row.new);
        lines.push(
          "@@ -" +
            (left[0]?.old ?? 0) +
            "," +
            left.length +
            " +" +
            (right[0]?.new ?? 0) +
            "," +
            right.length +
            " @@",
        );
        for (const row of chunk)
          lines.push(
            (row.change === "added" ? "+" : row.change === "removed" ? "-" : " ") +
              (row.text ?? ""),
          );
        start = end;
      }
      return lines.join("\n") + "\n";
    })
    .join("");
  return {
    cwd: input.cwd,
    generatedAt: yield* DateTime.now,
    sources: changes.length
      ? [
          {
            id: input.commitSha ?? "working-tree",
            kind: input.commitSha ? "commit" : "working-tree",
            title: input.commitSha?.slice(0, 12) ?? "Working tree",
            baseRef: null,
            headRef: input.commitSha ?? null,
            diff: input.metadataOnly ? "" : diff,
            diffHash: String(Hash.string(diff)),
            patchesDeferred: !!input.metadataOnly,
            truncated: changes.some((f) => !!f.rows_cut),
            files: stats,
          },
        ]
      : [],
  } satisfies ReviewDiffPreviewResult;
});
