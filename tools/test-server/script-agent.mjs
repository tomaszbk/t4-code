#!/usr/bin/env node
// Agente ACP que hace lo que dice el prompt, para armar turnos exactos sin modelo ni costo.
// Protocolo y forma de los mensajes: apps/server/scripts/dev-replay-agent.ts de T3 Code (MIT).
//
// El prompt lleva un paso por línea entre `guion` y `fin`. `\n` dentro de un paso es un salto.
//   di TEXTO            texto de una sola vez
//   dicta MS N TEXTO    en trozos de N unidades UTF-16, uno cada MS (puede partir un emoji al medio)
//   piensa TEXTO
//   repite              contesta con lo que recibió, tal cual
//   espera MS
//   comando CMD | SALIDA         comando-falla CMD | SALIDA
//   edita ARCHIVO | ANTES | DESPUÉS     (escribe el archivo de verdad, dentro de la carpeta del hilo)
//   busca PATRÓN | RESULTADO     lee ARCHIVO | TEXTO     web TEXTO | RESULTADO
//   plan paso; paso; paso        plan-hecho paso; paso; paso
//   permiso CMD         pide aprobación
//   pregunta TEXTO | ESQUEMA    pregunta algo; el esquema es un formulario de ACP en JSON
//   mcp HERRAMIENTA JSON    usa una herramienta de T3 (request_secret, delegate_task…)
//   error TEXTO         el turno falla           muere    termina el proceso
import { spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, normalize } from "node:path";
import { createInterface } from "node:readline";

const send = (m) => process.stdout.write(`${JSON.stringify({ jsonrpc: "2.0", ...m })}\n`);
const sessions = new Map();
const waiting = new Map();
let nextId = 1;

const models = {
  currentModelId: "guion",
  availableModels: [
    { modelId: "guion", name: "Guion" },
    { modelId: "guion-2", name: "Guion 2" },
  ],
};

// Una llamada al MCP que T3 le da a cada hilo: es la única forma de abrir una tarjeta de secreto o de
// enlace, o de lanzar un subagente de T3. Llega como un programa que habla por su entrada y salida.
async function useMcp(session, name, args) {
  const server = session.mcp.find((one) => one.command !== undefined);
  if (server === undefined) throw new Error("T3 no dio ningún MCP");
  const env = Object.fromEntries((server.env ?? []).map((one) => [one.name, one.value]));
  const child = spawn(server.command, server.args ?? [], {
    env: { ...process.env, ...env },
    stdio: ["pipe", "pipe", "inherit"],
  });
  const pending = new Map();
  const closed = new Promise((_, reject) => {
    child.on("error", reject);
    child.on("exit", () => reject(new Error("el MCP se cerró")));
  });
  closed.catch(() => {});
  createInterface({ input: child.stdout }).on("line", (line) => {
    const message = JSON.parse(line);
    pending.get(message.id)?.(message);
  });
  const post = (message) => child.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", ...message })}\n`);
  const rpc = async (method, params) => {
    const id = pending.size + 1;
    const answer = new Promise((resolve) => pending.set(id, resolve));
    post({ id, method, params });
    const { result, error } = await Promise.race([answer, closed]);
    if (result === undefined) throw new Error(`MCP: ${JSON.stringify(error).slice(0, 300)}`);
    return result;
  };
  session.cancel = () => ((session.cancelled = true), child.kill());
  try {
    const clientInfo = { name: "t4-guion", version: "1" };
    await rpc("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo });
    post({ method: "notifications/initialized" });
    const result = await rpc("tools/call", { name, arguments: args });
    return (result.content ?? []).map((part) => part.text ?? "").join("\n");
  } finally {
    child.kill();
  }
}

async function play(sessionId, session, prompt) {
  const text = prompt.map((block) => block.text ?? "").join("\n");
  const lines = text.split("\n");
  // T3 pide los títulos con el mensaje citado adentro: se contesta sin correr el guion.
  if (/^Return JSON with keys title/m.test(text)) {
    const content = { type: "text", text: '{"title":"Título del guion","needsRefinement":false}' };
    send({ method: "session/update", params: { sessionId, update: { sessionUpdate: "agent_message_chunk", content } } });
    return "end_turn";
  }
  const from = lines.findIndex((line) => line.trim() === "guion");
  if (from < 0) return "end_turn";
  const until = lines.findIndex((line, i) => i > from && line.trim() === "fin");
  const steps = lines.slice(from + 1, until < 0 ? undefined : until);
  const update = (u) => send({ method: "session/update", params: { sessionId, update: u } });
  const say = (kind, t) => update({ sessionUpdate: kind, content: { type: "text", text: t } });
  const sleep = (ms) =>
    new Promise((resolve) => {
      const timer = setTimeout(resolve, ms);
      session.cancel = () => (clearTimeout(timer), (session.cancelled = true), resolve());
    });
  const tool = async (kind, title, rawInput, content, status = "completed") => {
    const toolCallId = randomUUID();
    update({ sessionUpdate: "tool_call", toolCallId, kind, title, status: "in_progress", rawInput });
    await sleep(60);
    update({ sessionUpdate: "tool_call_update", toolCallId, status, content });
  };
  const output = (t) => [{ type: "content", content: { type: "text", text: t } }];
  session.cancelled = false;
  for (const line of steps) {
    if (session.cancelled) return "cancelled";
    const [, verb, rest = ""] = /^\s*(\S+)\s?(.*)$/s.exec(line) ?? [];
    if (verb === undefined) continue;
    const parts = rest.split(" | ").map((part) => part.replaceAll("\\n", "\n"));
    const [first, second = "", third = ""] = parts;
    const all = rest.replaceAll("\\n", "\n");
    switch (verb) {
      case "di": say("agent_message_chunk", all); break;
      case "repite": say("agent_message_chunk", `\`\`\`\n${text}\n\`\`\``); break;
      case "piensa": say("agent_thought_chunk", all); break;
      case "espera": await sleep(Number(rest)); break;
      case "dicta": {
        const [, ms, size, body] = /^(\d+) (\d+) (.*)$/s.exec(all);
        for (let at = 0; at < body.length && !session.cancelled; at += Number(size)) {
          say("agent_message_chunk", body.slice(at, at + Number(size)));
          await sleep(Number(ms));
        }
        break;
      }
      case "comando": await tool("execute", first, { command: first }, output(second)); break;
      case "comando-falla":
        await tool("execute", first, { command: first }, output(second), "failed");
        break;
      case "busca": await tool("search", `Buscar ${first}`, { pattern: first }, output(second)); break;
      case "lee": await tool("read", `Leer ${first}`, { path: first }, output(second)); break;
      case "web": await tool("fetch", first, { query: first }, output(second)); break;
      case "edita": {
        const relative = normalize(first);
        if (relative.startsWith("..") || relative.startsWith("/")) throw new Error("afuera de la carpeta");
        const path = join(session.cwd, relative);
        mkdirSync(dirname(path), { recursive: true });
        writeFileSync(path, third);
        const diff = { type: "diff", path, oldText: second === "" ? null : second, newText: third };
        await tool("edit", `Editar ${relative}`, { path }, [diff]);
        break;
      }
      case "plan":
      case "plan-hecho":
        update({
          sessionUpdate: "plan",
          entries: rest.split(";").map((content, i) => ({
            content: content.trim(),
            priority: "medium",
            status: verb === "plan-hecho" ? "completed" : i === 0 ? "in_progress" : "pending",
          })),
        });
        break;
      case "permiso": {
        const toolCallId = randomUUID();
        const call = { toolCallId, kind: "execute", title: first, rawInput: { command: first } };
        update({ sessionUpdate: "tool_call", ...call, status: "pending" });
        const id = `p${nextId++}`;
        const answer = new Promise((resolve) => {
          waiting.set(id, resolve);
          session.cancel = () => ((session.cancelled = true), resolve(undefined));
        });
        const option = (optionId, name) => ({ optionId, name, kind: optionId.replace("-", "_") });
        const options = [option("allow-once", "Sí"), option("reject-once", "No")];
        send({ id, method: "session/request_permission", params: { sessionId, toolCall: call, options } });
        const allowed = (await answer)?.outcome?.optionId === "allow-once";
        update({
          sessionUpdate: "tool_call_update",
          toolCallId,
          status: allowed ? "completed" : "failed",
          content: output(allowed ? "hecho" : "rechazado"),
        });
        break;
      }
      case "pregunta": {
        const [, message, schema] = /^(.*?) \| (.*)$/s.exec(rest);
        const id = `p${nextId++}`;
        const answer = new Promise((resolve) => {
          waiting.set(id, resolve);
          session.cancel = () => ((session.cancelled = true), resolve(undefined));
        });
        const requestedSchema = JSON.parse(schema);
        send({ id, method: "elicitation/create", params: { sessionId, mode: "form", message, requestedSchema } });
        say("agent_message_chunk", `respuesta: ${JSON.stringify(await answer)}\n`);
        break;
      }
      case "mcp": {
        const [, name, args] = /^(\S+) (.*)$/s.exec(rest);
        const said = await useMcp(session, name, JSON.parse(args)).catch((error) => {
          if (session.cancelled) return "cancelado";
          throw error;
        });
        say("agent_message_chunk", `${name}: ${said}\n`);
        break;
      }
      case "error": throw new Error(all);
      case "muere": process.exit(1);
    }
  }
  return session.cancelled ? "cancelled" : "end_turn";
}

async function handle({ method, params = {} }) {
  switch (method) {
    case "initialize":
      return {
        protocolVersion: 1,
        agentCapabilities: { loadSession: true, promptCapabilities: { embeddedContext: true } },
        authMethods: [],
        agentInfo: { name: "t4-guion", version: "1" },
      };
    case "session/new":
    case "session/load":
    case "session/resume": {
      const sessionId = method === "session/new" ? randomUUID() : params.sessionId;
      sessions.set(sessionId, { cwd: params.cwd ?? process.cwd(), mcp: params.mcpServers ?? [] });
      return { ...(method === "session/new" ? { sessionId } : {}), models };
    }
    case "session/prompt":
      return { stopReason: await play(params.sessionId, sessions.get(params.sessionId), params.prompt) };
    case "session/set_model":
    case "session/set_mode":
    case "session/set_config_option":
    case "session/close":
    case "authenticate":
      return {};
    default:
      throw Object.assign(new Error(`Method not found: ${method}`), { code: -32601 });
  }
}

createInterface({ input: process.stdin }).on("line", (line) => {
  if (line.trim() === "") return;
  const message = JSON.parse(line);
  if (message.method === undefined) {
    waiting.get(message.id)?.(message.result);
    waiting.delete(message.id);
  } else if (message.id === undefined || message.id === null) {
    if (message.method === "session/cancel") sessions.get(message.params?.sessionId)?.cancel?.();
  } else {
    handle(message).then(
      (result) => send({ id: message.id, result }),
      (error) => send({ id: message.id, error: { code: error.code ?? -32603, message: error.message } }),
    );
  }
});
