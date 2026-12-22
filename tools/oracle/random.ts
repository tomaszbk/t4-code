// Inventa servidores, hilos y lo que les pasa, y lo escribe como lo manda el servidor oficial. Con la
// misma semilla sale siempre lo mismo. Apunta a los bordes: empates, fechas iguales y pausas o esperas
// que vencen justo antes, justo o justo después.
import type { Op, Scenario, Step, T3 } from "./official.ts";

type Json = Record<string, any>;
const MINUTE = 60_000, HOUR = 60 * MINUTE, DAY = 24 * HOUR, PAGE = 25;

/** mulberry32 */
function dice(seed: number) {
  let a = seed >>> 0;
  const next = () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  const int = (to: number) => Math.floor(next() * to);
  return { chance: (p: number) => next() < p, int, pick: <T>(all: readonly T[]): T => all[int(all.length)]! };
}
type Dice = ReturnType<typeof dice>;

const iso = (ms: number) => new Date(ms).toISOString();
const AGO = [0, 0, 1, 500, 1_000, 1_999, 2_000, 2_001, 30_000, 59_999, 60_000, 60_001, 5 * MINUTE, HOUR, DAY, 3 * DAY];
const AHEAD = [-1_000, 0, 1, 500, 1_999, 2_000, 2_001, 5_000, MINUTE, HOUR, DAY];
const STEP = [0, 1, 500, 1_999, 2_000, 2_001, 5_000, 59_999, 60_000, 60_001, 2 * MINUTE, HOUR];
const PROVIDERS = ["claude", "claude-2", "codex", "guion"];
const DRIVERS: Json = { claude: "claudeAgent", "claude-2": "claudeAgent", codex: "codex", guion: "acp" };
const KEYS = ["a0", "a1", "a1V", "a2", "Zz", "0zrkdykurxxn", "0zrkdykurxxz", "0zzzzzzzzzzn"];
const GROUPS = [{ id: "g1", name: "Lanzamiento" }, { id: "g2", name: "Arreglos" }];
const TAGS = ["oculto", "interno", "web"];
const RUNS = ["preparing", "queued", "starting", "running", "waiting", "completed", "interrupted", "failed",
  "cancelled", "rolled_back"];
const ACTIVE = new Set(["preparing", "queued", "starting", "running", "waiting"]);

/** Los que crean los agentes tienen ids largos, con `:` y `%`. */
const name = (n: number, end: string) =>
  n % 3 === 0 ? `thread:delegated-task:command%3Amcp%3A${"0f".repeat(30)}${n}${end}` : `t${n}${end}`;

class Server {
  threads = new Map<string, Json>();
  /** Los que el servidor cuenta y no manda. */
  old: Json[] = [];
  sequence = 1;
  cut: number | null = null;
  runs = 0;
  readonly d: Dice; readonly index: number; readonly ids: string[];
  constructor(d: Dice, index: number, ids: string[]) { this.d = d; this.index = index; this.ids = ids; }
  get projects() { return ["p1", "p2"].map((id) => `${id}-${this.index}`); }
  id = (n: number) => name(n, this.d.chance(0.05) ? "" : `-${this.index}`);

  ago(now: number) { return iso(now - this.d.pick(AGO)); }

  link(now: number, n: number): Json {
    const { d } = this;
    return {
      host: "github.com", owner: "acme", repo: "web", number: n, url: `https://github.com/acme/web/pull/${n}`,
      repository: "acme/web", projectId: d.pick(this.projects), source: d.pick(["manual", "agent", "stack-dismissed"]),
      linkedAt: iso(now), stack: null,
      snapshot: d.chance(0.3) ? null : { state: d.pick(["open", "closed", "merged"]), title: `Cambio ${n}`,
        headBranch: "rama", baseBranch: "main", isDraft: d.chance(0.3), updatedAt: null, syncedAt: iso(now) },
    };
  }

  shell(now: number, id: string): Json {
    const { d } = this;
    const created = now - d.pick(AGO) - d.pick([0, HOUR, 5 * DAY]);
    const provider = d.pick(PROVIDERS);
    const thread: Json = {
      createdBy: d.pick(["user", "user", "user", "agent"]), creationSource: d.pick(["web", "web", "mcp", "provider"]),
      id, projectId: d.pick(this.projects), title: `Hilo ${id}`, providerInstanceId: provider,
      modelSelection: { instanceId: d.chance(0.8) ? provider : d.pick(PROVIDERS), model: "modelo" },
      runtimeMode: "full-access", interactionMode: d.chance(0.15) ? "plan" : "default", branch: null,
      worktreePath: null, activeProviderThreadId: null,
      lineage: { rootThreadId: id, parentThreadId: null, relationshipToParent: null }, forkedFrom: null,
      latestRunId: null, latestRunRequestedAt: null, latestRunStartedAt: null, latestRunCompletedAt: null,
      latestRunStopRequested: false, latestRunBackgroundWake: false, latestRunQuiet: false, activeRunId: null,
      activityRunStartedAt: null, activityRunStatus: null, blockedOnThreadWait: false, status: "idle",
      lastError: null, lastErrorClass: null, lastErrorCode: null, usageLimitResetAt: null,
      pendingRuntimeRequest: null, pendingGuestMessageCount: 0, latestVisibleMessage: null,
      latestUserMessageAt: null, latestUserAuthoredMessageAt: null, hasActionableProposedPlan: false,
      pendingBackgroundTasks: [], providerInstanceHistory: [], goal: null, itemCount: 0, visibleItemCount: 0,
      createdAt: iso(created), updatedAt: iso(created), archivedAt: null, settledOverride: null, settledAt: null,
      unsettledAt: null, snoozedUntil: null, snoozedAt: null, pinnedAt: null, autoSettleDisabledAt: null,
      pinOrderKey: null, lastVisitedAt: null, deletedAt: null,
    };
    const others = [...this.threads.keys()];
    if (others.length > 0 && d.chance(0.2)) {
      const parent = d.pick(others);
      const kind = d.pick(["fork", "subagent", "subagent", "side"]);
      thread.lineage = { rootThreadId: parent, parentThreadId: parent,
        relationshipToParent: kind === "side" ? "fork" : kind, ...(kind === "side" ? { sideChat: true } : {}) };
      if (kind === "subagent" && d.chance(0.3)) thread.title = "Agent: mira esto";
    } else if (d.chance(0.12)) {
      thread.delegatedFrom = { environmentId: d.pick(this.ids), title: "Padre", threadId: this.any() };
    }
    if (d.chance(0.03)) thread.lineage.workflowStep = true;
    // Un servidor más viejo no manda estos.
    if (d.chance(0.1)) for (const key of ["latestRunCompletedAt", "latestUserAuthoredMessageAt",
      "activityRunStartedAt", "activityRunStatus", "lastVisitedAt", "pinOrderKey"]) delete thread[key];
    for (let n = d.int(7); n > 0; n -= 1) this.change(thread, now);
    return thread;
  }

  any() { return name(this.d.int(8), `-${this.d.int(this.ids.length)}`); }

  private run(thread: Json, now: number, status: string) {
    const { d } = this;
    const requested = now - d.pick(AGO);
    this.runs += 1;
    // Un turno en curso siempre tiene la fecha del pedido.
    const id = `r${this.runs}`;
    const active = ACTIVE.has(status);
    Object.assign(thread, {
      latestRunId: id, status, latestRunRequestedAt: active || d.chance(0.9) ? iso(requested) : null,
      latestRunStartedAt: d.chance(0.85) ? iso(requested + d.pick([0, 1, 500])) : null,
      latestRunCompletedAt: active ? null : d.chance(0.95) ? this.ago(now) : null,
      activeRunId: active ? id : d.chance(0.1) ? id : null, latestRunQuiet: d.chance(0.08),
      activityRunStatus: active && d.chance(0.7) ? d.pick(["preparing", "starting", "running", "waiting"]) : null,
      activityRunStartedAt: active && d.chance(0.7) ? iso(requested) : null,
      lastError: status === "failed" || d.chance(0.05) ? "falló" : null, updatedAt: iso(now),
      lastErrorClass: status === "failed" && d.chance(0.4) ? "usage_limit" : null, itemCount: 3, visibleItemCount: 3,
    });
    if (d.chance(0.6)) thread.latestUserMessageAt = iso(requested);
    if (d.chance(0.6)) thread.latestUserAuthoredMessageAt = thread.latestUserMessageAt;
  }

  /** Un subagente pregunta y su padre está parado, cortado o por despertar: acá importan los empates. */
  question(child: Json, now: number) {
    const { d } = this;
    const parent = this.threads.get(child.lineage.parentThreadId ?? "");
    const asked = now - d.pick(AGO);
    Object.assign(child, { pendingRuntimeRequest: { id: "q2", kind: "user_input", createdAt: iso(asked) },
      status: "running", activityRunStatus: "running" });
    if (parent === undefined) return null;
    const after = structuredClone(parent);
    Object.assign(after, { status: d.pick(["interrupted", "cancelled", "completed", "queued"]), latestRunId: "r0",
      activeRunId: null, activityRunStatus: null, pendingRuntimeRequest: null, activityRunStartedAt: null,
      latestRunRequestedAt: iso(asked + d.pick([-1_000, -1, 0, 1])),
      latestRunCompletedAt: iso(asked + d.pick([-1, 0, 1])) });
    return after;
  }

  /** Le pasa una cosa a un hilo. */
  change(thread: Json, now: number) {
    const { d } = this;
    const flip = (key: string, value: () => unknown) => { thread[key] = thread[key] == null ? value() : null; };
    switch (d.int(22)) {
      case 0: case 1: this.run(thread, now, d.pick(["running", "running", "preparing", "queued", "waiting"])); break;
      case 2: case 3: // Termina el que estaba.
        if (thread.latestRunId !== null) Object.assign(thread, { status: d.pick(["completed", "completed", "failed",
          "interrupted"]), latestRunCompletedAt: this.ago(now), activeRunId: null, activityRunStatus: null,
          activityRunStartedAt: null, updatedAt: iso(now) });
        break;
      case 4: this.run(thread, now, d.pick(RUNS)); break;
      case 5: flip("pendingRuntimeRequest", () => ({ id: "q1", createdAt: this.ago(now),
        kind: d.pick(["user_input", "command", "file-change", "permission", "auth_refresh"]),
        ...(d.chance(0.3) ? { userOnly: true } : {}) })); break;
      case 6: flip("pinnedAt", () => this.ago(now));
        if (d.chance(0.7)) thread.pinOrderKey = d.pick([...KEYS, null]); break;
      case 7: case 8: flip("snoozedUntil", () => iso(now + d.pick(AHEAD)));
        thread.snoozedAt = thread.snoozedUntil === null && d.chance(0.8) ? null : this.ago(now); break;
      case 9: case 10: flip("settledOverride", () => d.pick(["settled", "settled", "settled", "active"]));
        thread.settledAt = thread.settledOverride === "settled" && d.chance(0.95) ? this.ago(now) : null;
        thread.unsettledAt = thread.settledOverride === null ? this.ago(now) : null; break;
      case 11: case 12: thread.lastVisitedAt = this.ago(now); break;
      case 13: Object.assign(thread, { updatedAt: iso(now), itemCount: thread.itemCount + 1 }); break;
      case 14: thread.group = thread.group ? null : d.pick(GROUPS); break;
      case 15: thread.activeOrderKey = d.pick([...KEYS, null]);
        thread.activeOrderAt = thread.activeOrderKey === null ? null : this.ago(now); break;
      case 16: thread.pendingBackgroundTasks = Array.from({ length: d.int(3) }, (_, n) => ({ taskId: `b${n}`,
        kind: d.pick(["subagent", "command", "monitor", "background_task"]), ...(d.chance(0.3) ? { awaited: true } : {}),
        ...(d.chance(0.3) ? { needsUserAction: true, needsUserActionAt: this.ago(now) } : {}) })); break;
      case 17: thread.pendingGuestMessageCount = d.int(3); break;
      case 18: thread.tags = d.chance(0.5) ? [d.pick(TAGS)] : []; break;
      case 19: Object.assign(thread, { hasActionableProposedPlan: d.chance(0.6), interactionMode: "plan" }); break;
      case 20: { const n = 1 + d.int(9);
        if (d.chance(0.6)) thread.pullRequests = Array.from({ length: d.int(3) }, (_, i) => this.link(now, n + i));
        else thread.branchPullRequest = d.chance(0.2) ? null
          : { projectId: this.projects[0], repository: "acme/web", number: n, url: `https://github.com/acme/web/pull/${n}` };
        if (d.chance(0.4)) thread.issues = [{ tracker: "github", host: "github.com", scope: "acme/web", key: `${n}`,
          projectId: this.projects[0], url: `https://github.com/acme/web/issues/${n}`, source: "manual",
          linkedAt: iso(now), displayKey: d.pick([`#${n}`, `ENG-${n}`]), title: "Problema" }]; break; }
      default:
        if (d.chance(0.3)) thread.handoff = { state: "departed", handoffId: "h", label: "Allá",
          environmentId: d.pick(this.ids), threadId: this.any() };
        else if (d.chance(0.4)) thread.blockedOnThreadWait = !thread.blockedOnThreadWait;
        else if (d.chance(0.4)) thread.providerInstanceHistory = Array.from({ length: d.int(5) }, () => d.pick(PROVIDERS));
        else if (thread.delegatedFrom === undefined && d.chance(0.3)) thread.lineage = { ...thread.lineage,
          relationshipToParent: null, parentThreadId: null };
    }
  }
}

export function generator(t3: T3) {
  const { contracts, Schema } = t3;
  const [readShell, wireSnapshot, wireItem, wirePage] = [
    Schema.decodeUnknownSync(Schema.toCodecJson(contracts.OrchestrationV2ThreadShell)),
    Schema.encodeSync(contracts.OrchestrationV2ShellHttpSnapshot),
    Schema.encodeSync(contracts.OrchestrationV2ShellStreamItem),
    Schema.encodeSync(contracts.OrchestrationV2OlderSettledThreadsPage),
  ];
  const plain = (value: unknown) => JSON.parse(JSON.stringify(value));
  const typed = (thread: Json) => readShell(structuredClone(thread));

  /** COPIA de `diffThreadShell`, apps/server/src/orchestration-v2/ShellStream.ts. */
  const patch = (before: Json, after: Json) => {
    if (Object.keys(before).some((key) => after[key] === undefined)) return null;
    const keys = Object.keys(after).filter((k) => JSON.stringify(before[k]) !== JSON.stringify(after[k]));
    return keys.length > 12 ? null : keys;
  };

  return (seed: number): Scenario => {
    const d = dice(seed);
    const ids = ["casa", "vps", "mini"].slice(0, 1 + d.int(3));
    let now = Date.parse("2026-06-20T12:00:00.000Z") + d.int(HOUR);
    const servers = ids.map((_, i) => new Server(d, i, ids));
    const compact = d.chance(0.9) ? { compactShell: true, idTable: true } : {};
    const compactRow = "compactShell" in compact ? { compactShell: true } : {};

    const counts = (server: Server, before: number, after?: string) => server.projects.map((projectId) => ({
      projectId, count: server.old.filter((t) => t.projectId === projectId &&
        (Date.parse(t.settledAt) < before || (Date.parse(t.settledAt) === before && after !== undefined && t.id > after)))
        .length + [...server.threads.values()].filter((t) => t.projectId === projectId && server.cut !== null &&
          contracts.isOlderSettledThreadShell(typed(t), server.cut)).length,
    })).filter((c) => c.count > 0);
    const snapshot = (server: Server) => plain(wireSnapshot({
      schemaVersion: 1, snapshotSequence: server.sequence, threads: [...server.threads.values()].map(typed),
      archivedThreads: [], ...compact,
      projects: server.projects.map((id) => ({ id, title: `Proyecto ${id}`, workspaceRoot: `/w/${id}`,
        repositoryIdentity: null, defaultModelSelection: null, scripts: [], createdAt: iso(0), updatedAt: iso(0) })),
      ...(server.cut === null ? {} : { olderSettled: { before: iso(server.cut), asOfSequence: server.sequence,
        counts: counts(server, server.cut) } }),
    }));
    const page = (server: Server, limit: number, from: { at: number; id?: string }) => {
      const below = server.old.filter((t) => Date.parse(t.settledAt) < from.at ||
        (Date.parse(t.settledAt) === from.at && from.id !== undefined && t.id > from.id));
      below.sort((a, b) => Date.parse(b.settledAt) - Date.parse(a.settledAt) || (a.id < b.id ? -1 : 1));
      const threads = below.slice(0, limit);
      return { last: threads.at(-1), body: plain(wirePage({ snapshotSequence: server.sequence,
        threads: threads.map(typed), counts: limit === 0 ? counts(server, from.at) : [], ...compact })) };
    };
    const synchronized = (server: Server) =>
      plain(wireItem({ kind: "synchronized", throughSequence: server.sequence }));
    const config = (): Json => ({ type: "snapshot", config: {
      settings: { threadGroupsEnabled: d.chance(0.7), hideTaggedThreads: d.chance(0.3),
        hiddenThreadTags: d.pick([[], ["oculto"], [" oculto ", "", "interno"]]) },
      providers: PROVIDERS.slice(0, d.pick([4, 4, 4, 2])).map((id) => ({ instanceId: id, driver: DRIVERS[id] })) } });

    // En algunos casos lo que importa son las páginas de Settled, con fechas repetidas entre servidores.
    const paged = d.chance(0.08);
    const sent = servers.map(() => [] as unknown[]);
    const start: Op[] = [];
    const frontier: Array<{ at: number; id?: string } | null> = [];
    const live = servers.map(() => true);
    servers.forEach((server, i) => {
      for (let n = d.pick([0, 2, 5, 8, 12]); n > 0; n -= 1) {
        const id = server.id(n);
        server.threads.set(id, server.shell(now, id));
      }
      if (paged || d.chance(0.5)) {
        server.cut = paged ? now - HOUR : now - d.pick([MINUTE, HOUR, DAY]);
        for (let n = d.pick(paged ? [26, 60] : [0, 3, 24, 25, 26, 60]); n > 0; n -= 1) {
          const thread = server.shell(now, `v${n}-${i}`);
          const before = paged ? d.int(2) : d.int(30) * d.pick([0, 1000]);
          Object.assign(thread, { settledOverride: "settled", settledAt: iso(server.cut - 1 - before),
            lineage: { rootThreadId: thread.id, parentThreadId: null, relationshipToParent: null } });
          delete thread.delegatedFrom;
          server.old.push(thread);
        }
      }
      server.sequence = 10;
      frontier[i] = server.cut === null ? null : { at: server.cut };
      if (d.chance(0.85)) start.push({ do: "config", server: i, event: config() });
      const connected: Op = { do: "phase", server: i, phase: "connected" };
      if (d.chance(0.2)) {
        // Arranca de la copia guardada y recién después se conecta.
        start.push({ do: "phase", server: i, phase: d.pick(["connecting", "reconnecting", "offline"]) },
          { do: "cache", server: i, body: snapshot(server) });
        live[i] = false;
      } else {
        start.push(connected, { do: "snapshot", server: i, body: snapshot(server) });
        if (d.chance(0.9)) start.push({ do: "items", server: i, items: [synchronized(server)] });
        else live[i] = false;
      }
    });

    const steps: Step[] = [{ at: now, ops: start }];
    const known = servers.map(() => new Set<string>());
    for (let n = 2 + d.int(6); n > 0; n -= 1) {
      now += d.pick(STEP);
      const ops: Op[] = [];
      const i = d.int(servers.length);
      const server = servers[i]!;
      const what = paged ? 2 + d.int(6) : d.int(20);
      if (!live[i]) {
        ops.push({ do: "phase", server: i, phase: "connected" });
        if (d.chance(0.4)) {
          ops.push({ do: "snapshot", server: i, body: snapshot(server) });
          frontier[i] = server.cut === null ? null : { at: server.cut };
        }
        ops.push({ do: "items", server: i, items: [synchronized(server)] });
        live[i] = true;
      } else if (what === 0) {
        ops.push({ do: "lost", server: i }, { do: "phase", server: i, phase: d.pick(["reconnecting", "offline"]) });
        live[i] = false;
      } else if (what === 1) {
        ops.push({ do: "config", server: i, event: config() });
      } else if (what <= 3) {
        ops.push({ do: "more" });
      } else if (what <= 7 && frontier[i] != null) {
        if (d.chance(0.1)) { ops.push({ do: "page-failed", server: i }); frontier[i] = null; }
        else {
          const read = page(server, PAGE, frontier[i]!);
          ops.push({ do: "page", server: i, body: read.body });
          frontier[i] = read.body.threads?.length >= PAGE && read.last
            ? { at: Date.parse(read.last.settledAt), id: read.last.id } : null;
        }
      } else if (what === 8 && server.cut !== null) {
        ops.push({ do: "counts", server: i, body: page(server, 0, { at: server.cut }).body });
      } else if (what === 9) {
        const thread = server.any();
        if (!server.threads.has(thread)) ops.push({ do: "gone", server: i, thread });
        known[i]!.add(thread);
      } else {
        const items: unknown[] = [];
        // Al retomar, el servidor puede repetir algo que ya había mandado.
        if (sent[i]!.length > 0 && d.chance(0.1)) items.push(d.pick(sent[i]!));
        for (let m = 1 + d.int(3); m > 0; m -= 1) {
          server.sequence += 1 + d.int(2);
          const sequence = server.sequence;
          const held = [...server.threads.values()];
          const dead = held.length > 0 && d.chance(0.08) ? d.pick(held) : null;
          if (dead !== null) {
            server.threads.delete(dead.id);
            items.push({ kind: "thread.removed", sequence, location: "active", threadId: dead.id });
            continue;
          }
          if (held.length === 0 || d.chance(0.12)) {
            // A veces vuelve uno viejo que no se había mandado, o reaparece uno borrado.
            const id = server.id(d.int(14));
            const old = d.chance(0.3) ? server.old.pop() : undefined;
            const fresh = old ?? server.threads.get(id) ?? server.shell(now, id);
            if (old !== undefined) server.change(fresh, now);
            server.threads.set(fresh.id, fresh);
            items.push({ kind: "thread.updated", sequence, location: "active", thread: typed(fresh), ...compactRow });
            continue;
          }
          const before = d.pick(held);
          const after = structuredClone(before);
          for (let k = 1 + d.int(2); k > 0; k -= 1) server.change(after, now);
          if (after.lineage.relationshipToParent === "subagent" && d.chance(0.5)) {
            const parent = server.question(after, now);
            if (parent !== null) {
              server.threads.set(parent.id, parent);
              items.push({ kind: "thread.updated", sequence, location: "active", thread: typed(parent), ...compactRow });
              server.sequence += 1;
            }
          }
          server.threads.set(after.id, after);
          const keys = patch(before, after);
          const thread = typed(after);
          if (keys === null || d.chance(0.15)) {
            items.push({ kind: "thread.updated", sequence: server.sequence, location: "active", thread, ...compactRow });
          } else if (keys.length === 0) {
            items.push({ kind: "cursor", sequence: server.sequence });
          } else {
            items.push({ kind: "thread.patched", sequence: server.sequence, location: "active", threadId: after.id,
              patch: Object.fromEntries(keys.map((key) => [key, thread[key]])) });
          }
        }
        sent[i]!.push(...items);
        ops.push({ do: "items", server: i, items: items.map((item) => plain(wireItem(item))) });
      }
      if (ops.length > 0) steps.push({ at: now, ops });
    }
    return { name: `semilla ${seed}`, servers: ids, working: d.chance(0.9), steps };
  };
}
