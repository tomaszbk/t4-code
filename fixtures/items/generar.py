#!/usr/bin/env python3
"""Hilos inventados con la forma de `getThreadProjection`. No hay datos reales.

  generar.py todos            > todos.json   un turno por cada tipo de ítem (y uno desconocido)
  generar.py largo [TURNOS]   > largo.json   muchos turnos con de todo (para medir)
"""
import json
import sys
from datetime import datetime, timedelta, timezone

INICIO = datetime(2026, 1, 15, 9, 0, 0, tzinfo=timezone.utc)
HILO = "hilo-de-muestra"


class Hilo:
    def __init__(self):
        self.t = INICIO
        self.runs, self.items = [], []

    def hora(self, segundos=0):
        self.t += timedelta(seconds=segundos)
        return self.t.strftime("%Y-%m-%dT%H:%M:%S.") + f"{self.t.microsecond // 1000:03d}Z"

    def turno(self, texto, estado="completed", **extra):
        n = len(self.runs) + 1
        self.run = f"turno-{n}"
        self.runs.append({
            "id": self.run, "threadId": HILO, "ordinal": n, "providerInstanceId": "claudeAgent",
            "modelSelection": {"instanceId": "claudeAgent", "model": "claude-haiku-4-5"},
            "status": estado, "requestedAt": self.hora(60), "startedAt": self.hora(1),
        })
        self.item("user_message", 0, messageId=f"mensaje-{n}", inputIntent="turn_start",
                  createdBy=extra.pop("createdBy", "user"), creationSource="web", text=texto,
                  attachments=extra.pop("attachments", []), **extra)

    def item(self, tipo, dura=2, estado="completed", titulo=None, **campos):
        empieza = self.hora(0.3)
        termina = self.hora(dura)
        abierto = estado in ("running", "waiting", "pending")
        i = len(self.items) + 1
        self.items.append({
            "id": f"item-{i}", "threadId": HILO, "runId": self.run, "nodeId": None,
            "providerThreadId": None, "providerTurnId": None, "nativeItemRef": None,
            "parentItemId": None, "ordinal": i, "status": estado, "title": titulo,
            "startedAt": empieza, "completedAt": None if abierto else termina,
            "updatedAt": termina, "type": tipo, **campos,
        })

    def dice(self, texto, **extra):
        self.item("assistant_message", 3, messageId=f"respuesta-{len(self.items)}", text=texto,
                  streaming=False, **extra)

    def proyeccion(self, titulo):
        vacias = ["attempts", "nodes", "subagents", "providerSessions", "providerThreads",
                  "providerTurns", "runtimeRequests", "messages", "plans", "checkpointScopes",
                  "checkpoints", "contextHandoffs", "contextTransfers"]
        return {
            "thread": {"id": HILO, "title": titulo, "worktreePath": "/proyecto/faro"},
            "runs": self.runs, **{k: [] for k in vacias}, "turnItems": self.items,
            "visibleTurnItems": [
                {"position": n, "visibility": "local", "sourceThreadId": HILO,
                 "sourceItemId": i["id"], "item": i} for n, i in enumerate(self.items)],
            "updatedAt": self.hora(),
        }


DIFF = """--- a/src/marea.rs
+++ b/src/marea.rs
@@ -1,6 +1,9 @@
 pub fn altura(hora: f32) -> f32 {
-    hora.sin()
+    let fase = hora / 12.4 * std::f32::consts::TAU;
+    1.8 + 1.1 * fase.sin()
 }
 
-pub fn sube(hora: f32) -> bool {
+/// Si el agua viene subiendo.
+pub fn sube(hora: f32) -> bool {
+    // Media hora alcanza para notarlo.
     altura(hora + 0.5) > altura(hora)
"""


def todos():
    h = Hilo()

    h.turno("notification")
    h.item("notification", summary="Revisar el cálculo de mareas", outcome="completed",
           source={"kind": "delegated_task", "childThreadId": "hilo-hijo", "taskIds": ["t1"]})
    h.item("notification", summary="cargo test --release", outcome="failed",
           source={"kind": "background_command"})
    h.item("notification", summary="La propuesta #42 ya tiene las pruebas en verde", outcome="updated",
           source={"kind": "monitor"})
    h.dice("Los tres avisos llegaron mientras trabajaba.")

    h.turno("user_message", createdBy="agent", senderThreadId="hilo-otro", attachments=[
        {"type": "image", "id": "a1", "name": "faro.png", "mimeType": "image/png", "sizeBytes": 48213},
        {"type": "file", "id": "a2", "name": "mareas.csv", "mimeType": "text/csv", "sizeBytes": 912}],
        modelSwitch={"from": {"instanceId": "claudeAgent", "model": "claude-haiku-4-5"},
                     "to": {"instanceId": "codex", "model": "gpt-5-codex"}})
    h.dice("Recibido, con sus dos archivos.")

    h.turno("assistant_message")
    h.dice("Primero miro cómo se calcula la altura.", phase="commentary")
    h.dice("""## La marea ya se calcula bien

La función usaba la hora como si fueran radianes. Ahora convierte primero:

1. Toma el ciclo de **12,4 horas**.
2. Lo pasa a una fase con `TAU`.

| Hora | Antes | Ahora |
|-----:|------:|------:|
| 0    | 0,00  | 1,80  |
| 3    | 0,14  | 2,90  |

```rust
let fase = hora / 12.4 * std::f32::consts::TAU;
```

Falta decidir si el puerto usa la *misma* amplitud. Ver [la tabla](https://example.com/mareas).""",
           phase="final_answer")

    h.turno("reasoning")
    h.item("reasoning", 8, text="**Buscando el error**\n\nLa altura sale negativa de noche. "
           "El seno recibe horas, no radianes, así que la fase está mal.", streaming=False)
    h.dice("Encontré el error en la fase.")

    h.turno("proposed_plan")
    h.item("proposed_plan", planId="p1", streaming=False, markdown="""# Corregir las mareas

1. Convertir la hora a fase en `src/marea.rs`.
2. Agregar pruebas para la bajamar y la pleamar.
3. Mostrar la próxima pleamar en la pantalla del faro.

**Riesgo:** la amplitud cambia según el puerto.""")

    h.turno("todo_list")
    h.item("todo_list", planId="p2", explanation="Quedan dos pasos.", estado="running", steps=[
        {"id": "1", "text": "Convertir la hora a fase", "status": "completed", "durationMs": 14000},
        {"id": "2", "text": "Agregar las pruebas", "status": "running"},
        {"id": "3", "text": "Mostrar la próxima pleamar", "status": "pending"}])

    preguntas = [
        {"id": "q1", "header": "Unidad", "question": "¿En qué unidad mostramos la altura?",
         "options": [{"label": "Metros", "description": "Como las tablas oficiales"},
                     {"label": "Pies", "description": "Como las cartas viejas"}]},
        {"id": "q2", "header": "Puertos", "question": "¿Qué puertos incluimos?", "multiSelect": True,
         "options": [{"label": "Norte", "description": "El del faro"},
                     {"label": "Sur", "description": "El de pescadores"}]}]
    h.turno("user_input_request")
    h.item("user_input_request", requestId="r1", questions=preguntas, questionAnswer={
        "requestId": "r1", "attachmentsByQuestionId": {}, "answers": {"q1": "Metros", "q2": ["Norte", "Sur"]}})
    h.item("user_input_request", requestId="r2", questions=preguntas[:1], estado="cancelled")
    h.item("user_input_request", requestId="r3", questions=preguntas, estado="waiting")

    h.turno("file_change")
    h.item("file_change", titulo="Changed files", fileName="/proyecto/faro/src/marea.rs",
           operation="edit", additions=6, deletions=2, diffStr=DIFF)
    h.item("file_change", fileName="/proyecto/faro/src/puerto.rs", operation="create",
           newStr="pub struct Puerto {\n    pub nombre: String,\n    pub amplitud: f32,\n}\n")
    h.item("file_change", fileName="/proyecto/faro/README.md", operation="edit",
           oldStr="Mareas aproximadas.", newStr="Mareas con ciclo de 12,4 horas.")
    h.item("file_change", fileName="/proyecto/faro/src/viejo.rs", operation="delete")
    h.item("file_change", fileName="/proyecto/faro/bloqueado.rs", operation="edit", estado="failed")

    h.turno("command_execution")
    h.item("command_execution", titulo="Ran command", input="cargo test marea", exitCode=0,
           description="Corre las pruebas de la marea",
           output="running 3 tests\ntest altura ... ok\ntest sube ... ok\ntest baja ... ok\n\ntest result: ok. 3 passed")
    h.item("command_execution", input="cargo clippy", exitCode=101,
           output="error: unused variable: `hora`\n --> src/marea.rs:9:12")
    h.item("command_execution", input="ls /proyecto/faro", outputOmitted=True, exitCode=0)
    h.item("command_execution", input="sleep 600", estado="interrupted")
    h.item("command_execution", input="Preparing workspace", titulo="Workspace ready", exitCode=0)

    h.turno("file_search")
    h.item("file_search", pattern="fase", results=[
        {"fileName": "src/marea.rs", "line": 2, "preview": "let fase = hora / 12.4 * TAU;"},
        {"fileName": "src/marea.rs", "line": 3, "preview": "1.8 + 1.1 * fase.sin()"}])
    h.item("file_search", pattern="**/*.csv", results=[{"fileName": "datos/mareas.csv"}])
    h.dice("Solo se usa en un archivo.")

    h.turno("web_search")
    h.item("web_search", patterns=["periodo de la marea semidiurna"], results=[
        {"title": "Mareas semidiurnas", "url": "https://example.com/mareas", "snippet": "Un ciclo dura 12,4 horas."},
        {"title": "Tablas de pleamar", "url": "https://example.org/tablas", "snippet": "Por puerto."}])
    h.dice("El ciclo dura 12,4 horas.")

    opciones = [{"decision": "accept", "label": "Permitir"},
                {"decision": "acceptForSession", "label": "Permitir en este hilo"},
                {"decision": "decline", "label": "Rechazar", "warning": None}]
    h.turno("approval_request")
    h.item("approval_request", requestId="a1", requestKind="command", prompt="cargo publish",
           reason="Sube el paquete al registro", options=opciones, estado="waiting")
    h.item("approval_request", requestId="a2", requestKind="file-change",
           prompt="Cambiar src/marea.rs", options=opciones)

    h.turno("checkpoint")
    h.dice("Listo: tres archivos cambiados.")
    h.item("checkpoint", 0, checkpointId="c1", scopeId="s1", files=[
        {"path": "src/marea.rs", "kind": "modified", "additions": 6, "deletions": 2},
        {"path": "src/puerto.rs", "kind": "added", "additions": 4, "deletions": 0},
        {"path": "src/viejo.rs", "kind": "deleted", "additions": 0, "deletions": 31}])

    h.turno("run_interrupt_request")
    h.dice("Empiezo a revisar")
    h.item("run_interrupt_request", message="Interrupt requested", estado="running")

    h.turno("run_interrupt_result", estado="interrupted")
    h.dice("Empiezo a revisar los puertos")
    h.item("run_interrupt_result", message="Interrupted by user", estado="interrupted")

    h.turno("system_notice")
    h.item("system_notice", message="Se reanudó la sesión del agente", level="info")
    h.item("system_notice", message="El servidor «puertos» pide iniciar sesión", level="warning",
           mcpSignIn={"server": "puertos"})
    h.item("system_notice", message="No se pudo cargar la configuración del proyecto", level="error")

    h.turno("error", estado="failed")
    h.item("error", estado="failed", failure={
        "class": "usage_limit", "code": "rate_limit", "retryable": True,
        "message": "Llegaste al límite de uso. Vuelve a las 14:00."})

    h.turno("error que reintenta")
    h.item("error", estado="running", failure={
        "class": "transport_error", "code": None, "retryable": True, "message": "Se cortó la conexión con el proveedor"},
        retry={"attempt": 2, "maxAttempts": 5, "retryDelayMs": 8000})

    h.turno("compaction")
    h.item("compaction", 12, driver="claude", beforeTokenCount=182000, afterTokenCount=21000,
           summary="Se corrigió la fase de la marea y faltan las pruebas.")
    h.dice("Sigo con las pruebas.")

    h.turno("handoff")
    h.item("handoff", contextHandoffId="x1", strategy="full_thread_summary",
           fromProviderInstanceIds=["claudeAgent"], fromProviderThreadIds=["p1"],
           fromModelSelections=[{"instanceId": "claudeAgent", "model": "claude-haiku-4-5"}],
           toProviderInstanceId="codex", toProviderThreadId="p2", toModel="gpt-5-codex",
           summary="Resumen del hilo para el modelo nuevo.")
    h.dice("Sigo desde acá.")

    h.turno("fork")
    h.item("fork", source={"type": "run", "runId": "r0", "threadId": "hilo-origen"}, targetThreadId=HILO)
    h.dice("Este hilo salió de otro.")

    h.turno("thread_created")
    h.item("thread_created", titulo="Pruebas de la bajamar", targetThreadId="hilo-nuevo",
           targetRunId=None, targetModel="claude-haiku-4-5", targetProviderInstanceId="claudeAgent")
    h.dice("Lo dejé andando aparte.")

    h.turno("secret_request")
    for estado, situacion in (("completed", "saved"), ("completed", "declined"), ("waiting", "pending")):
        h.item("secret_request", label="CLAVE_DEL_PUERTO", reason="Para leer las tablas del puerto",
               secretStatus=situacion, estado=estado)

    h.turno("link_request")
    h.item("link_request", reason="El simulador está en otra máquina", linkStatus="pending",
           label="taller", requestedAccess="approval-required", estado="waiting")
    h.item("link_request", reason="El simulador está en otra máquina", linkStatus="linked",
           label="taller", linkedLabel="Taller", linkedAccess="auto-accept-edits")

    h.turno("feedback_request")
    h.item("feedback_request", feedbackStatus="pending", estado="waiting", preview={
        "kind": "bug", "subject": "El buscador ignora los acentos", "expected": "Que «marea» encuentre «mareá»",
        "actual": "No encuentra nada", "workaround": "Buscar por la raíz", "trace": None})

    h.turno("handoff_request")
    h.item("handoff_request", handoffStatus="accepted", label="taller", acceptedLabel="Taller",
           continuationPrompt="Seguí con las pruebas de la bajamar")

    h.turno("subagent")
    h.item("subagent", 40, titulo="Revisar las pruebas", subagentId="s1", origin="app_owned",
           driver="claudeAgent", providerInstanceId="claudeAgent", childThreadId="hilo-hijo",
           prompt="Revisá las pruebas de la marea.", result="Las tres pruebas cubren el ciclo entero.")
    h.item("subagent", titulo="Buscar otras tablas", subagentId="s2", origin="app_owned",
           driver="codex", providerInstanceId="codex", childThreadId="hilo-hijo-2",
           prompt="Buscá tablas de otros puertos.", result=None, progress="Leyendo datos/", estado="running")
    h.item("subagent", titulo="Medir la amplitud", subagentId="s3", origin="provider_native",
           driver="claudeAgent", providerInstanceId="claudeAgent", childThreadId=None,
           prompt="Medí la amplitud.", result="No hay datos del puerto sur.", estado="failed")

    h.turno("dynamic_tool")
    h.item("dynamic_tool", titulo="Read src/marea.rs", toolName="Read",
           input={"file_path": "/proyecto/faro/src/marea.rs"}, output="pub fn altura…")
    h.item("dynamic_tool", toolName="Skill", input={"skill": "revisar-mareas"}, output="Cargada")
    h.item("dynamic_tool", toolName="WebFetch", input={"url": "https://example.com/mareas"}, output="Texto")
    h.item("dynamic_tool", toolName="mcp__puertos__buscar_tabla",
           input={"puerto": "norte", "mes": 3}, output=[{"type": "text", "text": "31 filas"}])
    h.item("dynamic_tool", titulo="Mide el oleaje", toolName="Oleaje", input={"metros": 2}, output={"ok": True})
    h.item("dynamic_tool", toolName="mcp__puertos__borrar", input={"puerto": "sur"}, estado="failed",
           output="No tenés permiso para borrar tablas")

    h.turno("desconocido")
    h.item("holograma", titulo="Holograma del puerto", formato="cubo", lados=6, escena={"a": 1})
    return h.proyeccion("Todos los tipos de ítem")


def largo(turnos):
    h = Hilo()
    parrafo = ("La marea sube dos veces por día y el faro lo anota. Cuando el viento viene del sur, "
               "la altura cambia **unos centímetros** y conviene mirar `altura(hora)` otra vez. ")
    for n in range(turnos):
        h.turno(f"Paso {n + 1}: revisá la marea del día {n + 1} y corregí lo que haga falta.")
        h.item("reasoning", 4, streaming=False, text=f"**Mirando el día {n + 1}**\n\n" + parrafo * 2)
        h.item("dynamic_tool", toolName="Read", input={"file_path": f"/proyecto/faro/datos/dia-{n}.csv"},
               output="hora,altura\n" + "\n".join(f"{x},{(x * 7 + n) % 30 / 10}" for x in range(24)))
        h.item("command_execution", input=f"cargo test dia_{n}", exitCode=0, titulo="Ran command",
               output="\n".join(f"test dia_{n}::hora_{x} ... ok" for x in range(40)))
        h.item("file_change", fileName=f"/proyecto/faro/src/dia_{n}.rs", operation="edit",
               additions=6, deletions=2, diffStr=DIFF)
        h.dice(f"## Día {n + 1}\n\n" + parrafo * 3 + "\n\n- Pleamar a las 3\n- Bajamar a las 9\n\n"
               + (f"```rust\nfn dia_{n}() -> f32 {{\n    altura({n}.0)\n}}\n```\n" if n % 2 else
                  "| Hora | Altura |\n|--:|--:|\n| 3 | 2,9 |\n| 9 | 0,7 |\n")
               + ("\n" + parrafo * 8 if n % 7 == 0 else ""))
        h.item("todo_list", planId=f"p{n}", steps=[
            {"id": "1", "text": "Leer los datos", "status": "completed"},
            {"id": "2", "text": "Corregir la fase", "status": "completed"}])
        h.item("file_search", pattern=f"dia_{n}", results=[
            {"fileName": f"src/dia_{n}.rs", "line": 4, "preview": f"fn dia_{n}()"}])
        h.dice("Quedó corregido y con pruebas.")
        h.item("checkpoint", 0, checkpointId=f"c{n}", scopeId="s1", files=[
            {"path": f"src/dia_{n}.rs", "kind": "modified", "additions": 6, "deletions": 2}])
    return h.proyeccion("Hilo largo")


if __name__ == "__main__":
    que = sys.argv[1] if len(sys.argv) > 1 else "todos"
    p = todos() if que == "todos" else largo(int(sys.argv[2]) if len(sys.argv) > 2 else 500)
    json.dump(p, sys.stdout, ensure_ascii=False, indent=1 if que == "todos" else None)
    print()
