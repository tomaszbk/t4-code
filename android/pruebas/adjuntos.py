"""Prueba el menú nativo con un chat de prueba abierto en el emulador.

Pasar el serial y las coordenadas del + en píxeles. Se puede repetir con
el teclado abierto, en una respuesta o con --solo-fotos para un servidor viejo.
No elige archivos ni abre la cámara.
"""
import argparse
import re
import subprocess
import time
import xml.etree.ElementTree as ET

args = argparse.ArgumentParser(description=__doc__)
args.add_argument("serial", type=str)
args.add_argument("x", type=int)
args.add_argument("y", type=int)
args.add_argument("--solo-fotos", action="store_true")
args.add_argument("--campo-privado", action="store_true")
op = args.parse_args()
if not re.fullmatch(r"emulator-[0-9]+", op.serial):
    args.error("Se necesita un emulador")


def shell(*params):
    return subprocess.check_output(["adb", "-s", op.serial, "shell", *map(str, params)], text=True)


def opciones(esperadas):
    time.sleep(0.4)
    archivo = "/data/local/tmp/t4-adjuntos.xml"
    try:
        shell("uiautomator", "dump", archivo)
        menu = ET.fromstring(shell("cat", archivo))
    finally:
        shell("rm", "-f", archivo)
    filas = [n for n in menu.iter("node") if n.get("package") == "local.t4" and n.get("text")]
    assert [n.get("text") for n in filas] == esperadas, "Faltan opciones o cambió el orden"
    return [list(map(int, re.findall(r"\d+", n.get("bounds")))) for n in filas]


assert any("local.t4/" in linea and "ResumedActivity" in linea for linea in shell("dumpsys", "activity", "activities").splitlines())
shell("input", "tap", op.x, op.y)
privado = ["Add Secret"] if op.campo_privado else []
if op.solo_fotos:
    opciones(["Take Photo", "Photo Library"] + privado)
else:
    filas = opciones(["Take Photo or Video", "Photo Library", "Choose Files"] + privado)
    x, y, derecha, abajo = filas[0]
    shell("input", "tap", (x + derecha) // 2, (y + abajo) // 2)
    opciones(["Take Photo", "Record Video"])
shell("input", "keyevent", "BACK")
print("OK")
