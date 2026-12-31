import { describe, expect, it } from "vite-plus/test";

import { type CommitNode, layoutCommitGraph } from "./commitGraphLayout";

const commit = (hash: string, ...parents: string[]): CommitNode => ({
  hash,
  shortHash: hash,
  parents,
  subject: hash,
  author: "",
  dateISO: "",
  refs: [],
  isHead: false,
});

describe("commit graph", () => {
  it("opens a lane for a merged branch and closes it at the common ancestor", () => {
    const { rows, step } = layoutCommitGraph([
      commit("merge", "main", "side"),
      commit("side", "base"),
      commit("main", "base"),
      commit("base"),
    ]);
    expect(
      rows.map(({ lane, incoming, passing, outgoing }) => ({ lane, incoming, passing, outgoing })),
    ).toEqual([
      { lane: 0, incoming: [], passing: [], outgoing: [0, 1] },
      { lane: 1, incoming: [1], passing: [0], outgoing: [1] },
      { lane: 0, incoming: [0], passing: [1], outgoing: [0] },
      { lane: 0, incoming: [0, 1], passing: [], outgoing: [] },
    ]);
    expect(step).toBe(14);
  });

  it("keeps many parallel lanes within the card", () => {
    const tips = Array.from({ length: 25 }, (_, index) => commit(`tip${index}`, `parent${index}`));
    const { rows, step } = layoutCommitGraph(tips);
    expect(rows.at(-1)?.lane).toBe(24);
    expect(step * 24).toBe(96);
  });
});
