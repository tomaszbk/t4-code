import { describe, expect, it } from "vite-plus/test";

import { annotatePrompt } from "./nativeAnnotate";

const references = new Map([
  ["mark-1.png", { kind: "image", contextId: "image_a", label: "mark-1.png" } as const],
  ["mark-2.png", { kind: "image", contextId: "image_b", label: "mark-2.png" } as const],
]);

describe("notes for the composer", () => {
  it("puts T3's own image references inside the sentences", () => {
    const prompt = annotatePrompt(
      [
        { file: "mark-1.png" },
        { text: " Doble clic. Mal. " },
        { file: "mark-2.png" },
        { text: " Y estos." },
      ],
      references,
    );
    expect(prompt.split("\n")).toHaveLength(1);
    expect(prompt.replace(/\S*image_a\S*/, "A").replace(/\S*image_b\S*/, "B")).toBe(
      "A Doble clic. Mal. B Y estos.",
    );
  });

  it("leaves out a file that was not attached", () => {
    expect(
      annotatePrompt([{ text: "Mirá " }, { file: "clip-1.mp4" }, { text: " esto." }], references),
    ).toBe("Mirá esto.");
  });
});
