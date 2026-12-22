// Recorre las mismas pantallas en T3 y en T4, sin abrir ventanas, y las deja lado a lado con la
// lista de lo que se puede tocar en una y no en la otra. T3 es la versión web: no tiene las flechas del
// encabezado ni ⌘N, que son de la app de escritorio.
//
//   T4_CHROMIUM=<chrome-headless-shell> node tools/compare/pantallas.mjs --base http://127.0.0.1:3904 \
//     --perfil <carpeta emparejada> --casa <T4_HOME emparejado> --t4 <binario> --salida <carpeta> \
//     --lista pantallas.json [--tema dark] [--solo nombre,nombre]
//
// pantallas.json: [{ "nombre", "hilo"?, "pasos"?, "t3"?, "t4"? }]. `t3` y `t4` son los pasos cuando
// los nombres no coinciden. Los pasos se explican en `apps/t4/src/medir.rs`.
import { execFile, spawn } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { promisify } from "node:util";

const correr = promisify(execFile);
const arg = (n, d) => {
  const i = process.argv.indexOf(n);
  return i < 0 ? d : process.argv[i + 1];
};
const base = arg("--base");
if (new URL(base).port === "3773") throw new Error("3773 es el servidor real");
const [w, h] = arg("--size", "1280x820").split("x").map(Number);
const [salida, tema] = [arg("--salida"), arg("--tema", "dark")];
const solo = arg("--solo")?.split(",");
const pantallas = JSON.parse(readFileSync(arg("--lista"), "utf8")).filter(
  (p) => !solo || solo.includes(p.nombre),
);
mkdirSync(salida, { recursive: true });
const dormir = (ms) => new Promise((r) => setTimeout(r, ms));

const LISTAR = `(() => {
  const sel = "button,a[href],input,textarea,select,[role=button],[role=menuitem],[role=menuitemradio],"
    + "[role=menuitemcheckbox],[role=option],[role=tab],[role=switch],[role=combobox],[contenteditable=true]";
  return [...document.querySelectorAll(sel)].flatMap((e) => {
    const r = e.getBoundingClientRect(), s = getComputedStyle(e);
    if (r.width < 2 || r.height < 2 || s.visibility === "hidden" || r.right < 0 || r.left > innerWidth
      || r.bottom < 0 || r.top > innerHeight) return [];
    const de = (e.getAttribute("aria-labelledby") ?? "").split(" ").map((i) => document.getElementById(i)?.textContent).join(" ").trim();
    const nombre = e.getAttribute("aria-label") || de || e.innerText?.trim() || e.placeholder || e.title || "";
    return [{ rol: e.getAttribute("role") ?? e.tagName.toLowerCase(), nombre: nombre.replace(/\\s+/g, " "),
      caja: [r.x, r.y, r.width, r.height], apagado: e.disabled || e.getAttribute("aria-disabled") === "true" }];
  });
})()`;

const TECLAS = { Enter: 13, Escape: 27, Tab: 9, Down: 40 };

async function t3(hacer) {
  const chromium = spawn(
    process.env.T4_CHROMIUM,
    ["--remote-debugging-port=0", `--user-data-dir=${arg("--perfil")}`, "--disable-gpu", "--hide-scrollbars", "about:blank"],
    { stdio: ["ignore", "ignore", "pipe"] },
  );
  try {
    const direccion = await new Promise((done, fail) => {
      let text = "";
      chromium.stderr.on("data", (c) => {
        text += c;
        const m = text.match(/ws:\/\/\S+/);
        if (m) done(m[0]);
      });
      chromium.on("exit", () => fail(new Error(text)));
    });
    const hojas = await (await fetch(`http://${new URL(direccion).host}/json`)).json();
    const ws = new WebSocket(hojas.find((t) => t.type === "page").webSocketDebuggerUrl);
    await new Promise((done) => (ws.onopen = done));
    const espera = new Map();
    let n = 0;
    ws.onmessage = (e) => {
      const m = JSON.parse(e.data);
      const [ok, mal] = espera.get(m.id) ?? [];
      m.error ? mal?.(new Error(m.error.message)) : ok?.(m.result);
    };
    const pedir = (method, params = {}) =>
      new Promise((ok, mal) => {
        espera.set(++n, [ok, mal]);
        ws.send(JSON.stringify({ id: n, method, params }));
      });
    const evaluar = async (expression) => {
      const r = await pedir("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
      if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description);
      return r.result.value;
    };
    await pedir("Page.enable");
    await pedir("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 2, mobile: false });
    await pedir("Emulation.setEmulatedMedia", {
      features: [
        { name: "prefers-color-scheme", value: tema },
        { name: "prefers-reduced-motion", value: "reduce" },
      ],
    });
    return await hacer({ pedir, evaluar });
  } finally {
    chromium.kill();
    await new Promise((done) => (chromium.exitCode === null ? chromium.on("exit", done) : done()));
  }
}

async function dar({ pedir, evaluar }, paso) {
  const i = paso.indexOf(":");
  const [que, dato] = [paso.slice(0, i), paso.slice(i + 1)];
  if (que === "espera") return dormir(Number(dato));
  if (que === "escribe") await pedir("Input.insertText", { text: dato });
  if (que === "tecla") {
    const partes = dato.split("+");
    const t = partes.at(-1);
    const modifiers = (partes.includes("cmd") ? 4 : 0) | (partes.includes("shift") ? 8 : 0);
    const key = t === "Down" ? "ArrowDown" : t;
    const code = t.length === 1 ? `Key${t.toUpperCase()}` : key;
    const windowsVirtualKeyCode = TECLAS[t] ?? t.toUpperCase().charCodeAt(0);
    for (const type of ["rawKeyDown", "keyUp"])
      await pedir("Input.dispatchKeyEvent", { type, key, code, modifiers, windowsVirtualKeyCode });
  }
  // Lo que está en un shadow DOM no sale en la lista: se toca por su lugar.
  if (que === "punto") {
    const [x, y] = dato.split(",").map(Number);
    await pedir("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
    for (const type of ["mousePressed", "mouseReleased"])
      await pedir("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 });
  }
  if (["clic", "derecho", "sobre"].includes(que)) {
    const todos = await evaluar(LISTAR);
    const e = todos.findLast((e) => e.nombre === dato) ?? todos.findLast((e) => e.nombre.startsWith(dato))
      ?? todos.findLast((e) => e.nombre.includes(dato));
    if (!e) throw new Error(`T3: no hay nada que se llame ${dato}`);
    const [x, y] = [e.caja[0] + e.caja[2] / 2, e.caja[1] + e.caja[3] / 2];
    await pedir("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
    if (que !== "sobre") {
      const button = que === "clic" ? "left" : "right";
      for (const type of ["mousePressed", "mouseReleased"])
        await pedir("Input.dispatchMouseEvent", { type, x, y, button, clickCount: 1 });
    }
  }
  await dormir(600);
}

const { environmentId } = await (await fetch(`${base}/.well-known/t3/environment`)).json();
// Lo que la interfaz de T3 recuerda en el navegador: la barra plegada, el panel y los borradores. Los
// accesos a los servidores quedan.
const OLVIDAR = `(() => {
  const claves = Object.keys(localStorage).filter((k) => /draft|panel|sidebar|layout|ui-state|explorer|expanded|render/i.test(k));
  for (const k of claves) localStorage.removeItem(k);
  for (const c of document.cookie.split(";")) {
    const k = c.split("=")[0].trim();
    if (/sidebar/i.test(k)) document.cookie = k + "=; path=/; max-age=0";
  }
  return [claves, Object.keys(localStorage)];
})()`;
const oficiales = t3(async (nav) => {
  for (const p of pantallas) {
    try {
      // Una página del mismo origen sin la interfaz: con ella abierta, volvería a guardar.
      await nav.pedir("Page.navigate", { url: `${base}/.well-known/t3/environment` });
      await dormir(200);
      const claves = await nav.evaluar(OLVIDAR);
      if (process.env.T4_VER_CLAVES) console.error(claves);
      await nav.pedir("Page.navigate", { url: p.hilo ? `${base}/${environmentId}/${p.hilo}` : base });
      await dormir(3000);
      for (const paso of (p.t3 ?? p.pasos ?? "").split("|").filter(Boolean)) await dar(nav, paso);
      p.de3 = await nav.evaluar(LISTAR);
      if (p.de3.some((e) => e.nombre === "Copy error details")) {
        p.falla3 = await nav.evaluar("document.body.innerText");
      }
    } catch (e) {
      p.falla3 = e.message;
    }
    const { data } = await nav.pedir("Page.captureScreenshot", { format: "png" });
    writeFileSync(`${salida}/${p.nombre}-t3.png`, Buffer.from(data, "base64"));
  }
});
const pendientes = [...pantallas];
const una = async () => {
  for (let p; (p = pendientes.shift()); ) {
    const pasos = p.t4 ?? p.pasos ?? "";
    const f = `${salida}/${p.nombre}`;
    const args = ["--shot", `${f}-t4.png`, "--theme", tema, "--size", `${w}x${h}`, "--wait", "1.5", "--lista", `${f}-t4.json`];
    if (p.hilo) args.push("--thread", p.hilo);
    if (pasos) args.push("--pasos", pasos);
    // Cada una arranca limpia: sin el borrador ni el hilo que dejó la anterior.
    const casa = mkdtempSync(`${tmpdir()}/t4-pantalla-`);
    copyFileSync(`${arg("--casa")}/servers.json`, `${casa}/servers.json`);
    try {
      await correr(arg("--t4"), args, { env: { ...process.env, T4_HOME: casa } });
      p.de4 = JSON.parse(readFileSync(`${f}-t4.json`, "utf8"));
    } catch (e) {
      p.falla4 = (e.stderr || e.message).trim().split("\n").at(-1);
    }
  }
};
await Promise.all([oficiales, una(), una(), una()]);

const pares = new URL("pares.mjs", import.meta.url).pathname;
await Promise.all(
  pantallas.map((p) => {
    const f = `${salida}/${p.nombre}`;
    return correr(process.execPath, [pares, "juntar", `${f}-t3.png`, `${f}-t4.png`, `${f}.png`]).catch(() => {});
  }),
);
const norma = (s) => (s ?? "").toLowerCase().replace(/\s*\([^)]*\)$/, "").trim();
for (const p of pantallas) {
  console.log(`\n## ${p.nombre}`);
  if (p.falla3) console.log(`  FALLA T3: ${p.falla3}`);
  if (p.falla4) console.log(`  FALLA T4: ${p.falla4}`);
  if (!p.de3 || !p.de4) continue;
  // Las filas de la barra cambian de lugar: no son una diferencia.
  for (const k of ["de3", "de4"]) p[k] = p[k].filter((e) => !(e.caja[0] < 20 && e.caja[3] > 50));
  const resta = (a, b) => {
    const hay = new Set(b.map((e) => norma(e.nombre)));
    return [...new Set(a.filter((e) => !hay.has(norma(e.nombre))).map((e) => `${e.rol}: ${(e.nombre ?? "").slice(0, 70)}`))];
  };
  console.log("  solo en T3:", resta(p.de3, p.de4).join(" · "));
  console.log("  solo en T4:", resta(p.de4, p.de3).join(" · "));
  console.log("  apagado en T4:", p.de4.filter((e) => e.apagado).map((e) => e.nombre).join(" · "));
}
