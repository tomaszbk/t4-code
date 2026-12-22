// La referencia: el cliente y el pintor oficiales de T3 Code, sin tocar, con la misma medición que
// src/measure.rs. `oficial` es packages/client-runtime/src/preview/serverBrowserStream.ts.
// @ts-ignore lo resuelve esbuild (ver medir.mjs)
import { createPreviewFramePainter, createPreviewStreamClient } from "oficial";

const sleep = (ms: number) => new Promise((done) => setTimeout(done, ms));
const summary = (values: number[]) => {
  values.sort((a, b) => a - b);
  const at = (q: number) => values[Math.round((values.length - 1) * q)]?.toFixed(1);
  return `mediana ${at(0.5)} · p95 ${at(0.95)} · máximo ${at(1)} ms (n=${values.length})`;
};

(globalThis as any).medir = async (target: any) => {
  const canvas = document.body.appendChild(document.createElement("canvas"));
  const context = canvas.getContext("2d")!;
  let last: { at: number; color: number } = { at: 0, color: -1 };
  let received = 0;
  let paints: number[] = [];
  let bytes = 0;
  let heard: (() => void) | null = null;
  let mine: (() => void) | null = null;
  const control = new Promise<void>((done) => (mine = done));
  const painter = createPreviewFramePainter(canvas, () => {
    const at = performance.now();
    const pixel = context.getImageData(20, 20, 1, 1).data;
    last = { at, color: [0, 1, 2].findIndex((c) => pixel[c] > 150) };
    paints.push(at);
    heard?.();
  });
  const client = createPreviewStreamClient(
    { ...target, maxWidth: 2560, maxHeight: 1600 },
    {
      onFrame: (jpeg: ArrayBuffer) => {
        received = performance.now();
        bytes += jpeg.byteLength;
        painter.paint(jpeg);
      },
      onViewport: () => {},
      onControl: (state: any) => state.controller === "you" && mine?.(),
      onConnectedChange: () => {},
      onUnauthorized: () => {},
    },
  );
  await control;
  client.send({ type: "resize", width: 1280, height: 800 });
  await sleep(2000);
  for (const action of ["down", "up"] as const)
    client.send({ type: "mouse", action, x: 200, y: 190, button: "left", buttons: action === "down" ? 1 : 0, clickCount: 1, modifiers: 0 });
  await sleep(500);

  const got: number[] = [];
  const painted: number[] = [];
  for (let i = 0; i < 40; i++) {
    const before = last.color;
    const start = performance.now();
    client.send({ type: "key", action: "down", key: "a", code: "KeyA", keyCode: 65, text: "a", modifiers: 0 });
    client.send({ type: "key", action: "up", key: "a", code: "KeyA", keyCode: 65, modifiers: 0 });
    while (last.color === before && performance.now() - start < 2000)
      await Promise.race([new Promise<void>((done) => (heard = done)), sleep(2000)]);
    got.push(received - start);
    painted.push(last.at - start);
    await sleep(180 + ((i * 37) % 150));
  }

  await sleep(1000);
  paints = [];
  bytes = 0;
  const start = performance.now();
  for (let tick = 0; tick < 360; tick++) {
    await sleep(Math.max(0, start + (tick * 1000) / 60 - performance.now()));
    client.send({ type: "wheel", x: 30, y: 600, deltaX: 0, deltaY: 30, modifiers: 0 });
  }
  const seconds = (performance.now() - start) / 1000;
  const gaps = paints.slice(1).map((at, i) => at - paints[i]!);
  const result = [
    `tecla, recibido: ${summary(got)}`,
    `tecla, pintado en el canvas: ${summary(painted)}`,
    `desplazamiento: ${(paints.length / seconds).toFixed(1)} cuadros/s, ${((bytes * 8) / seconds / 1e6).toFixed(1)} Mbit/s`,
    `entre cuadros: ${summary(gaps)}`,
  ];
  client.stop();
  return result.join("\n");
};
