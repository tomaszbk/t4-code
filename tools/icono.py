#!/usr/bin/env python3
"""Rehace assets/T4.icns, docs/icon.svg y docs/icon-180.png desde assets/icon.svg.

  tools/icono.py     necesita Google Chrome, que es quien dibuja el SVG

El de Android se dibuja aparte, en apps/t4-android/res/drawable: fondo_icono.xml y vidrio.xml.
"""
import base64, json, os, re, shutil, subprocess, tempfile

root = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
chrome = os.environ.get("CHROME", "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")
svg = open(f"{root}/assets/icon.svg", encoding="utf-8").read()
# iOS recorta las esquinas solo: ahí va cuadrado y sin el filo.
cuadrado = re.sub(r'<use[^>]*url\(#filo-losa\)[^>]*/>', "", svg.replace('rx="240"', "", 1))

# En la Mac la losa ocupa 824 de 1024 y lleva sombra; en los tamaños chicos, un poco más.
pedidos = [(f"mac-{n}", svg, n, {16: 14, 32: 28}.get(n, round(n * 824 / 2048) * 2)) for n in (16, 32, 64, 128, 256, 512, 1024)]
pedidos.append(("180", cuadrado, 180, 180))
# El ancho va escrito en el SVG porque de él dependen sus versiones chicas.
datos = [[a, s.replace("<svg ", f'<svg width="{m}" height="{m}" ', 1), n, m] for a, s, n, m in pedidos]
pagina = """<!doctype html><meta charset="utf-8"><body><script>
Promise.all(%s.map(async ([name, svg, n, m]) => {
  const img = new Image(); img.src = "data:image/svg+xml," + encodeURIComponent(svg); await img.decode();
  const c = document.createElement("canvas"); c.width = c.height = n;
  const x = c.getContext("2d");
  if (m < n) { x.shadowColor = "#0006"; x.shadowBlur = n * .028; x.shadowOffsetY = n * .011; }
  x.drawImage(img, (n - m) / 2, (n - m) / 2, m, m);
  return `<p>${name} ${c.toDataURL().split(",")[1]}</p>`;
})).then((all) => document.body.innerHTML = all.join(""));
</script>""" % json.dumps(datos).replace("</", "<\\/")

with tempfile.TemporaryDirectory() as tmp:
    open(f"{tmp}/p.html", "w", encoding="utf-8").write(pagina)
    dom = subprocess.run([chrome, "--headless=new", f"--user-data-dir={tmp}/perfil", "--no-first-run",
                          "--force-color-profile=srgb", "--virtual-time-budget=5000", "--dump-dom", f"file://{tmp}/p.html"],
                         capture_output=True, text=True, check=True, timeout=60).stdout
    png = {a: base64.b64decode(b) for a, b in re.findall(r"<p>(\S+) (\S+)</p>", dom)}
    assert len(png) == len(pedidos), "Chrome no dibujó todos los tamaños"
    os.mkdir(f"{tmp}/T4.iconset")
    for n in (16, 32, 128, 256, 512):
        for px, nombre in ((n, f"{n}x{n}"), (2 * n, f"{n}x{n}@2x")):
            open(f"{tmp}/T4.iconset/icon_{nombre}.png", "wb").write(png[f"mac-{px}"])
    subprocess.run(["iconutil", "-c", "icns", f"{tmp}/T4.iconset", "-o", f"{root}/assets/T4.icns"], check=True)
open(f"{root}/docs/icon-180.png", "wb").write(png["180"])
shutil.copyfile(f"{root}/assets/icon.svg", f"{root}/docs/icon.svg")
