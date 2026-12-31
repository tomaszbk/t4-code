import { expect, it } from "vite-plus/test";
import { mp3Duration } from "./mp3Frames.ts";

it("counts MP3 playing time across split chunks and after an ID3 tag", () => {
  // MPEG-1 Layer III at 64 kbps and 44.1 kHz: 208 bytes and 1152 samples per frame.
  const frame = Uint8Array.from({ length: 208 }, (_, index) =>
    index === 0 ? 0xff : index === 1 ? 0xfb : index === 2 ? 0x50 : 0,
  );
  const tag = Uint8Array.of(0x49, 0x44, 0x33, 4, 0, 0, 0, 0, 0, 3, 0xff, 0xfb, 0x50);
  const bytes = Uint8Array.from([...tag, ...frame, ...frame, ...frame.subarray(0, 100)]);
  const duration = mp3Duration();
  for (let at = 0; at < bytes.length; at += 7) duration.push(bytes.subarray(at, at + 7));
  expect(duration.seconds).toBeCloseTo((2 * 1152) / 44100, 9);
});
