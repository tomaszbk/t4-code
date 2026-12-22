// Captura la interfaz web oficial de T3 desde un servidor de prueba, en un Chromium sin ventana.
//
//   T4_CHROMIUM=<chrome-headless-shell> node tools/compare/oficial.mjs \
//     --base http://127.0.0.1:3904 --pair <archivo con el código> --perfil <carpeta> \
//     --hilo ID --tema dark --salida f.png [--size 1280x820] [--js expresión.js] [--espera ms]
//
// El código de emparejamiento se lee de un archivo para que no quede en la lista de procesos. Con un
// perfil ya emparejado no hace falta.
import { spawn } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";

const arg = (n, d) => {
  const i = process.argv.indexOf(n);
  return i < 0 ? d : process.argv[i + 1];
};
const base = arg("--base", "http://127.0.0.1:3904");
if (new URL(base).port === "3773") throw new Error("3773 es el servidor real");
const [w, h] = arg("--size", "1280x820").split("x").map(Number);
const perfil = arg("--perfil");
if (!perfil) throw new Error("falta --perfil");
mkdirSync(perfil, { recursive: true });

const chromium = spawn(
  process.env.T4_CHROMIUM,
  [
    "--remote-debugging-port=0",
    `--user-data-dir=${perfil}`,
    "--disable-gpu",
    "--hide-scrollbars",
    "about:blank",
  ],
  { stdio: ["ignore", "ignore", "pipe"] },
);
const dormir = (ms) => new Promise((r) => setTimeout(r, ms));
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
  const send = (method, params = {}) =>
    new Promise((done, fail) => {
      const id = ++next;
      const listen = (event) => {
        const message = JSON.parse(event.data);
        if (message.id !== id) return;
        debug.removeEventListener("message", listen);
        message.error ? fail(new Error(`${method}: ${message.error.message}`)) : done(message.result);
      };
      debug.addEventListener("message", listen);
      debug.send(JSON.stringify({ id, method, params }));
    });
  const evaluar = async (expression) => {
    const r = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description);
    return r.result.value;
  };
  await send("Page.enable");
  await send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 2, mobile: false });
  const tema = arg("--tema", "dark");
  await send("Emulation.setEmulatedMedia", {
    features: [
      { name: "prefers-color-scheme", value: tema },
      { name: "prefers-reduced-motion", value: "reduce" },
    ],
  });
  const ir = async (url, espera) => {
    await send("Page.navigate", { url });
    await dormir(espera);
  };
  if (arg("--pair")) {
    await ir(`${base}/pair#token=${readFileSync(arg("--pair"), "utf8").trim()}`, 5000);
  }
  // `--guardar clave=valor`: ajustes de la interfaz que viven en el navegador.
  const guardar = arg("--guardar");
  if (guardar) {
    await ir(base, 1500);
    const [k, ...v] = guardar.split("=");
    await evaluar(`localStorage.setItem(${JSON.stringify(k)}, ${JSON.stringify(v.join("="))})`);
  }
  const { environmentId } = await (await fetch(`${base}/.well-known/t3/environment`)).json();
  await ir(arg("--hilo") ? `${base}/${environmentId}/${arg("--hilo")}` : base, Number(arg("--espera", "5000")));
  if (arg("--js")) console.log(JSON.stringify(await evaluar(readFileSync(arg("--js"), "utf8")), null, 1));
  if (arg("--salida")) {
    const { data } = await send("Page.captureScreenshot", { format: "png" });
    writeFileSync(arg("--salida"), Buffer.from(data, "base64"));
  }
} finally {
  chromium.kill();
  await new Promise((done) => (chromium.exitCode === null ? chromium.on("exit", done) : done()));
}
