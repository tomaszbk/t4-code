// Corre el cliente oficial sobre casos inventados o grabados y guarda lo que muestra. Ver README.md.
import * as fs from "node:fs";
import * as zlib from "node:zlib";
import { annotate, load, type Scenario } from "./official.ts";
import { generator } from "./random.ts";

const [t3Path, mode, ...args] = process.argv.slice(2);
if (!t3Path || !["random", "recorded"].includes(mode ?? "")) {
  throw new Error("uso: main.ts <copia de t3code> random <salida.gz> <primera semilla> <cantidad> | recorded <cinta.json> <salida.gz>");
}
const t3 = await load(t3Path);
const save = (file: string, scenarios: Scenario[]) =>
  fs.writeFileSync(file, zlib.gzipSync(scenarios.map((s) => JSON.stringify(s) + "\n").join(""), { level: 9 }));
if (mode === "random") {
  const [out, from, count] = [args[0]!, Number(args[1]), Number(args[2])];
  const make = generator(t3);
  const all: Scenario[] = [];
  for (let seed = from; seed < from + count; seed += 1) {
    try { all.push(annotate(t3, make(seed))); } catch (error) { throw new Error(`semilla ${seed}`, { cause: error }); }
  }
  save(out, all);
  const seen = all.flatMap((s) => s.steps.flatMap((step) => step.expect!));
  const rows = seen.map((e) => e.shelves.map((s: unknown[]) => s.length));
  console.log(`${all.length} casos, ${seen.length} comparaciones, filas por sección`,
    [0, 1, 2, 3, 4].map((i) => rows.reduce((sum, r) => sum + r[i], 0)));
} else {
  const scenario = annotate(t3, JSON.parse(fs.readFileSync(args[0]!, "utf8")));
  // Lo que mostró T4 en vivo, por su propia conexión, contra lo que muestra el oficial con la cinta.
  let wrong = 0;
  for (const step of scenario.steps.filter((step) => step.live !== undefined)) {
    const { shelves, more } = step.expect![0];
    const same = JSON.stringify([shelves, more]) === JSON.stringify([step.live.shelves, step.live.more]);
    if (!same) {
      wrong += 1;
      console.log(`DISTINTO: ${step.name}, faltan ${step.live.more} y ${more}`);
      shelves.forEach((rows: unknown[], i: number) => rows.concat(step.live.shelves[i]).forEach((_, j) => {
        const [ours, theirs] = [JSON.stringify(step.live.shelves[i][j]), JSON.stringify(rows[j])];
        if (ours !== theirs) console.log(`  sección ${i}, fila ${j}\n    T4 ${ours}\n    T3 ${theirs}`);
      }));
    }
    delete step.live;
  }
  console.log(`en vivo: ${wrong} momentos distintos`);
  if (wrong > 0) process.exitCode = 1;
  save(args[1]!, [scenario]);
  console.log(`${scenario.steps.length} pasos, ${scenario.steps.flatMap((s) => s.expect!).length} comparaciones`);
}
