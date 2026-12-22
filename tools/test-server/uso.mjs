// Datos inventados para Usage: historiales de Claude y de Codex, y un "hub" que informa límites de cuentas que no
// existen. Nada sale de esta PC.
//
//   node tools/test-server/uso.mjs armar <base del servidor de prueba>   escribe los historiales y los configura
//   node tools/test-server/uso.mjs hub [puerto]                          contesta los límites (3918)
//
// `armar` va con el servidor apagado. Claude y Codex quedan prendidos con un programa que no existe: el servidor
// lee su historial inventado, y no los puede arrancar.
import { createServer } from "node:http";
import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [, , que, dato] = process.argv;
const PUERTO = Number(process.env.T4_HUB ?? 3918);
const DIA = 86_400_000;
const linea = (v) => `${JSON.stringify(v)}\n`;
// Siempre los mismos números.
let semilla = 7;
const azar = () => (semilla = (semilla * 48271) % 2147483647) / 2147483647;
const entre = (a, b) => Math.round(a + azar() * (b - a));

function armar(base) {
  if (!base || /\/\.t3\/?($|userdata)/.test(base)) throw new Error("falta la base de prueba");
  const raiz = join(base, "uso");
  rmSync(raiz, { recursive: true, force: true });
  const claude = join(raiz, "claude");
  const codex = join(raiz, "codex");
  const ahora = Date.now();
  let n = 0;
  for (let d = 0; d < 60; d++) {
    if (d > 2 && azar() < 0.2) continue;
    for (const [i, modelo] of ["claude-opus-5-6", "claude-sonnet-5-6", "claude-haiku-5-5"].entries()) {
      if (azar() < 0.25 * i) continue;
      const sesion = `c-${d}-${i}`;
      let texto = "";
      for (let k = 0; k < entre(3, 9); k++) {
        n++;
        texto += linea({
          type: "assistant",
          timestamp: new Date(ahora - d * DIA - entre(5, 1200) * 60_000).toISOString(),
          requestId: `req_${n}`,
          sessionId: sesion,
          message: {
            id: `msg_${n}`,
            model: modelo,
            usage: {
              input_tokens: entre(2_000, 40_000),
              cache_read_input_tokens: entre(200_000, 2_500_000),
              cache_creation_input_tokens: entre(10_000, 180_000),
              output_tokens: entre(1_000, 30_000),
            },
          },
        });
      }
      const en = join(claude, "projects", "-inventado");
      mkdirSync(en, { recursive: true });
      writeFileSync(join(en, `${sesion}.jsonl`), texto);
    }
    const dia = new Date(ahora - d * DIA);
    const en = join(codex, "sessions", ...dia.toISOString().slice(0, 10).split("-"));
    mkdirSync(en, { recursive: true });
    const hora = (k) => new Date(+dia - (600 - k * 20) * 60_000).toISOString();
    let texto = linea({ type: "session_meta", timestamp: hora(0), payload: { type: "session_meta", id: `x-${d}` } });
    texto += linea({
      type: "turn_context",
      timestamp: hora(0),
      payload: { type: "turn_context", model: d % 3 ? "gpt-6.3" : "gpt-inventado" },
    });
    for (let k = 1; k < entre(4, 14); k++) {
      const cached_input_tokens = entre(80_000, 900_000);
      const input_tokens = cached_input_tokens + entre(5_000, 90_000);
      const output_tokens = entre(2_000, 40_000);
      const last_token_usage = {
        input_tokens, cached_input_tokens, output_tokens,
        reasoning_output_tokens: Math.round(output_tokens * 0.6), total_tokens: input_tokens + output_tokens,
      };
      texto += linea({ type: "event_msg", timestamp: hora(k), payload: { type: "token_count", info: { last_token_usage } } });
    }
    writeFileSync(join(en, `rollout-${dia.toISOString().slice(0, 19).replaceAll(":", "-")}-x-${d}.jsonl`), texto);
  }
  const ajustes = join(base, "userdata", "settings.json");
  const s = JSON.parse(readFileSync(ajustes, "utf8"));
  const de = (driver, homePath) => ({
    driver, enabled: true, usageAccess: "allowed", config: { homePath, binaryPath: "/no/existe" },
  });
  s.providerInstances.codex = de("codex", codex);
  s.providerInstances.claudeAgent = de("claudeAgent", claude);
  s.usageLimitSources = {
    inventado: { kind: "cliproxy", label: "Hub inventado", url: `http://127.0.0.1:${PUERTO}`, managementKey: "inventada" },
  };
  writeFileSync(ajustes, JSON.stringify(s, null, 2));
}

const CUENTAS = [
  ["uno.json", "a", "codex", "ana@example.com", 62, 78, 1],
  ["dos.json", "b", "codex", "beto@example.net", 18, 35, 0],
  ["tres.json", "c", "claude", "ana@example.com", 41, 66],
];

function hub() {
  const en = (minutos) => Math.round(Date.now() / 1000 + minutos * 60);
  const iso = (minutos) => new Date(Date.now() + minutos * 60_000).toISOString();
  const contestar = (url, cuenta) => {
    const [, , , , sesion, semana, vales] = cuenta;
    if (url.endsWith("/rate-limit-reset-credits")) {
      const vale = { id: "vale", status: "available", reset_type: "codex_rate_limits", expires_at: iso(9 * 1440) };
      return { credits: vales ? [vale] : [] };
    }
    if (url.includes("anthropic")) {
      return {
        five_hour: { utilization: sesion, resets_at: iso(133) },
        seven_day: { utilization: semana, resets_at: iso(3 * 1440 + 190) },
      };
    }
    return {
      plan_type: "plus",
      rate_limit: {
        primary_window: { used_percent: sesion, reset_at: en(95 + sesion), limit_window_seconds: 18_000 },
        secondary_window: { used_percent: semana, reset_at: en(2 * 1440 + semana * 9), limit_window_seconds: 604_800 },
      },
    };
  };
  createServer(async (pide, sale) => {
    let cuerpo = "";
    for await (const parte of pide) cuerpo += parte;
    const dar = (v, status = 200) => {
      sale.writeHead(status, { "content-type": "application/json" });
      sale.end(JSON.stringify(v));
    };
    const camino = new URL(pide.url, "http://x").pathname;
    if (camino.endsWith("/auth-files")) {
      return dar({
        files: CUENTAS.map(([id, auth_index, provider, email]) => ({
          id, name: id, auth_index, provider, email,
          ...(provider === "codex" && { id_token: { chatgpt_account_id: `cuenta-${auth_index}` } }),
        })),
      });
    }
    if (!camino.endsWith("/api-call")) return dar({}, 404);
    const { auth_index, url } = JSON.parse(cuerpo);
    const cuenta = CUENTAS.find((c) => c[1] === auth_index);
    // Usar un vale no hace nada: contesta que no había qué reiniciar.
    const body = url.endsWith("/consume") ? { code: "nothing_to_reset" } : contestar(url, cuenta);
    dar({ status_code: 200, body: JSON.stringify(body) });
  }).listen(PUERTO, "127.0.0.1");
}

if (que === "armar") armar(dato);
else if (que === "hub") hub();
else throw new Error("armar <base> | hub");
