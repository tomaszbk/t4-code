# /// script
# dependencies = ["aiohttp>=3.11,<4"]
# ///
"""Abre un chat y una pregunta en una instalación depurable y vacía del emulador.

Solo usa localhost. Valida el MIME, el tamaño y las referencias de las órdenes
sin escribir los archivos en disco. Con Ctrl+C se corta la redirección de adb.
"""
import argparse
import asyncio
import json
import re
import subprocess
from uuid import uuid4

from aiohttp import web

args = argparse.ArgumentParser(description=__doc__)
args.add_argument("serial")
args.add_argument("--solo-fotos", action="store_true")
args.add_argument("--fallar-primera", action="store_true")
args.add_argument("--texto-inicial", action="store_true")
args.add_argument("--campo-privado", action="store_true", help="Acepta únicamente el ejemplo inventado del README")
op = args.parse_args()
if not re.fullmatch(r"emulator-[0-9]+", op.serial):
    args.error("Se necesita un emulador")


def adb(*params, datos=None):
    return subprocess.check_output(["adb", "-s", op.serial, *params], input=datos, text=True).strip()


hilo = dict(id="a", title="Prueba de adjuntos", projectId="p", runtimeMode="approval-required",
            interactionMode="default", modelSelection=dict(instanceId="codex", model="simulado"))
pregunta = dict(id="prueba", question="Adjunta una foto o documento", allowCustomAnswer=True, options=[])
if op.texto_inicial:
    pregunta["initialAnswer"] = "Primera línea\nSegunda línea"
items = [dict(id="1", ordinal=1, type="assistant_message", text="Prueba local de T4."),
         dict(id="2", ordinal=2, type="user_input_request", status="pending", requestId="pedido-1", questions=[pregunta])]
capacidades = dict(questionAttachments=True)
archivo_simulado = "/demo/secrets/files/" + "a" * 32
if op.campo_privado:
    capacidades["pastedSecretFiles"] = True
if not op.solo_fotos:
    capacidades["fileAttachments"] = dict(maxUploadBytes=52428800)
modelo = dict(slug="simulado", name="Simulado", isDefault=True, capabilities={})
proveedor = dict(instanceId="codex", driver="codex", displayName="Demo", enabled=True, status="ready",
                 auth=dict(status="ok"), supportedRuntimeModes=["approval-required"], models=[modelo])
pendientes, recibidos, fotos = {}, {}, {}
rutas = web.RouteTableDef()


@rutas.post("/api/auth/websocket-ticket")
async def ticket(req):
    if req.headers.get("Authorization") != "Bearer ejemplo-local":
        raise web.HTTPUnauthorized()
    return web.json_response(dict(ticket="simulado"))


@rutas.get("/api/auth/session")
async def sesion(req):
    return web.json_response(dict(authenticated=True, permissions=["orchestration:operate", "orchestration:read"]))


@rutas.get("/api/orchestration/shell")
async def inicio(req):
    return web.json_response(dict(snapshotSequence=1, eventLogId="ejemplo", threads=[hilo],
                                  projects=[dict(id="p", title="Demo", workspaceRoot="/tmp/demo")]))


@rutas.post("/subir/{clave}")
async def subir(req):
    clave = req.match_info["clave"]
    meta = pendientes.pop(clave)
    total = 0
    foto = bytearray()
    async for bloque in req.content.iter_chunked(65536):
        total += len(bloque)
        if meta["type"] == "image":
            assert total <= 10 * 1024 * 1024
            foto.extend(bloque)
    assert req.content_type == meta["mimeType"] and total == meta["sizeBytes"], (meta, req.content_type, total)
    if op.fallar_primera:
        op.fallar_primera = False
        print("413 de prueba", meta, flush=True)
        raise web.HTTPRequestEntityTooLarge(max_size=0, actual_size=total)
    recibidos[clave] = dict(meta, id=clave)
    if foto:
        fotos[clave] = foto
    print("Recibido", meta, flush=True)
    return web.json_response({})


@rutas.get("/foto/{clave}")
async def descargar(req):
    clave = req.match_info["clave"]
    if clave not in fotos:
        raise web.HTTPNotFound()
    return web.Response(body=fotos[clave], content_type=recibidos[clave]["mimeType"])


def verificar(orden):
    if orden["type"] == "message.dispatch":
        assert orden["threadId"] == hilo["id"] and orden["creationSource"] == "mobile"
        assert orden["modelSelection"] == hilo["modelSelection"]
        assert all(item.get("messageId") != orden["messageId"] for item in items), "Mensaje duplicado"
        adjuntos = orden.get("attachments", [])
    elif orden["type"] == "runtime-request.respond":
        assert orden["requestId"] == "pedido-1"
        adjuntos = orden.get("attachmentsByQuestionId", {}).get("prueba", [])
    else:
        return
    referencia = op.campo_privado and archivo_simulado in orden.get("text", "")
    assert adjuntos or referencia, "Se envió una orden sin adjuntos"
    if op.campo_privado:
        assert "prueba4242" not in json.dumps(orden), "El ejemplo privado llegó al chat"
        if referencia:
            print("OK llegó sólo la referencia", flush=True)
    for a in adjuntos:
        assert recibidos[a["id"]] == a, a
    print("OK", orden["type"], [a["name"] for a in adjuntos], flush=True)
    if orden["type"] == "runtime-request.respond":
        items[1].update(status="completed", questionAnswer=orden)
        return items[1]
    items.append(dict(id=orden["messageId"], ordinal=len(items) + 1, type="user_message",
                      text=orden.get("text", ""), attachments=adjuntos, messageId=orden["messageId"]))
    return items[-1]


@rutas.get("/ws")
async def websocket(req):
    ws = web.WebSocketResponse()
    await ws.prepare(req)
    hilo_abierto = None
    async for mensaje in ws:
        datos = mensaje.json()
        for r in datos if isinstance(datos, list) else [datos]:
            tag, carga, valor = r.get("tag", ""), r.get("payload"), {}
            if r.get("_tag") == "Ping":
                await ws.send_json(dict(_tag="Pong"))
                continue
            if tag.endswith("subscribeShell") or tag.endswith("subscribeThread"):
                valores = [dict(kind="synchronized", throughSequence=1)]
                if tag.endswith("subscribeThread"):
                    hilo_abierto = r["id"]
                    valores.insert(0, dict(kind="snapshot", projection=dict(thread=hilo, turnItems=items)))
                await ws.send_json(dict(_tag="Chunk", requestId=r["id"], values=valores))
                continue
            if tag == "server.getConfig":
                valor = dict(environment=dict(label="Demo", capabilities=capacidades), providers=[proveedor])
            elif tag == "secrets.storePasted" and op.campo_privado:
                if carga != {"threadId": hilo["id"], "value": "prueba4242"}:
                    await ws.send_json(dict(_tag="Exit", requestId=r["id"], exit=dict(_tag="Failure", cause=[])))
                    continue
                print("OK se recibió el ejemplo en el campo privado", flush=True)
                valor = dict(file=archivo_simulado)
            elif tag == "attachments.createUploadUrl":
                clave = str(uuid4())
                pendientes[clave] = carga
                valor = dict(attachmentId=clave, relativeUrl="/subir/" + clave)
            elif tag == "orchestration.dispatchCommand":
                item = verificar(carga)
                if hilo_abierto and item:
                    evento = dict(kind="event", sequence=len(items), event=dict(type="turn-item.updated", payload=item))
                    await ws.send_json(dict(_tag="Chunk", requestId=hilo_abierto, values=[evento]))
                valor = dict(sequence=len(items))
            elif tag == "assets.createUrl":
                clave = carga["resource"].get("attachmentId")
                valor = dict(relativeUrl="/foto/" + clave if clave in fotos else "/project-favicon-missing")
            elif tag == "attachments.delete":
                fotos.pop(carga["attachmentId"], None)
            else:
                continue
            await ws.send_json(dict(_tag="Exit", requestId=r["id"], exit=dict(_tag="Success", value=valor)))
    return ws


async def probar():
    app = web.Application()
    app.add_routes(rutas)
    servidor = web.AppRunner(app, shutdown_timeout=1)
    await servidor.setup()
    await web.TCPSite(servidor, "127.0.0.1", 0).start()
    puerto = adb("reverse", "tcp:0", f"tcp:{servidor.addresses[0][1]}")
    try:
        if adb("shell", "run-as local.t4 sh -c 'if [ -e files/t4.db ] || [ -e files/T4 ]; then echo usada; fi'"):
            args.error("Se necesita una instalación nueva de T4 en un emulador descartable")
        equipo = dict(id="local", nombre="Equipo de prueba", url=f"http://127.0.0.1:{puerto}", token="ejemplo-local")
        adb("exec-in", 'run-as local.t4 sh -c "mkdir -p files/T4 && cat >files/T4/servers.json"', datos=json.dumps([equipo]))
        adb("shell", "am start -W local.t4/.Principal")
        print("Abrí Prueba de adjuntos. Ctrl+C para terminar.", flush=True)
        print(f"Para probar sin señal tras cerrar T4, usá adb -s {op.serial} reverse --remove tcp:{puerto}", flush=True)
        print(f"Para volver a conectar, usá adb -s {op.serial} reverse tcp:{puerto} tcp:{servidor.addresses[0][1]}", flush=True)
        await asyncio.Event().wait()
    finally:
        adb("reverse", "--remove", "tcp:" + puerto)
        await servidor.cleanup()


try:
    asyncio.run(probar())
except KeyboardInterrupt:
    pass
