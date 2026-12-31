import { describe, expect, it } from "vite-plus/test";

import { resolveWebLocaleSelection } from "./locales";

describe("resolveWebLocaleSelection", () => {
  it.each([
    ["system", ["zh-TW", "en-GB"], "en", undefined],
    ["es", ["en-US"], "es", "es"],
    ["ja", ["en-US"], "ja", "ja"],
    ["pt-BR", ["en-US"], "pt-BR", "pt-BR"],
  ] as const)("%s with browser languages %j", (language, browserLocales, catalog, formatting) => {
    expect(resolveWebLocaleSelection(language, browserLocales)).toEqual({
      catalogLocale: catalog,
      formattingLocale: formatting,
    });
  });

  it("system follows the desktop OS languages over the pinned browser list", () => {
    const pinned = ["en-US", "es-AR", "es"];
    expect(resolveWebLocaleSelection("system", pinned, ["es-AR", "es"])).toEqual({
      catalogLocale: "es",
      formattingLocale: undefined,
    });
    expect(resolveWebLocaleSelection("system", pinned, [])).toEqual({
      catalogLocale: "en",
      formattingLocale: undefined,
    });
    expect(resolveWebLocaleSelection("ja", pinned, ["es-AR"])).toEqual({
      catalogLocale: "ja",
      formattingLocale: "ja",
    });
  });
});
