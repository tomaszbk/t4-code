#!/bin/sh
# Escribe los agentes de prueba (los de T3 y el del guion) en el servidor de prueba. Correrlo antes de `serve`.
root=$(cd "$(dirname "$0")/../.." && pwd)
base="${T4_TEST_BASE:-$root/.local/t3-home}"
node="${T4_NODE:-$HOME/.local/opt/node-v26.14.0/bin/node}"
t3="${T4_T3CODE:-$HOME/.t3/projects/t4/.local/t3code}/apps/server/scripts/dev-replay-agent.ts"
mkdir -p "$base/userdata"
agent() { # id, nombre, argumentos
  printf '"%s":{"displayName":"%s","driver":"acpRegistry","environment":[],"config":{"source":"local","commandPath":"%s","commandArgs":[%s]}}' "$1" "$2" "$node" "$3"
}
# Codex y Claude, apagados: un hilo creado sin elegir agente gastaría la suscripción. Para usarlos, T4_TEST_REAL=1,
# eligiendo siempre Luna o Haiku a mano.
real=true; [ -n "$T4_TEST_REAL" ] || real=false
# Los títulos también los escribe el guion: por defecto los pide a Codex, y gastarían modelo.
printf '{"textGenerationModelSelection":{"instanceId":"guion","model":"guion"},"providerInstances":{%s,%s,%s,"codex":{"driver":"codex","enabled":%s},"claudeAgent":{"driver":"claudeAgent","enabled":%s}}}\n' \
  "$(agent devReplay 'Replay (dev)' "\"$t3\"")" \
  "$(agent devReplay2 'Replay v2 (dev)' "\"$t3\",\"--acp-v2\"")" \
  "$(agent guion 'Guion' "\"$root/tools/test-server/script-agent.mjs\"")" \
  "$real" "$real" \
  > "$base/userdata/settings.json"
