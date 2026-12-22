# Contratos de T3

`export.ts` genera el JSON Schema del subconjunto que usa T4, desde una copia de T3 Code en la versión fijada.

```sh
cd <copia de t3code> && pnpm install --frozen-lockfile --ignore-scripts --filter '@t3tools/contracts...'
node tools/contracts/export.ts <copia de t3code> <salida>
```

La copia de trabajo está en `.local/t3code` y la salida en `.local/schema` (fuera de git). Nunca se escribe en `t4-refs/`.
