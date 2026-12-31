import { describe, expect, it } from "vite-plus/test";

import { DEFAULT_STORED_SIDEBAR_ROW_LAYOUT, sidebarRowLayoutProblem } from "./sidebarRowLayout.ts";

describe("sidebarRowLayoutProblem", () => {
  it.each([
    [{ ...DEFAULT_STORED_SIDEBAR_ROW_LAYOUT, side: [] }, '"side" is not a line'],
    [{ ...DEFAULT_STORED_SIDEBAR_ROW_LAYOUT, keep: ["bottom,middle"] }, "`keep` must be"],
    [
      {
        ...DEFAULT_STORED_SIDEBAR_ROW_LAYOUT,
        bottom: ["title:bold", "spacer", "agents"],
      },
      'not "bold"',
    ],
    [{ ...DEFAULT_STORED_SIDEBAR_ROW_LAYOUT, middle: ["time"] }, '"time" appears more'],
    [
      {
        ...DEFAULT_STORED_SIDEBAR_ROW_LAYOUT,
        bottom: ["spacer", "agents"],
        hidden: [
          "title",
          "environment:wide",
          "branch:wide",
          "terminals",
          "subagents",
          "pullRequest",
          "issues",
        ],
      },
      "title cannot",
    ],
    [{ ...DEFAULT_STORED_SIDEBAR_ROW_LAYOUT, hidden: [] }, "Missing: environment"],
    [{ ...DEFAULT_STORED_SIDEBAR_ROW_LAYOUT, middle: Array(7).fill("spacer") }, "at most 6"],
  ])("refuses %j", (layout, problem) => {
    expect(sidebarRowLayoutProblem(layout)).toContain(problem);
  });
});
