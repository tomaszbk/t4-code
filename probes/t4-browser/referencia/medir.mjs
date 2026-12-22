// Corre cliente.ts en un Chromium propio, sin ventana y con perfil temporal.
//
//   T4_TOKEN_FILE=… T3_COPIA=<copia de T3 con dependencias> T4_CHROMIUM=<chrome-headless-shell> \
//   node probes/t4-browser/referencia/medir.mjs [--metal]
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, readdirSync, rmSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";

const copy = process.env.T3_COPIA;
const base = process.env.T4_BASE ?? "http://127.0.0.1:3903";
const page = process.env.T4_URL ?? "http://127.0.0.1:3913/";
const token = readFileSync(process.env.T4_TOKEN_FILE, "utf8").trim();
const store = join(copy, "node_modules/.pnpm");
const esbuild = createRequire(import.meta.url)(
  join(store, readdirSync(store).find((n) => n.startsWith("esbuild@")), "node_modules/esbuild"),
);

const bundle = await esbuild.build({
  entryPoints: [join(import.meta.dirname, "cliente.ts")],
  bundle: true,
  write: false,
  format: "iife",
  logLevel: "error",
  alias: { oficial: join(copy, "packages/client-runtime/src/preview/serverBrowserStream.ts") },
});

const post = async (path, body = {}) => {
  const response = await fetch(base + path, {
    method: "POST",
    headers: { authorization: `Bearer ${token}`, "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  if (!response.ok) throw new Error(`${path}: ${response.status}`);
  return response.json();
};

const profile = mkdtempSync(join(tmpdir(), "t4-referencia-"));
const chromium = spawn(
  process.env.T4_CHROMIUM,
  [
    "--remote-debugging-port=0",
    `--user-data-dir=${profile}`,
    "--force-device-scale-factor=2",
    ...(process.argv.includes("--metal") ? ["--use-angle=metal"] : ["--disable-gpu"]),
    "about:blank",
  ],
  { stdio: ["ignore", "ignore", "pipe"] },
);
try {
  const address = await new Promise((done, fail) => {
    let text = "";
    chromium.stderr.on("data", (chunk) => {
      text += chunk;
      const found = text.match(/ws:\/\/\S+/);
      if (found) done(found[0]);
    });
    chromium.on("exit", () => fail(new Error(text)));
  });
  const targets = await (await fetch(`http://${new URL(address).host}/json`)).json();
  const debug = new WebSocket(targets.find((t) => t.type === "page").webSocketDebuggerUrl);
  await new Promise((done) => (debug.onopen = done));
  let next = 0;
  const evaluate = (expression) =>
    new Promise((done, fail) => {
      const id = ++next;
      const listen = (event) => {
        const message = JSON.parse(event.data);
        if (message.id !== id) return;
        debug.removeEventListener("message", listen);
        const { result, exceptionDetails } = message.result ?? {};
        if (exceptionDetails) fail(new Error(exceptionDetails.exception?.description));
        else done(result?.value);
      };
      debug.addEventListener("message", listen);
      debug.send(
        JSON.stringify({ id, method: "Runtime.evaluate", params: { expression, awaitPromise: true, returnByValue: true } }),
      );
    });
  await evaluate(bundle.outputFiles[0].text);
  const { ticket } = await post("/api/auth/websocket-ticket/media");
  const access = {
    httpBase: `${base}/api/preview-stream`,
    wsBase: `${base.replace("http", "ws")}/api/preview-stream`,
    query: { wsTicket: ticket },
    credentials: false,
  };
  // La pestaña la abre quien llama, con `t4-probe call preview.open`.
  const target = { access, threadId: process.env.T4_THREAD ?? "referencia-0d", tabId: process.env.T4_TAB };
  if (!target.tabId) throw new Error(`falta T4_TAB (una pestaña abierta en ${page})`);
  console.log(await evaluate(`medir(${JSON.stringify(target)})`));
} finally {
  chromium.kill();
  await new Promise((done) => (chromium.exitCode === null ? chromium.on("exit", done) : done()));
  rmSync(profile, { recursive: true, force: true });
}
