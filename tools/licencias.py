#!/usr/bin/env python3
"""Las licencias de todo lo que va adentro de los paquetes, para repartirlas con ellos.

    tools/licencias.py > LICENSES.txt

Primero THIRD_PARTY_NOTICES.md y después cada crate de las apps, con el texto que trae. Las que
tienen el mismo texto van juntas. Sin red: Cargo ya bajó todo.
"""

import json
import subprocess
from pathlib import Path

NOMBRES = ("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE", "THIRD_PARTY", "OFL")
raiz = Path(__file__).resolve().parent.parent
crates = {}
for plataforma in ["aarch64-apple-darwin", "aarch64-linux-android"]:
    orden = ["cargo", "metadata", "--offline", "--format-version=1", "--filter-platform", plataforma]
    todo = json.loads(subprocess.run(orden, cwd=raiz, check=True, capture_output=True).stdout)
    nodos = {n["id"]: n for n in todo["resolve"]["nodes"]}
    faltan = [p["id"] for p in todo["packages"] if p["name"] in ("t4", "t4-android")]
    van = set()
    while faltan:
        de = faltan.pop()
        if de not in van:
            van.add(de)
            # Lo que solo se usa para probar no va adentro.
            deps = nodos[de]["deps"]
            faltan += [d["pkg"] for d in deps if any(k["kind"] != "dev" for k in d["dep_kinds"])]
    crates |= {p["id"]: p for p in todo["packages"] if p["id"] in van and p["source"]}

textos, sin_texto = {}, []
for p in sorted(crates.values(), key=lambda p: (p["name"], p["version"])):
    nombre = f"{p['name']} {p['version']} ({p['license'] or 'see its license file'})"
    carpeta = Path(p["manifest_path"]).parent
    suyos = []
    # Las de un repositorio con varias la tienen arriba de todo.
    lugares = [carpeta, *carpeta.parents] if p["source"].startswith("git") else [carpeta]
    for lugar in lugares:
        if "checkouts" not in lugar.parts[:-2] and lugar != carpeta:
            break
        archivos = (a for a in lugar.iterdir() if a.is_file() and a.name.upper().startswith(NOMBRES))
        suyos += sorted(archivos)
    if not suyos:
        sin_texto.append(f"{nombre}  {p['repository'] or ''}")
    for a in suyos:
        textos.setdefault(a.read_text(errors="replace").strip(), []).append(nombre)

print((raiz / "THIRD_PARTY_NOTICES.md").read_text())
print("# Rust crates")
for texto, quienes in textos.items():
    print("\n" + "=" * 80 + "\n" + "\n".join(quienes) + "\n" + "-" * 80 + "\n" + texto)
print("\n" + "=" * 80 + "\nPublished without a license file, under the license they declare:\n")
print("\n".join(sin_texto))
