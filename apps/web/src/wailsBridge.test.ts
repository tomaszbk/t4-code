import { ConnectionCatalogDocument } from "@t3tools/client-runtime/platform";
import * as Schema from "effect/Schema";
import { describe, expect, it } from "vite-plus/test";

import { nextZoom, seedConnectionCatalog } from "./wailsBridge";

const decodeCatalog = Schema.decodeUnknownSync(Schema.fromJsonString(ConnectionCatalogDocument));

describe("T4 desktop bridge", () => {
  it("seeds T3's connection catalog with the paired servers of other computers", () => {
    const catalog = decodeCatalog(
      seedConnectionCatalog([
        { id: "here", label: "Mac", baseUrl: "http://127.0.0.1:3773", token: "a", isLocal: true },
        { id: "pc", label: "PC", baseUrl: "https://pc.example", token: "b", isLocal: false },
        { id: "tail", label: "Air", baseUrl: "http://100.64.0.2:3773", token: "c", isLocal: false },
        { id: "unpaired", label: "Old", baseUrl: "http://old:3773", token: "", isLocal: false },
        { id: "broken", label: "Bad", baseUrl: "not a url", token: "d", isLocal: false },
      ]),
    );

    expect(catalog.targets.map((target) => target.environmentId)).toEqual(["pc", "tail"]);
    expect(catalog.profiles).toMatchObject([
      { httpBaseUrl: "https://pc.example/", wsBaseUrl: "wss://pc.example/" },
      { httpBaseUrl: "http://100.64.0.2:3773/", wsBaseUrl: "ws://100.64.0.2:3773/" },
    ]);
    expect(catalog.credentials).toMatchObject([
      { connectionId: "bearer:pc:https://pc.example", credential: { token: "b" } },
      { connectionId: "bearer:tail:http://100.64.0.2:3773", credential: { token: "c" } },
    ]);
  });

  it("leaves the catalog empty when only this computer is paired", () => {
    expect(
      seedConnectionCatalog([
        { id: "here", label: "Mac", baseUrl: "http://127.0.0.1:3773", token: "a", isLocal: true },
      ]),
    ).toBeNull();
  });

  it("steps the zoom within its limits", () => {
    expect(nextZoom(1, "in")).toBe(1.1);
    expect(nextZoom(1, "out")).toBe(0.9);
    expect(nextZoom(1.5, "reset")).toBe(1);
    expect(nextZoom(3, "in")).toBe(3);
    expect(nextZoom(0.5, "out")).toBe(0.5);
  });
});
