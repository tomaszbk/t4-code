import { buildPairingAppLink } from "@t3tools/shared/remote";
import { afterAll, beforeAll, describe, expect, it, vi } from "vite-plus/test";

import { centerSquare } from "../../lib/qrReader";
import { readPairingQr } from "./ScanPairingQr";

describe("pairing QR codes", () => {
  beforeAll(() => vi.stubGlobal("window", { location: { origin: "https://wails.localhost" } }));
  afterAll(() => vi.unstubAllGlobals());

  const url = "http://100.64.0.2:3773/pair#token=ANCTJM6GKCL3";
  const fields = { host: "http://100.64.0.2:3773", pairingCode: "ANCTJM6GKCL3" };

  it("reads the link of `t3 pair`, plain or as an app link", () => {
    expect(readPairingQr(url)).toEqual(fields);
    expect(readPairingQr(buildPairingAppLink(url))).toEqual(fields);
  });

  it("ignores other codes", () => {
    expect(readPairingQr("https://example.com/menu")).toBeNull();
    expect(readPairingQr("WIFI:S:home;T:WPA;P:secret;;")).toBeNull();
    expect(readPairingQr("")).toBeNull();
  });

  it("reads the part of the picture that the viewfinder shows", () => {
    expect(centerSquare(1280, 720)).toEqual({ x: 280, y: 0, size: 720 });
    expect(centerSquare(720, 1280)).toEqual({ x: 0, y: 280, size: 720 });
  });
});
