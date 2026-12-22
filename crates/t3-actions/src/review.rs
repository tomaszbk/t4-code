//! Lo que cambió en la carpeta de un hilo: contra su rama base, sin guardar, en un commit o en un
//! turno. Primero llega la lista de archivos, y después el parche de los que se miran.
//!
//! Portado de T3 Code (MIT): `packages/client-runtime/src/state/review.ts`,
//! `packages/contracts/src/review.ts`, `apps/web/src/lib/baseRefChoices.ts` y
//! `packages/shared/src/changedFileKind.ts`.

use std::collections::HashMap;

use serde_json::{Value, json};
use t3_state::Projection;
use t3_state::record::{flag, str_of, text};

use crate::failure::Failure;
use crate::server::Server;

/// Cuántos archivos entran en un pedido, y hasta cuántas líneas: el primero espera a todos.
const GROUP: usize = 32;
const GROUP_LINES: u64 = 3_000;
/// Lo que agrega el servidor si tuvo que cortar el parche de un turno.
const CUT: &str = "\n\n[truncated]";

/// Qué se compara.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// La rama contra su base. `None`: la que elija el servidor.
    Branch(Option<String>),
    /// Lo que no se guardó en ningún commit.
    Uncommitted,
    Commit(String),
}

impl Scope {
    fn kind(&self) -> &'static str {
        match self {
            Scope::Branch(_) => "branch-range",
            Scope::Uncommitted => "working-tree",
            Scope::Commit(_) => "commit",
        }
    }

    fn request(&self, cwd: &str, ignore_space: bool) -> Value {
        let mut ask = json!({ "cwd": cwd, "ignoreWhitespace": ignore_space });
        match self {
            Scope::Branch(Some(base)) => ask["baseRef"] = (&**base).into(),
            Scope::Commit(sha) => ask["commitSha"] = (&**sha).into(),
            _ => {}
        }
        ask
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Edited,
    Moved,
    MovedAndEdited,
    New,
    Deleted,
}

impl Change {
    const ALL: [(Change, &'static str); 5] = [
        (Change::Edited, "change"),
        (Change::Moved, "rename-pure"),
        (Change::MovedAndEdited, "rename-changed"),
        (Change::New, "new"),
        (Change::Deleted, "deleted"),
    ];

    fn read(name: &str) -> Option<Change> {
        let mut all = Change::ALL.iter();
        all.find(|(_, n)| *n == name).map(|(c, _)| *c)
    }

    fn name(self) -> &'static str {
        let mut all = Change::ALL.iter();
        all.find(|(c, _)| *c == self).map_or("change", |(_, n)| n)
    }
}

/// Un archivo de la lista.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stat {
    pub path: String,
    pub previous: Option<String>,
    /// Los servidores viejos no lo dicen.
    pub change: Option<Change>,
    pub added: u64,
    pub removed: u64,
}

impl Stat {
    fn read(value: &Value) -> Stat {
        let count = |field: &str| value[field].as_u64().unwrap_or(0);
        Stat {
            path: str_of(value, "path").into(),
            previous: text(value, "previousPath").map(Into::into),
            change: Change::read(str_of(value, "changeType")),
            added: count("additions"),
            removed: count("deletions"),
        }
    }

    fn request(&self, kind: &str) -> Value {
        let mut one =
            json!({ "path": self.path, "previousPath": self.previous, "sourceKind": kind });
        if let Some(change) = self.change {
            one["changeType"] = change.name().into();
        }
        one
    }

    fn is(&self, other: &Stat) -> bool {
        self.path == other.path && self.previous == other.previous
    }
}

/// Lo que contestó el servidor sobre una comparación.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Source {
    pub subject: Option<String>,
    pub base: Option<String>,
    pub head: Option<String>,
    merge_base: Option<String>,
    pub patch: String,
    /// El parche no entró entero.
    pub truncated: bool,
    /// Los parches se piden aparte.
    deferred: bool,
    /// `None`: un servidor viejo que solo manda el parche.
    pub files: Option<Vec<Stat>>,
}

impl Source {
    fn read(value: &Value) -> Source {
        let maybe = |field: &str| text(value, field).map(str::to_owned);
        let files = value["files"].as_array();
        Source {
            subject: maybe("commitSubject"),
            base: maybe("baseRef"),
            head: maybe("headRef"),
            merge_base: maybe("mergeBase"),
            patch: str_of(value, "diff").into(),
            truncated: flag(value, "truncated"),
            deferred: flag(value, "patchesDeferred"),
            files: files.map(|all| all.iter().map(Stat::read).collect()),
        }
    }

    /// Los archivos cuyo parche hay que pedir. Ninguno: el parche ya vino entero.
    pub fn pending(&self) -> &[Stat] {
        match &self.files {
            Some(files) if self.deferred || self.truncated => files,
            _ => &[],
        }
    }
}

/// El parche de un archivo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch {
    pub text: String,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub sha: String,
    pub subject: String,
    /// Cuándo, en ISO 8601.
    pub at: String,
}

/// Un turno con cambios guardados.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnDiff {
    pub run: String,
    /// El número que ve la persona.
    pub number: u64,
    pub at: String,
}

/// Los turnos que se pueden ver, el último primero.
pub fn turns(p: &Projection) -> Vec<TurnDiff> {
    let mut by_run: HashMap<&str, TurnDiff> = HashMap::new();
    for one in &p.checkpoints {
        let one: &Value = one;
        let (Some(run), Some(number)) = (text(one, "runId"), one["appRunOrdinal"].as_u64()) else {
            continue;
        };
        if str_of(one, "status") == "stale" {
            continue;
        }
        let at = str_of(one, "capturedAt");
        if by_run.get(run).is_none_or(|old| *old.at < *at) {
            let (run_, at) = (run.to_owned(), at.to_owned());
            by_run.insert(
                run,
                TurnDiff {
                    run: run_,
                    number,
                    at,
                },
            );
        }
    }
    let mut all: Vec<_> = by_run.into_values().collect();
    all.sort_by_key(|t| std::cmp::Reverse(t.number));
    all
}

/// Cambia cuando el agente pudo haber tocado la carpeta: al terminar una herramienta o un turno.
/// `deriveWorkspaceMutationId` de `packages/client-runtime` (T3 Code, MIT).
pub fn workspace_revision(p: &Projection) -> String {
    const TOUCH: [&str; 4] = [
        "command_execution",
        "file_change",
        "dynamic_tool",
        "subagent",
    ];
    let (mut last, mut running) = (None, 0);
    for v in p.visible_turn_items.iter().rev() {
        let item: &Value = &v.item;
        if !TOUCH.contains(&str_of(item, "type")) {
            continue;
        }
        match str_of(item, "status") {
            "pending" | "running" | "waiting" => running += usize::from(last.is_some()),
            _ => last = last.or_else(|| text(item, "id")),
        }
    }
    let turn = turns(p).into_iter().next().map(|t| t.at);
    format!("{last:?} {turn:?} {running}")
}

/// Una rama contra la que comparar: la de acá, la del servidor de git, o las dos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Base {
    pub label: String,
    pub local: Option<String>,
    pub remote: Option<String>,
}

fn bases(local: &Value, remote: &Value, head: &str) -> Vec<Base> {
    let refs = |all: &Value| -> Vec<Value> {
        let all = all["refs"].as_array().into_iter().flatten();
        all.cloned().collect()
    };
    let short = |one: &Value| {
        let name = str_of(one, "name");
        let from = text(one, "remoteName").and_then(|r| name.strip_prefix(r)?.strip_prefix('/'));
        from.unwrap_or(name).to_owned()
    };
    let mut left = refs(remote);
    let mut all: Vec<Base> = Vec::new();
    for one in refs(local) {
        let name = str_of(&one, "name");
        if name == head {
            continue;
        }
        let same = |r: &Value| short(r) == name;
        let origin = |r: &&Value| same(r) && str_of(r, "remoteName") == "origin";
        let at = left.iter().find(origin).or(left.iter().find(|r| same(r)));
        let found = at.map(|r| str_of(r, "name").to_owned());
        left.retain(|r| found.as_deref() != Some(str_of(r, "name")));
        all.push(Base {
            label: name.into(),
            local: Some(name.into()),
            remote: found,
        });
    }
    all.extend(left.iter().map(|r| Base {
        label: str_of(r, "name").into(),
        local: None,
        remote: Some(str_of(r, "name").into()),
    }));
    all
}

/// Cuántos de estos, desde el primero, entran en un pedido. Uno largo va solo.
fn group_size(files: &[&Stat]) -> usize {
    let mut lines = 0;
    let end = files.iter().enumerate().position(|(i, f)| {
        lines += f.added + f.removed;
        i == GROUP || (i > 0 && lines > GROUP_LINES)
    });
    end.unwrap_or(files.len())
}

impl Server {
    /// La lista de archivos de una comparación. `None`: el servidor no la conoce.
    pub fn review(
        &self,
        cwd: &str,
        scope: &Scope,
        ignore_space: bool,
    ) -> Result<Option<Source>, Failure> {
        let mut ask = scope.request(cwd, ignore_space);
        ask["metadataOnly"] = true.into();
        if !matches!(scope, Scope::Commit(_)) {
            ask["sourceKind"] = scope.kind().into();
        }
        let found = self.read("review.getDiffPreview", &ask)?;
        Ok(pick(&found, scope.kind(), None).map(Source::read))
    }

    /// Los parches de algunos archivos, en el orden en que se piden. `grouped`: el servidor sabe
    /// contestar varios juntos. Si `on` devuelve `false` no se piden más.
    pub fn review_patches(
        &self,
        cwd: &str,
        scope: &Scope,
        source: &Source,
        files: &[Stat],
        (ignore_space, grouped): (bool, bool),
        mut on: impl FnMut(&Stat, Result<Patch, Failure>) -> bool,
    ) {
        let mut ask = scope.request(cwd, ignore_space);
        if let Some(base) = &source.merge_base {
            ask["mergeBase"] = (&**base).into();
        }
        if let (Scope::Branch(None), Some(base)) = (scope, &source.base) {
            ask["baseRef"] = (&**base).into();
        }
        let kind = scope.kind();
        let mut left: Vec<&Stat> = files.iter().collect();
        while !left.is_empty() {
            let size = if grouped { group_size(&left) } else { 1 };
            let mut group: Vec<&Stat> = left.drain(..size.max(1)).collect();
            while group.len() > 1 {
                let mut ask = ask.clone();
                ask["files"] = group.iter().map(|f| f.request(kind)).collect();
                // Si el grupo falla se piden de a uno, y ahí se sabe cuál no anda.
                let found = self.read("review.getDiffPreview", &ask).unwrap_or_default();
                let before = group.len();
                let mut go = true;
                group.retain(|f| match pick(&found, kind, Some(f)) {
                    Some(one) => {
                        go &= on(f, Ok(patch(one)));
                        false
                    }
                    None => true,
                });
                if !go {
                    return;
                }
                if group.len() == before {
                    break;
                }
            }
            for file in group {
                let mut ask = ask.clone();
                ask["file"] = file.request(kind);
                let found = self.read("review.getDiffPreview", &ask);
                let found = found.and_then(|v| {
                    pick(&v, kind, None).map(patch).ok_or_else(|| {
                        Failure::not_allowed("Diff no longer available. Refresh the comparison.")
                    })
                });
                if !on(file, found) {
                    return;
                }
            }
        }
    }

    /// Los commits de la rama que no están en su base, y si hay más de los que vinieron.
    pub fn review_commits(
        &self,
        cwd: &str,
        base: Option<&str>,
    ) -> Result<(Vec<Commit>, bool), Failure> {
        let mut ask = json!({ "cwd": cwd });
        if let Some(base) = base {
            ask["baseRef"] = base.into();
        }
        let found = self.read("review.getBranchCommits", &ask)?;
        let all = found["commits"].as_array().into_iter().flatten();
        let all = all.map(|c| Commit {
            sha: str_of(c, "sha").into(),
            subject: str_of(c, "subject").into(),
            at: str_of(c, "committedAt").into(),
        });
        Ok((all.collect(), flag(&found, "truncated")))
    }

    /// Un archivo entero, antes y después, para mostrar lo que el parche se saltea.
    pub fn review_contents(
        &self,
        cwd: &str,
        scope: &Scope,
        source: &Source,
        file: &Stat,
    ) -> Result<(String, String), Failure> {
        let found = self.read(
            "review.getDiffFileContents",
            &json!({
                "cwd": cwd, "sourceKind": scope.kind(),
                "changeType": file.change.unwrap_or(Change::Edited).name(),
                "baseRef": source.base, "headRef": source.head,
                "oldPath": file.previous.as_ref().unwrap_or(&file.path), "newPath": file.path,
            }),
        )?;
        let of = |field: &str| str_of(&found, field).to_owned();
        Ok((of("oldContents"), of("newContents")))
    }

    /// Lo que cambió en un turno.
    pub fn turn_diff(&self, thread: &str, turn: u64, ignore_space: bool) -> Result<Patch, Failure> {
        let found = self.read(
            "orchestration.getTurnDiff",
            &json!({
                "threadId": thread, "fromTurnCount": turn.saturating_sub(1), "toTurnCount": turn,
                "ignoreWhitespace": ignore_space,
            }),
        )?;
        let all = str_of(&found, "diff");
        let whole = all.strip_suffix(CUT);
        Ok(Patch {
            text: whole.unwrap_or(all).into(),
            truncated: whole.is_some(),
        })
    }

    /// Contra qué ramas se puede comparar, menos `head`.
    pub fn bases(&self, cwd: &str, query: &str, head: &str) -> Result<Vec<Base>, Failure> {
        let ask = |kind: &str| {
            let mut ask = json!({
                "cwd": cwd, "limit": 100, "refKind": kind, "includeMatchingRemoteRefs": true,
            });
            if !query.trim().is_empty() {
                ask["query"] = query.trim().into();
            }
            self.read("vcs.listRefs", &ask)
        };
        Ok(bases(&ask("local")?, &ask("remote")?, head))
    }
}

/// La comparación de esa clase, y de ese archivo si se pasa.
fn pick<'a>(found: &'a Value, kind: &str, file: Option<&Stat>) -> Option<&'a Value> {
    let mut all = found["sources"].as_array()?.iter();
    all.find(|s| {
        str_of(s, "kind") == kind
            && file.is_none_or(|f| {
                let mut has = s["files"].as_array().into_iter().flatten();
                has.any(|one| Stat::read(one).is(f))
            })
    })
}

fn patch(source: &Value) -> Patch {
    Patch {
        text: str_of(source, "diff").into(),
        truncated: flag(source, "truncated"),
    }
}

const GENERATED: [&str; 26] = [
    ".terraform.lock.hcl",
    "bun.lock",
    "bun.lockb",
    "cargo.lock",
    "composer.lock",
    "deno.lock",
    "flake.lock",
    "gemfile.lock",
    "go.sum",
    "go.work.sum",
    "gradle.lockfile",
    "mix.lock",
    "module.bazel.lock",
    "npm-shrinkwrap.json",
    "package-lock.json",
    "package.resolved",
    "packages.lock.json",
    "pdm.lock",
    "pipfile.lock",
    "pixi.lock",
    "pnpm-lock.yaml",
    "podfile.lock",
    "poetry.lock",
    "pubspec.lock",
    "uv.lock",
    "yarn.lock",
];
const TEST_DIRS: [&str; 19] = [
    "__fixtures__",
    "__mocks__",
    "__snapshots__",
    "fakes",
    "fixture",
    "fixtures",
    "mock",
    "mocks",
    "stubs",
    "testdata",
    "__tests__",
    "__test__",
    "cypress",
    "e2e",
    "evals",
    "spec",
    "specs",
    "test",
    "tests",
];

/// Una prueba, o algo que solo usan las pruebas. Por el nombre, como T3.
pub fn is_test(path: &str) -> bool {
    let (dirs, name) = path.rsplit_once('/').unwrap_or(("", path));
    let low = name.to_lowercase();
    let in_dir = |set: &[&str]| dirs.split('/').any(|d| set.contains(&&*d.to_lowercase()));
    let made = [".generated.", ".gen.", ".min.js", ".min.css", ".pb."];
    if GENERATED.contains(&&*low)
        || made.iter().any(|m| low.contains(m))
        || in_dir(&["__generated__", "_generated", "generated"])
    {
        return false;
    }
    let Some((stem, ext)) = low.rsplit_once('.') else {
        return in_dir(&TEST_DIRS);
    };
    let kind = stem.rsplit_once('.').map_or("", |(_, k)| k);
    let support = |k: &str| {
        let k = k.strip_suffix('s').unwrap_or(k);
        ["mock", "fixture", "stub", "fake"].contains(&k)
    };
    // `MockClock.ts` sí, `Mockup.ts` no: después va una mayúscula o un separador.
    let starts = || {
        let words = ["mock", "fixture", "stub", "fake"];
        words.iter().any(|w| {
            let Some(rest) = low
                .strip_prefix(w)
                .and_then(|_| name.get(w.len()..))
                .map(|r| r.strip_prefix('s').unwrap_or(r))
            else {
                return false;
            };
            rest.starts_with(|c: char| c.is_ascii_uppercase() || "-_.".contains(c))
        })
    };
    // `FooTest.java` es de prueba, `Latest.java` no.
    let class = || {
        let stem = &name[..name.len() - ext.len() - 1];
        let code = [
            "java", "kt", "kts", "scala", "groovy", "cs", "php", "swift", "m",
        ];
        code.contains(&ext) && ["Test", "Tests", "Spec"].iter().any(|s| stem.ends_with(s))
    };
    let js = matches!(
        ext,
        "js" | "ts" | "jsx" | "tsx" | "mjs" | "mts" | "cjs" | "cts"
    );
    ext == "snap"
        || support(kind)
        || ["test", "spec", "e2e", "eval", "stories"].contains(&kind)
        || (js && ["test-d", "spec-d", "cy"].contains(&kind))
        || ["_test", "_tests", "_spec"]
            .iter()
            .any(|s| stem.ends_with(s))
        || (ext == "py" && (stem.starts_with("test_") || ["tests", "conftest"].contains(&stem)))
        || ["vitest.setup", "jest.setup"].contains(&stem)
        || (js && ["test", "spec"].contains(&stem))
        || starts()
        || class()
        || in_dir(&TEST_DIRS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stat(path: &str, lines: u64) -> Stat {
        Stat {
            path: path.into(),
            previous: None,
            change: None,
            added: lines,
            removed: 0,
        }
    }

    #[test]
    fn la_carpeta_cambia_cuando_termina_una_herramienta() {
        let con = |items: &[(&str, &str, &str)]| {
            let items = items.iter().enumerate().map(|(n, (id, tipo, estado))| {
                json!({
                    "position": n, "visibility": "local",
                    "sourceThreadId": "h", "sourceItemId": id,
                    "item": {"id": id, "type": tipo, "status": estado},
                })
            });
            let mut p = json!({"thread": {"id": "h"}, "updatedAt": ""});
            for lista in [
                "runs",
                "attempts",
                "nodes",
                "subagents",
                "providerSessions",
                "providerThreads",
                "providerTurns",
                "runtimeRequests",
                "messages",
                "plans",
                "turnItems",
                "checkpointScopes",
                "checkpoints",
                "contextHandoffs",
                "contextTransfers",
            ] {
                p[lista] = json!([]);
            }
            p["visibleTurnItems"] = items.collect();
            workspace_revision(&serde_json::from_value(p).unwrap())
        };
        let nada = con(&[]);
        let corre = [("a", "command_execution", "running")];
        assert_eq!(con(&corre), nada, "todavía no terminó");
        let una = con(&[("a", "command_execution", "completed")]);
        assert_ne!(una, nada);
        let habla = [
            ("a", "command_execution", "completed"),
            ("b", "assistant_message", "completed"),
        ];
        assert_eq!(con(&habla), una);
        // Dos a la vez: la de antes termina después.
        let (vieja, nueva) = (
            ("a", "file_change", "running"),
            ("b", "subagent", "completed"),
        );
        let antes = con(&[vieja, nueva]);
        assert_ne!(antes, con(&[("a", "file_change", "completed"), nueva]));
    }

    #[test]
    fn las_pruebas_se_reconocen_por_el_nombre() {
        for yes in [
            "src/a.test.ts",
            "a_test.go",
            "test_a.py",
            "FooTest.java",
            "tests/util.rs",
            "a/__mocks__/b.js",
            "MockClock.ts",
            "mocks.ts",
            "a.fixtures.json",
            "x.snap",
            "jest.setup.ts",
            "test.ts",
        ] {
            assert!(is_test(yes), "{yes}");
        }
        for no in [
            "Latest.java",
            "Mockup.ts",
            "src/contest.ts",
            "tests/Cargo.lock",
            "src/a.ts",
            "README.md",
            "mañana.ts",
            "ñ",
        ] {
            assert!(!is_test(no), "{no}");
        }
    }

    #[test]
    fn los_pedidos_se_juntan_hasta_un_limite() {
        let size = |lines: &[u64]| {
            let all: Vec<_> = lines.iter().map(|n| stat("a", *n)).collect();
            group_size(&all.iter().collect::<Vec<_>>())
        };
        assert_eq!(size(&[9_000, 1]), 1, "uno largo va solo");
        assert_eq!(size(&[1_000, 2_000, 1]), 2);
        assert_eq!(size(&[1; 40]), 32);
        assert_eq!(size(&[1, 2]), 2);
    }

    #[test]
    fn lo_que_contesta_el_servidor() {
        let found = json!({ "sources": [
            { "kind": "working-tree", "diff": "", "truncated": false },
            { "kind": "branch-range", "baseRef": "main", "headRef": "f", "diff": "",
              "truncated": false, "patchesDeferred": true, "files": [
                { "path": "b", "previousPath": "a", "changeType": "rename-pure",
                  "additions": 2, "deletions": 1 }] },
        ] });
        let one = Source::read(pick(&found, "branch-range", None).unwrap());
        assert_eq!(one.base.as_deref(), Some("main"));
        let file = &one.pending()[0];
        assert_eq!(
            (file.change, file.added, file.removed),
            (Some(Change::Moved), 2, 1)
        );
        assert_eq!(file.request("commit")["changeType"], "rename-pure");
        assert!(pick(&found, "branch-range", Some(file)).is_some());
        assert!(pick(&found, "branch-range", Some(&stat("b", 0))).is_none());
        // Con el parche ya entero no hay nada más que pedir.
        assert!(
            Source {
                deferred: false,
                ..one
            }
            .pending()
            .is_empty()
        );
    }

    #[test]
    fn cada_rama_con_la_suya_de_afuera() {
        let refs = |all: Value| json!({ "refs": all });
        let all = bases(
            &refs(json!([{ "name": "main" }, { "name": "f" }, { "name": "sola" }])),
            &refs(json!([
                { "name": "fork/main", "remoteName": "fork" },
                { "name": "origin/main", "remoteName": "origin" },
                { "name": "origin/x", "remoteName": "origin" },
            ])),
            "f",
        );
        let says: Vec<_> = all
            .iter()
            .map(|b| (&*b.label, b.local.as_deref(), b.remote.as_deref()))
            .collect();
        assert_eq!(
            says,
            [
                ("main", Some("main"), Some("origin/main")),
                ("sola", Some("sola"), None),
                ("fork/main", None, Some("fork/main")),
                ("origin/x", None, Some("origin/x")),
            ]
        );
    }
}
