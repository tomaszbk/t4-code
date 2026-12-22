#!/usr/bin/env python3
"""Reduce el esquema exportado de los ítems de un hilo a lo que mira `tests/turn_items.rs`.

Uso: resumir.py <OrchestrationV2TurnItem.json> > turn-items.json

El esquema sale de `tools/contracts/export.ts`. Se corre al actualizar la versión de T3; después,
`cargo test -p t3-wire` dice qué campos aparecieron, cambiaron o se fueron.

Forma del resumen: "string" | "integer" | "number" | "boolean" | "null" | "any",
{"e":[valores]} enumeración, {"u":[…]} unión, {"a":…} lista, {"o":{campo: …}} objeto (con `?`
si el campo puede faltar), {"m":…} mapa de claves libres.
"""
import json
import sys


def resumir(s):
    if s is True or "$ref" in s:
        return "any"
    if "anyOf" in s or "oneOf" in s:
        partes = []
        for x in s.get("anyOf") or s.get("oneOf"):
            r = resumir(x)
            for p in r["u"] if isinstance(r, dict) and "u" in r else [r]:
                if p not in partes:
                    partes.append(p)
        return partes[0] if len(partes) == 1 else {"u": partes}
    if "enum" in s:
        return {"e": s["enum"]}
    if "const" in s:
        return {"e": [s["const"]]}
    t = s.get("type")
    if t == "array":
        return {"a": resumir(s["items"]) if isinstance(s.get("items"), dict) else "any"}
    if t == "object":
        if s.get("properties"):
            req = set(s.get("required", []))
            return {"o": {k + ("" if k in req else "?"): resumir(v) for k, v in s["properties"].items()}}
        extra = s.get("additionalProperties")
        return {"m": resumir(extra) if isinstance(extra, dict) and extra else "any"}
    return t if t in ("string", "integer", "number", "boolean", "null") else "any"


esquema = json.load(open(sys.argv[1]))["schema"]
variantes = [v for v in esquema["anyOf"]]
campos = {v["properties"]["type"]["enum"][0]: resumir(v)["o"] for v in variantes}
comunes = {
    k: v
    for k, v in next(iter(campos.values())).items()
    if k != "type" and all(c.get(k) == v for c in campos.values())
}
lineas = [f'"_comunes": {json.dumps({"o": comunes}, ensure_ascii=False, separators=(",", ":"))}']
for tipo, c in campos.items():
    propios = {k: v for k, v in c.items() if k != "type" and k not in comunes}
    lineas.append(f'"{tipo}": {json.dumps({"o": propios}, ensure_ascii=False, separators=(",", ":"))}')
print("{\n" + ",\n".join(lineas) + "\n}")
