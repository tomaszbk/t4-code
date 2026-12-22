// Exporta el JSON Schema del subconjunto de T3 que usa T4.
// Corre dentro de una copia de T3 Code con dependencias instaladas (ver README.md).
import * as fs from "node:fs";
import * as path from "node:path";
import { pathToFileURL } from "node:url";

const [t3, out] = process.argv.slice(2);
if (!t3 || !out) throw new Error("uso: export.ts <copia de t3code> <carpeta de salida>");
const contracts = path.join(t3, "packages/contracts");
const load = (p: string) => import(pathToFileURL(path.join(contracts, p)).href);
const Schema = await load("node_modules/effect/dist/Schema.js");
const v2 = await load("src/orchestrationV2.ts");
const { WsRpcGroup } = await load("src/rpc.ts");

export const METHODS = [
  "subscribeServerConfig", "server.probe", "server.getUsageSummary",
  "orchestration.subscribeShell", "orchestration.getThreadFamily", "orchestration.getOlderSettledThreads",
  "orchestration.subscribeThread", "orchestration.getThreadProjection", "orchestration.getTurnItem",
  "orchestration.launchThread", "orchestration.dispatchCommand", "orchestration.searchThreads",
  "orchestration.getTurnDiff", "projects.mutate", "filesystem.browse",
  "attachments.createUploadUrl", "attachments.delete", "assets.createUrl",
  "terminal.open", "terminal.attach", "terminal.write", "terminal.resize", "terminal.close",
  "preview.open", "preview.resize", "preview.adjust", "preview.close", "preview.list",
];
// Estos salen opacos por el RPC (tabla de ids o fila compacta): se exportan por dentro.
const INNER = [
  "OrchestrationV2ShellStreamItemBase", "OrchestrationV2ShellSnapshot", "OrchestrationV2ThreadShell",
  "OrchestrationV2ThreadProjection", "OrchestrationV2TurnItem", "OrchestrationV2DomainEvent",
  "OrchestrationV2ThreadDetailSnapshot", "OrchestrationV2Command",
];
const doc = (schema: unknown) => {
  try { return Schema.toJsonSchemaDocument(Schema.toCodecJson(schema)); }
  catch (e) { return { error: String((e as Error).message).slice(0, 300) }; }
};
const sort = (v: any): any => Array.isArray(v) ? v.map(sort)
  : v && typeof v === "object" ? Object.fromEntries(Object.keys(v).sort().map((k) => [k, sort(v[k])])) : v;
const write = (name: string, value: unknown) => {
  fs.mkdirSync(out, { recursive: true });
  fs.writeFileSync(path.join(out, name), JSON.stringify(sort(value), null, 1) + "\n");
};
const rpc: Record<string, unknown> = {};
for (const m of METHODS) {
  const r = WsRpcGroup.requests.get(m);
  rpc[m] = r ? { payload: doc(r.payloadSchema), success: doc(r.successSchema), error: doc(r.errorSchema) } : { missing: true };
}
write("rpc.json", rpc);
for (const name of INNER) write(`${name}.json`, doc(v2[name]));
const members = (s: any) => s.members.flatMap((m: any) => m.fields.type.literals ?? [m.fields.type.literal]);
write("tags.json", { turnItems: members(v2.OrchestrationV2TurnItem), events: members(v2.OrchestrationV2DomainEvent), rpcTotal: WsRpcGroup.requests.size });
