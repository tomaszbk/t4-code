import type { Plugin } from "vite-plus";

// Curated set of real programming, markup, shell, and config languages kept in
// T4's embedded bundle. Unlisted rare grammars (e.g. abap, cobol, wolfram,
// emacs-lisp) fall back cleanly to plain text via a Proxy without throwing.
const KEPT_SHIKI_LANGS: ReadonlyArray<readonly [string, string]> = [
  ["asm", "@shikijs/langs/asm"],
  ["astro", "@shikijs/langs/astro"],
  ["bash", "@shikijs/langs/shellscript"],
  ["bat", "@shikijs/langs/bat"],
  ["c", "@shikijs/langs/c"],
  ["cmake", "@shikijs/langs/cmake"],
  ["cpp", "@shikijs/langs/cpp"],
  ["c++", "@shikijs/langs/cpp"],
  ["cs", "@shikijs/langs/csharp"],
  ["csharp", "@shikijs/langs/csharp"],
  ["css", "@shikijs/langs/css"],
  ["csv", "@shikijs/langs/csv"],
  ["dart", "@shikijs/langs/dart"],
  ["diff", "@shikijs/langs/diff"],
  ["docker", "@shikijs/langs/docker"],
  ["dockerfile", "@shikijs/langs/docker"],
  ["dotenv", "@shikijs/langs/dotenv"],
  ["elixir", "@shikijs/langs/elixir"],
  ["fish", "@shikijs/langs/fish"],
  ["glsl", "@shikijs/langs/glsl"],
  ["go", "@shikijs/langs/go"],
  ["graphql", "@shikijs/langs/graphql"],
  ["haskell", "@shikijs/langs/haskell"],
  ["hcl", "@shikijs/langs/hcl"],
  ["html", "@shikijs/langs/html"],
  ["http", "@shikijs/langs/http"],
  ["ini", "@shikijs/langs/ini"],
  ["java", "@shikijs/langs/java"],
  ["javascript", "@shikijs/langs/javascript"],
  ["js", "@shikijs/langs/javascript"],
  ["json", "@shikijs/langs/json"],
  ["json5", "@shikijs/langs/json5"],
  ["jsonc", "@shikijs/langs/jsonc"],
  ["jsx", "@shikijs/langs/jsx"],
  ["kotlin", "@shikijs/langs/kotlin"],
  ["kt", "@shikijs/langs/kotlin"],
  ["latex", "@shikijs/langs/latex"],
  ["less", "@shikijs/langs/less"],
  ["log", "@shikijs/langs/log"],
  ["lua", "@shikijs/langs/lua"],
  ["make", "@shikijs/langs/makefile"],
  ["makefile", "@shikijs/langs/makefile"],
  ["markdown", "@shikijs/langs/markdown"],
  ["md", "@shikijs/langs/markdown"],
  ["mdx", "@shikijs/langs/mdx"],
  ["nginx", "@shikijs/langs/nginx"],
  ["nix", "@shikijs/langs/nix"],
  ["objc", "@shikijs/langs/objective-c"],
  ["objective-c", "@shikijs/langs/objective-c"],
  ["perl", "@shikijs/langs/perl"],
  ["php", "@shikijs/langs/php"],
  ["powershell", "@shikijs/langs/powershell"],
  ["prisma", "@shikijs/langs/prisma"],
  ["proto", "@shikijs/langs/proto"],
  ["ps1", "@shikijs/langs/powershell"],
  ["py", "@shikijs/langs/python"],
  ["python", "@shikijs/langs/python"],
  ["r", "@shikijs/langs/r"],
  ["rb", "@shikijs/langs/ruby"],
  ["regex", "@shikijs/langs/regex"],
  ["rs", "@shikijs/langs/rust"],
  ["ruby", "@shikijs/langs/ruby"],
  ["rust", "@shikijs/langs/rust"],
  ["scala", "@shikijs/langs/scala"],
  ["scss", "@shikijs/langs/scss"],
  ["sh", "@shikijs/langs/shellscript"],
  ["shell", "@shikijs/langs/shellscript"],
  ["shellscript", "@shikijs/langs/shellscript"],
  ["sql", "@shikijs/langs/sql"],
  ["svelte", "@shikijs/langs/svelte"],
  ["swift", "@shikijs/langs/swift"],
  ["terraform", "@shikijs/langs/terraform"],
  ["tex", "@shikijs/langs/latex"],
  ["toml", "@shikijs/langs/toml"],
  ["ts", "@shikijs/langs/typescript"],
  ["tsx", "@shikijs/langs/tsx"],
  ["typescript", "@shikijs/langs/typescript"],
  ["vue", "@shikijs/langs/vue"],
  ["wasm", "@shikijs/langs/wasm"],
  ["wgsl", "@shikijs/langs/wgsl"],
  ["xml", "@shikijs/langs/xml"],
  ["yaml", "@shikijs/langs/yaml"],
  ["yml", "@shikijs/langs/yaml"],
  ["zig", "@shikijs/langs/zig"],
  ["zsh", "@shikijs/langs/shellscript"],
];

function buildShikiLangsModule(): string {
  const entries = KEPT_SHIKI_LANGS.map(
    ([id, mod]) => `  ${JSON.stringify(id)}: () => import(${JSON.stringify(mod)}),`,
  ).join("\n");
  return `
const baseLangs = {
${entries}
};
const fallbackGrammar = (name) => () => Promise.resolve({
  default: [{ name, scopeName: "source.text", patterns: [] }],
});
const hasOwn = Object.prototype.hasOwnProperty;
export const bundledLanguagesBase = baseLangs;
export const bundledLanguagesAlias = {};
export const bundledLanguagesInfo = Object.keys(baseLangs).map((id) => ({
  id,
  name: id,
  import: baseLangs[id],
}));
export const bundledLanguages = new Proxy(baseLangs, {
  has: () => true,
  getOwnPropertyDescriptor(target, prop) {
    if (typeof prop === "string") {
      return {
        configurable: true,
        enumerable: true,
        value: hasOwn.call(target, prop) ? target[prop] : fallbackGrammar(prop),
      };
    }
    return Reflect.getOwnPropertyDescriptor(target, prop);
  },
  get(target, prop) {
    if (typeof prop === "string") {
      return hasOwn.call(target, prop) ? target[prop] : fallbackGrammar(prop);
    }
    return Reflect.get(target, prop);
  },
});
`;
}

const HIGHLIGHTS_THEMES_MODULE = `
export const themes = {
  "pierre-dark": () => import("@pierre/highlights/themes/pierre-dark"),
  "pierre-light": () => import("@pierre/highlights/themes/pierre-light"),
};
`;

const PIERRE_THEMING_MODULE = `
import { createThemeCollection } from "./modules/createThemeCollection.js";
import { createTheme } from "./modules/createTheme.js";

const pierreThemes = createThemeCollection({
  themes: [
    createTheme({
      name: "pierre-light",
      collection: "pierre",
      colorScheme: "light",
      displayName: "Pierre Light",
      load: () => import("@pierre/theme/pierre-light"),
    }),
    createTheme({
      name: "pierre-dark",
      collection: "pierre",
      colorScheme: "dark",
      displayName: "Pierre Dark",
      load: () => import("@pierre/theme/pierre-dark"),
    }),
  ],
});
const shikiThemes = createThemeCollection({ themes: [] });
const themes = createThemeCollection({ themes: [pierreThemes] });

export { createTheme, pierreThemes, shikiThemes, themes };
`;

export function trimSyntaxBundlePlugin(): Plugin {
  return {
    name: "t4:trim-syntax-bundle",
    enforce: "pre",
    load(id) {
      const normalized = id.split("?")[0] ?? id;
      if (
        normalized.endsWith("/shiki/dist/langs.mjs") ||
        /\/shiki\/dist\/langs-bundle-(?:full|web)(?:-[^/]+)?\.mjs$/.test(normalized)
      ) {
        return buildShikiLangsModule();
      }
      if (normalized.endsWith("/@pierre/highlights/dist/themes/loader.js")) {
        return HIGHLIGHTS_THEMES_MODULE;
      }
      if (normalized.endsWith("/@pierre/theming/dist/themes.js")) {
        return PIERRE_THEMING_MODULE;
      }
      return null;
    },
  };
}
