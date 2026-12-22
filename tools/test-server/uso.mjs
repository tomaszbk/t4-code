// Datos inventados para Usage: historiales de Claude y de Codex.
// Nada sale de esta PC.
//
//   node tools/test-server/uso.mjs armar <base del servidor de prueba>   escribe los historiales y los configura
//
// `armar` va con el servidor apagado. Claude y Codex quedan prendidos con un programa que no existe: el servidor
// lee su historial inventado, y no los puede arrancar.
import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [, , que, dato] = process.argv;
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
  writeFileSync(ajustes, JSON.stringify(s, null, 2));
}

if (que === "armar") armar(dato);
else throw new Error("armar <base>");
