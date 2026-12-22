// El cliente oficial, sin red ni pantalla: las funciones de T3 Code que arman la barra lateral, con un
// reloj que se mueve a mano.
//
// Todo sale de la copia de T3 Code que se le pasa. Lo único vuelto a escribir está marcado con COPIA:
// son partes que en T3 viven adentro de un componente de React o de un servicio con red.
import * as path from "node:path";
import { pathToFileURL } from "node:url";

export async function load(t3: string) {
  const runtime = path.join(t3, "packages/client-runtime");
  const at = (file: string) => import(pathToFileURL(path.join(runtime, file)).href);
  const state = (name: string) => at(`src/state/${name}.ts`);
  const [contracts, Schema, Option, reactivity, connection] = await Promise.all([
    import(pathToFileURL(path.join(t3, "packages/contracts/src/index.ts")).href),
    at("node_modules/effect/dist/Schema.js"),
    at("node_modules/effect/dist/Option.js"),
    at("node_modules/effect/dist/reactivity/index.js"),
    at("src/connection/model.ts"),
  ]);
  const [shell, list, inbox, status, settled, sort, older, models, reducer] = await Promise.all(
    ["threadShell", "threadList", "threadInbox", "threadStatus", "threadSettled", "threadSort",
      "olderSettledThreads", "models", "shellReducer"].map(state),
  );
  return { contracts, Schema, Option, ...reactivity, connection, shell, list, inbox, status, settled,
    sort, older, models, reducer };
}
export type T3 = Awaited<ReturnType<typeof load>>;

/** `setTimeout` y `Date.now` a mano, solo para el seguimiento de la sección Working. */
class Clock {
  now = 0;
  private timer: { at: number; run: () => void } | null = null;
  with<T>(run: () => T): T {
    const real = { now: Date.now, set: globalThis.setTimeout, clear: globalThis.clearTimeout };
    Date.now = () => this.now;
    globalThis.setTimeout = ((run: () => void, ms: number) => {
      this.timer = { at: this.now + ms, run };
      return this.timer;
    }) as never;
    globalThis.clearTimeout = ((timer: unknown) => {
      if (timer === this.timer) this.timer = null;
    }) as never;
    try { return run(); } finally {
      Date.now = real.now;
      globalThis.setTimeout = real.set;
      globalThis.clearTimeout = real.clear;
    }
  }
  get due() { return this.timer?.at ?? null; }
  fire() {
    const timer = this.timer;
    if (timer === null || timer.at > this.now) return;
    this.timer = null;
    this.with(timer.run);
  }
}

export type Op =
  | { do: "phase"; server: number; phase: string }
  | { do: "config"; server: number; event: any }
  | { do: "cache" | "snapshot" | "page" | "counts"; server: number; body: any }
  | { do: "items"; server: number; items: any[] }
  | { do: "lost" | "page-failed"; server: number }
  | { do: "gone"; server: number; thread: string }
  | { do: "more" };
export interface Step { at: number; ops: Op[]; expect?: any[]; name?: string; live?: any }
export interface Scenario { name: string; servers: string[]; working: boolean; steps: Step[] }

const PAGE = 25; // OLDER_SETTLED_PAGE_SIZE, sin exportar.
const FIRST = 10;

export class Client {
  readonly clock = new Clock();
  private readonly registry: any;
  private readonly atoms: Record<string, (id: string) => any>;
  private readonly threads: any;
  private readonly tracker: any;
  private readonly codec: Record<string, (raw: unknown) => any>;
  private limit = FIRST;
  private wakes: number | null = null;
  readonly servers: Array<{
    id: string; snapshot: any; removedAt: Map<string, number>; live: boolean; generation: number;
    older: any; pages: { reads: any[]; frontier: any; status: string }; drivers: Map<string, string>;
  }>;

  private readonly t3: T3;
  private readonly working: boolean;

  constructor(t3: T3, ids: string[], working: boolean) {
    this.t3 = t3;
    this.working = working;
    const { Atom, AtomRegistry, AsyncResult, Option, contracts, Schema } = t3;
    const family = (value: unknown) => Atom.family((_: string) => Atom.make(value).pipe(Atom.keepAlive));
    this.atoms = {
      snapshot: family(null), phase: family("connecting"), family: family(AsyncResult.initial()),
      shell: family({ status: "synchronizing", removedAt: new Map() }), tags: family(null),
      groups: family(false),
    };
    const target = (id: string) => new t3.connection.PrimaryConnectionTarget({
      environmentId: id, label: id, httpBaseUrl: "https://example.test", wsBaseUrl: "wss://example.test",
    });
    const catalog = Atom.make({
      isReady: true,
      entries: new Map(ids.map((id) => [id, { target: target(id), profile: Option.none(), enabled: true }])),
    });
    this.registry = AtomRegistry.make();
    const a = this.atoms;
    this.threads = t3.shell.createEnvironmentThreadShellAtoms({
      catalogValueAtom: catalog, snapshotAtom: a.snapshot, connectionPhaseAtom: a.phase,
      shellStateAtom: a.shell, hiddenThreadTagsAtom: a.tags, threadGroupsEnabledAtom: a.groups,
      threadFamilyAtom: (id: string, thread: string) => a.family(JSON.stringify([id, thread])),
    });
    this.registry.mount(this.threads.navigationThreadShellsAtom);
    this.registry.mount(this.threads.delegatedUnderParentAtom);
    this.tracker = t3.inbox.createInboxReturnTracker();
    const decode = (schema: unknown) => {
      const read = Schema.decodeUnknownSync(schema);
      return (raw: unknown) => read(structuredClone(raw));
    };
    this.codec = {
      snapshot: decode(contracts.OrchestrationV2ShellHttpSnapshot),
      item: decode(contracts.OrchestrationV2ShellStreamItem),
      page: decode(contracts.OrchestrationV2OlderSettledThreadsPage),
    };
    this.servers = ids.map((id) => ({
      id, snapshot: null, removedAt: new Map(), live: false, generation: 0, older: null,
      pages: { reads: [], frontier: null, status: "ready" }, drivers: new Map(),
    }));
  }

  private install(server: Client["servers"][number], snapshot: any, cached: boolean) {
    server.snapshot = snapshot;
    server.removedAt = new Map();
    if (!cached) server.generation += 1;
    const cut = snapshot.olderSettled;
    server.older = cut === undefined ? null : {
      before: cut.before, beforeMs: Date.parse(cut.before),
      counts: new Map(cut.counts.map((c: any) => [c.projectId, c.count])),
    };
    this.resetPages(server);
  }

  private resetPages(server: Client["servers"][number]) {
    const below = server.generation > 0 && server.older !== null;
    server.pages = { reads: [], status: "ready", frontier: below ? { settledAt: server.older.before } : null };
  }

  apply(op: Op) {
    const { reducer, AsyncResult } = this.t3;
    if (op.do === "more") { this.limit += PAGE; return; }
    const server = this.servers[op.server]!;
    switch (op.do) {
      case "phase": this.registry.set(this.atoms.phase!(server.id), op.phase); return;
      case "config": {
        const settings = op.event.config.settings;
        const tags = (settings.hiddenThreadTags ?? []).map((t: string) => t.trim()).filter(Boolean);
        const hide = settings.hideTaggedThreads === true && tags.length > 0;
        this.registry.set(this.atoms.tags!(server.id), hide ? tags : null);
        this.registry.set(this.atoms.groups!(server.id), settings.threadGroupsEnabled === true);
        server.drivers = new Map(op.event.config.providers.map((p: any) => [p.instanceId, p.driver]));
        return;
      }
      case "cache": this.install(server, this.codec.snapshot!(op.body), true); break;
      case "snapshot": this.install(server, this.codec.snapshot!(op.body), false); server.live = false; break;
      case "lost": server.live = false; break;
      case "gone":
        this.registry.set(this.atoms.family!(JSON.stringify([server.id, op.thread])),
          AsyncResult.success({ snapshotSequence: 0, threads: [] }));
        return;
      case "items":
        for (const raw of op.items) {
          const item = this.codec.item!(raw);
          if (item.kind === "synchronized") {
            server.live = true;
            if (server.generation === 0) { server.generation = 1; this.resetPages(server); }
          } else if (item.sequence > server.snapshot.snapshotSequence) {
            if (item.kind === "thread.removed") {
              server.removedAt = new Map(server.removedAt).set(item.threadId, item.sequence);
            }
            const applied = reducer.applyShellStreamEventsWithStatus(server.snapshot, [item]);
            if (applied.missingPatchTarget) throw new Error("cambio para un hilo que no está");
            server.snapshot = applied.snapshot;
          }
        }
        break;
      case "page": {
        // COPIA de `pagesAtom`, olderSettledThreads.ts.
        const page = this.codec.page!(op.body);
        const last = page.threads.at(-1);
        const more = page.threads.length >= PAGE && last?.settledAt != null;
        server.pages = {
          reads: [...server.pages.reads, page], status: "ready",
          frontier: more ? { settledAt: iso(last.settledAt), threadId: last.id } : null,
        };
        break;
      }
      case "page-failed": server.pages = { ...server.pages, status: "failed" }; break;
      case "counts":
        server.older = { ...server.older,
          counts: new Map(this.codec.page!(op.body).counts.map((c: any) => [c.projectId, c.count])) };
        break;
    }
    // COPIA de `threadFamilyRowsMissingFromShell`, threadFamilies.ts.
    const present = new Set(server.snapshot.threads.map((t: any) => t.id));
    const extras: any[] = [];
    for (const page of server.pages.reads) for (const thread of page.threads) {
      if (present.has(thread.id)) continue;
      if ((server.removedAt.get(thread.id) ?? -1) > page.snapshotSequence) continue;
      present.add(thread.id);
      extras.push(thread);
    }
    const merged = extras.length === 0 ? server.snapshot
      : { ...server.snapshot, threads: [...server.snapshot.threads, ...extras] };
    this.registry.set(this.atoms.snapshot!(server.id), merged);
    this.registry.set(this.atoms.shell!(server.id),
      { status: server.live ? "live" : "synchronizing", removedAt: server.removedAt });
  }

  /** El próximo momento en que la web vuelve a dibujar sola. */
  get due(): number | null {
    const all = [this.clock.due, this.wakes].filter((at) => at !== null);
    return all.length === 0 ? null : Math.min(...all);
  }

  /** Lo que muestra la barra lateral en este momento, como `useSidebarThreads` de la web. */
  render(at: number) {
    const { list, older, status, settled, sort, models } = this.t3;
    this.clock.now = at;
    this.clock.fire();
    const now = new Date(at).toISOString();
    const threads = this.registry.get(this.threads.navigationThreadShellsAtom);
    const seen = this.clock.with(() => this.tracker.observe(this.working ? threads : null));
    const partition = list.partitionThreadList({
      threads, now, scopedProjectKeys: null, workingShelfEnabled: this.working,
      delegatedUnderParent: this.registry.get(this.threads.delegatedUnderParentAtom),
      isWorking: seen.isWorking, inboxReturnAt: seen.returnedAt,
    });
    this.wakes = partition.nextSnoozeWakeAt === null ? null : Date.parse(partition.nextSnoozeWakeAt);
    const shelf = new Map(this.servers.map((s) => [s.id, { older: s.older, pages: s.pages }]));
    const frontier = older.settledShelfFrontier([...shelf.values()]);
    const shelves = list.deriveThreadListShelves({
      ...partition, workingShelfExpanded: true, snoozedShelfExpanded: true, settledShelfExpanded: true,
      workingRouteThreadKey: null, parkedRouteThreadKey: null, settledLimit: this.limit,
      isListedSettled: (thread: any) => older.isListedSettledThread(thread.source, frontier),
      unloadedSettledCount: older.unloadedOlderSettledCount({
        olderSettled: (id: string) => shelf.get(id)?.older ?? null,
        scopes: this.servers.map((s) => ({ environmentId: s.id, projectIds: null })),
        threads: partition.visibleThreads,
      }),
    });
    const wanted = older.wantedOlderSettledPages({
      requested: new Map(), environments: shelf, visibleCount: this.limit,
      listedCount: shelves.listedSettledThreads.length,
    });
    const at_ = (value: string | null | undefined) => (value == null ? null : Date.parse(value));
    const row = (section: string) => (thread: any) => {
      const server = this.servers.findIndex((s) => s.id === thread.environmentId);
      const state = status.resolveThreadListRowStatus(thread);
      const unread = status.hasUnseenCompletion(thread);
      // COPIA de `resolveSidebarThreadStatus`, SidebarThreadRow.tsx.
      const wokeAt = at_(settled.threadWokeAt(thread, { now }));
      const visited = at_(thread.lastVisitedAt);
      const woke = wokeAt !== null && (visited === null || visited < wokeAt) &&
        thread.settledOverride !== "settled";
      const recede = status.shouldRecedeThreadListRow({ status: state, isUnread: unread, isWoke: woke,
        isActive: false, isSelected: false });
      // COPIA del reloj de la fila, ThreadTopStatusLabel.
      const since = state === "waiting" ? thread.latestRun?.completedAt
        : state === "working" || state === "preparing" ? models.resolveThreadWorkingStartedAt(thread) : null;
      const drivers = this.servers[server]!.drivers;
      const stack = models.resolveThreadProviderStack(thread).map((id: string) => drivers.get(id));
      const pulls = thread.pullRequests.filter((pull: any) => pull.source !== "stack-dismissed");
      if (pulls.length === 0 && thread.branchPullRequest !== null) pulls.push(thread.branchPullRequest);
      return [server, thread.id, state, (unread ? 1 : 0) + (woke ? 2 : 0) + (recede ? 4 : 0),
        at_(section === "settled" ? sort.resolveSettledThreadTimestamp(thread)
          : sort.resolveThreadActivityTimestamp(thread)),
        at_(since), thread.group?.id ?? null,
        stack.at(-1) === undefined ? "" : stack.filter(Boolean).join(),
        pulls.map((pull: any) => pull.url).join(" "),
        thread.issues.map((issue: any) => issue.displayKey).join(" "), at_(thread.snoozedUntil),
        thread.title];
    };
    return {
      at,
      shelves: [
        partition.pinnedThreads.map(row("pinned")), partition.activeThreads.map(row("active")),
        shelves.visibleWorkingThreads.map(row("working")), shelves.visibleSnoozedThreads.map(row("snoozed")),
        shelves.renderedSettledThreads.map(row("settled")),
      ],
      more: shelves.hiddenSettledCount,
      pages: this.servers.flatMap((s, i) => (wanted.has(s.id) ? [i] : [])),
    };
  }
}

export const iso = (date: any): string => new Date(date.epochMilliseconds ?? date.epochMillis).toISOString();

/** Corre un caso y anota qué muestra el cliente oficial en cada momento. */
export function annotate(t3: T3, scenario: Scenario): Scenario {
  const client = new Client(t3, scenario.servers, scenario.working);
  scenario.steps.forEach((step, index) => {
    client.clock.now = step.at;
    for (const op of step.ops) client.apply(op);
    step.expect = [client.render(step.at)];
    // Lo que cambia solo por el paso del tiempo, hasta el paso que sigue.
    const until = scenario.steps[index + 1]?.at ?? step.at + 10 * 60_000;
    for (let due = client.due; due !== null && due < until; due = client.due) {
      step.expect.push(client.render(due));
    }
  });
  return scenario;
}
