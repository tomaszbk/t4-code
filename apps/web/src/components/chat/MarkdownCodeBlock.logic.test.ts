import { describe, expect, it } from "vite-plus/test";

import { markdownTree } from "../../markdown/wordsHast";
import {
  extractFenceNotify,
  extractFenceTitle,
  formatShellNotifyMessage,
  isClosedCodeFence,
  wrapNotifyShellCommand,
} from "./MarkdownCodeBlock.logic";

describe("isClosedCodeFence", () => {
  it.each(["\n"])("tells closed from unclosed fences with %j line endings", (eol) => {
    for (const closed of [false, true]) {
      const source = ["```sh", "echo hi", ...(closed ? ["```"] : [])].join(eol);
      const [pre] = markdownTree(source).children;
      const code = pre?.type === "element" ? pre.children[0] : undefined;
      const content = code?.type === "element" ? code.children[0] : undefined;
      if (pre?.type !== "element" || content?.type !== "text") {
        throw new Error("Expected a parsed code block");
      }
      expect(isClosedCodeFence(pre, source, content.value)).toBe(closed);
    }
  });

  it("does not treat a lone opener as its own closer", () => {
    const source = "```";
    const [pre] = markdownTree(source).children;
    if (pre?.type !== "element") throw new Error("Expected a parsed code block");
    expect(isClosedCodeFence(pre, source, "")).toBe(false);
  });
});

describe("isClosedCodeFence in a blockquote", () => {
  const quotedPre = (source: string) => {
    const quote = markdownTree(source).children.find(
      (child) => child.type === "element" && child.tagName === "blockquote",
    );
    const quoted =
      quote?.type === "element" ? quote.children.find((c) => c.type === "element") : undefined;
    const code = quoted?.type === "element" ? quoted.children[0] : undefined;
    const content = code?.type === "element" ? code.children[0] : undefined;
    if (quoted?.type !== "element" || content?.type !== "text") {
      throw new Error("Expected a quoted code block");
    }
    return isClosedCodeFence(quoted, source, content.value);
  };
  const body = ["> ```mermaid", "> graph TD", ">   A --> B"];

  it("does not treat the next outer fence opener as the quote's closer", () => {
    expect(quotedPre([...body, "```"].join("\n"))).toBe(false);
    expect(quotedPre([...body, "```text"].join("\n"))).toBe(false);
  });

  it("recognizes a genuine quoted closing fence", () => {
    expect(quotedPre([...body, "> ```"].join("\n"))).toBe(true);
  });
});

describe("extractFenceTitle", () => {
  it.each([
    ['title="   " app.ts', "app.ts"],
    ["title=' ' file=src/main.ts", "src/main.ts"],
    ['title="" app.ts', "app.ts"],
    ['title="My file"', "My file"],
    ["./src/index.ts", "./src/index.ts"],
    ["../../package.json", "../../package.json"],
    ["/home/me/app/src/index.ts", "/home/me/app/src/index.ts"],
    ["/Users/me/app/package.json {1,3}", "/Users/me/app/package.json"],
    ["src/日本語.ts", "src/日本語.ts"],
    ["docs/cafe\u0301.md", "docs/cafe\u0301.md"],
    [".gitignore", ".gitignore"],
    ["./.npmrc {2}", "./.npmrc"],
    [".github/workflows/ci.yml", ".github/workflows/ci.yml"],
    [".NET app.cs", "app.cs"],
    ["(auth)/[slug]/page.tsx", "(auth)/[slug]/page.tsx"],
    ["[[...slug]].tsx", "[[...slug]].tsx"],
    ["+page.svelte", "+page.svelte"],
    ["$postId.tsx", "$postId.tsx"],
    ["(Next.js 15) [Node.js 22] +1.5 $1.5M app/page.tsx", "app/page.tsx"],
    ["... metadata", null],
    ["C:\\repo\\src\\App.tsx {1,3}", "C:\\repo\\src\\App.tsx"],
  ])("labels %j as %j", (meta, title) => {
    expect(extractFenceTitle(meta)).toBe(title);
  });
});

describe("extractFenceNotify", () => {
  it.each([
    [undefined, null],
    ["title=script.sh", null],
    ["notify=false", null],
    ["notify", {}],
    ["notify-on-exit", {}],
    ["notify=true", {}],
    ['notify="Login completed"', { message: "Login completed" }],
    ["title=auth.sh notify='Done signing in'", { message: "Done signing in" }],
  ])("parses %j as %j", (meta, expected) => {
    expect(extractFenceNotify(meta)).toEqual(expected);
  });

  it("wraps shell commands to exit with the command exit code without consuming stdin", () => {
    expect(wrapNotifyShellCommand("gh auth login", "bash")).toBe("gh auth login; exit $?");
    expect(wrapNotifyShellCommand("echo a\necho b", "bash")).toBe("(\necho a\necho b\n); exit $?");
    expect(wrapNotifyShellCommand("gh auth login", "fish")).toBe(
      "begin; gh auth login; end; exit $status",
    );
    expect(wrapNotifyShellCommand("gh auth login", "pwsh")).toBe(
      "gh auth login; exit $LASTEXITCODE",
    );
  });

  it("formats exit notifications cleanly", () => {
    expect(formatShellNotifyMessage("gh auth login", 0)).toBe(
      "Terminal command finished (exit 0): `gh auth login`",
    );
    expect(formatShellNotifyMessage("gh auth login", 1, "Login finished")).toBe(
      "Login finished (exit 1)",
    );
  });
});
