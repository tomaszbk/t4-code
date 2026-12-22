//! La carpeta en la que trabaja un hilo: su rama, cuánto cambió, con qué abrirla, y si al borrar el
//! hilo queda una copia de trabajo sin dueño.
//!
//! Portado de T3 Code (MIT): `apps/web/src/components/GitActionsControl.logic.ts`
//! (`resolveChangesTotals`), `apps/web/src/worktreeCleanup.ts`, `apps/web/src/hooks/useThreadActions.ts`
//! y `packages/contracts/src/{git,review,editor}.ts`.

use std::collections::HashSet;

use serde_json::{Value, json};
use t3_state::record::{flag, str_of, text};

use crate::config::Config;
use crate::failure::Failure;
use crate::feed::{Feed, Source};
use crate::server::Server;

/// Con qué se puede abrir una carpeta: id y nombre, en el orden en que se ofrecen.
pub const EDITORS: [(&str, &str); 22] = [
    ("cursor", "Cursor"),
    ("trae", "Trae"),
    ("kiro", "Kiro"),
    ("vscode", "VS Code"),
    ("vscode-insiders", "VS Code Insiders"),
    ("vscodium", "VSCodium"),
    ("zed", "Zed"),
    ("antigravity", "Antigravity"),
    ("devin", "Devin"),
    ("idea", "IntelliJ IDEA"),
    ("aqua", "Aqua"),
    ("clion", "CLion"),
    ("datagrip", "DataGrip"),
    ("dataspell", "DataSpell"),
    ("goland", "GoLand"),
    ("phpstorm", "PhpStorm"),
    ("pycharm", "PyCharm"),
    ("rider", "Rider"),
    ("rubymine", "RubyMine"),
    ("rustrover", "RustRover"),
    ("webstorm", "WebStorm"),
    (FILE_MANAGER, "Finder"),
];

/// El Finder.
pub const FILE_MANAGER: &str = "file-manager";

/// Líneas que cambiaron.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    pub added: u64,
    pub removed: u64,
    /// Contra qué rama. `None`: lo que no se guardó en ningún commit.
    pub base: Option<String>,
}

impl Changes {
    fn read(value: &Value) -> Changes {
        let count = |field: &str| value[field].as_u64().unwrap_or(0);
        Changes {
            added: count("insertions"),
            removed: count("deletions"),
            base: text(value, "baseRef").map(str::to_string),
        }
    }

    fn any(&self) -> bool {
        self.added > 0 || self.removed > 0
    }
}

/// Cómo está el repositorio de una carpeta.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FolderStatus {
    pub is_repo: bool,
    pub branch: Option<String>,
    pub changes: Changes,
    /// Cambia cuando hay que volver a contar lo que cambió en la rama.
    revision: Value,
}

impl FolderStatus {
    fn read(local: &Value) -> FolderStatus {
        let tree = Changes {
            base: None,
            ..Changes::read(&local["workingTree"])
        };
        let branch = local["branchChanges"]
            .is_object()
            .then(|| Changes::read(&local["branchChanges"]));
        FolderStatus {
            is_repo: flag(local, "isRepo"),
            branch: text(local, "refName").map(str::to_string),
            // Una rama sin cambios no puede tapar lo que está sin guardar.
            changes: match branch {
                Some(branch) if branch.any() || !tree.any() => branch,
                _ => tree,
            },
            revision: local.clone(),
        }
    }
}

fn apply(raw: &mut Value, event: &Value) -> bool {
    match str_of(event, "_tag") {
        "snapshot" | "localUpdated" if event["local"].is_object() => {
            *raw = event["local"].clone();
            true
        }
        _ => false,
    }
}

/// La comparación con la rama base: la suma de sus archivos.
fn branch_total(result: &Value) -> Option<Changes> {
    let mut sources = result["sources"].as_array()?.iter();
    let source = sources.find(|s| str_of(s, "kind") == "branch-range")?;
    let files = source["files"].as_array()?;
    let sum = |field: &str| files.iter().filter_map(|f| f[field].as_u64()).sum();
    Some(Changes {
        added: sum("additions"),
        removed: sum("deletions"),
        base: text(source, "baseRef").map(str::to_string),
    })
}

/// `isSameOrInsideProjectPath`.
fn inside(folder: &str, path: &str) -> bool {
    let folder = folder.trim_end_matches(['/', '\\']);
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '\\']))
}

/// El hilo y lo que se borra con él: sus chats al costado y sus subagentes, a cualquier profundidad.
fn falls_with(thread: &str, family: &Value) -> HashSet<String> {
    let all = family["threads"].as_array().map_or(&[][..], |all| all);
    let mut gone = vec![thread.to_string()];
    let mut at = 0;
    while let Some(parent) = gone.get(at).cloned() {
        at += 1;
        for one in all {
            let (id, lineage) = (str_of(one, "id"), &one["lineage"]);
            let falls =
                flag(lineage, "sideChat") || str_of(lineage, "relationshipToParent") == "subagent";
            if falls && str_of(lineage, "parentThreadId") == parent && !gone.iter().any(|g| g == id)
            {
                gone.push(id.to_string());
            }
        }
    }
    gone.into_iter().collect()
}

/// `resolveWorktreeCleanup(...).worktreeOnDelete`: el servidor la borra solo, sin preguntar.
fn cleans_alone(settings: &Value, project: &str) -> bool {
    let own = &settings["projectSettingsOverrides"][project]["worktreeCleanup"];
    let policy = match own.is_null() {
        true => &settings["worktreeCleanup"],
        false => own,
    };
    match str_of(policy, "mode") {
        "custom" => flag(&policy["rules"], "worktreeOnDelete"),
        "off" => false,
        _ => flag(&settings["storageCleanup"], "worktreeOnDelete"),
    }
}

impl Server {
    /// El estado de una carpeta, siempre al día. No le pide al servidor que consulte el remoto.
    pub fn watch_folder(
        &self,
        cwd: &str,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> std::io::Result<Feed<FolderStatus>> {
        let source = Source {
            method: "subscribeVcsStatus",
            input: json!({ "cwd": cwd, "includeRemote": false, "omitWorkingTreeFiles": true }),
            apply,
            read: FolderStatus::read,
        };
        Feed::open(self.link().clone(), source, wake)
    }

    /// Lo que cambió desde la rama base, contando lo que no se guardó. `None`: no hay con qué comparar.
    pub fn branch_changes(&self, cwd: &str) -> Result<Option<Changes>, Failure> {
        let input = json!({
            "cwd": cwd, "ignoreWhitespace": false, "metadataOnly": true, "sourceKind": "branch-range",
        });
        Ok(branch_total(&self.read("review.getDiffPreview", &input)?))
    }

    /// Abre una carpeta en la PC del servidor, con uno de [`Config::editors`].
    pub fn open_in(&self, cwd: &str, editor: &str) -> Result<(), Failure> {
        let input = json!({ "cwd": cwd, "editor": editor, "position": {} });
        self.once("shell.openInEditor", &input).map(drop)
    }

    /// Abre un archivo en un editor, en su línea y columna. `root`: la carpeta del proyecto. Para el
    /// administrador de archivos no sirve: con un programa, lo ejecutaría.
    pub fn open_file(
        &self,
        path: &str,
        (line, column): (Option<u32>, Option<u32>),
        root: &str,
        editor: &str,
    ) -> Result<(), Failure> {
        debug_assert_ne!(editor, FILE_MANAGER);
        let mut position = json!({});
        for (name, n) in [("line", line), ("column", column)] {
            if let Some(n) = n.filter(|n| *n > 0) {
                position[name] = n.into();
            }
        }
        let mut input = json!({ "cwd": path, "editor": editor, "position": position });
        if !root.trim().is_empty() {
            input["projectRoot"] = root.trim().into();
        }
        self.once("shell.openInEditor", &input).map(drop)
    }

    /// Si al borrar un hilo su copia de trabajo queda sin nadie que la use, y hay que preguntar qué
    /// hacer con ella. Ante cualquier duda, `false`: la copia se queda.
    pub fn orphans_worktree(
        &self,
        config: &Config,
        thread: &str,
        project: &str,
        worktree: &str,
    ) -> Result<bool, Failure> {
        // Sin esto el servidor no puede decir quién más la usa.
        if !config.knows_families || cleans_alone(&config.settings, project) {
            return Ok(false);
        }
        if !self.grants("source-control:write")? {
            return Ok(false);
        }
        let projects = self.projects()?;
        let own = projects.iter().find(|p| p.id == project);
        let scratch = config.scratch_root.as_deref();
        if own.is_none_or(|p| scratch.is_some_and(|s| inside(s, &p.root)))
            || projects.iter().any(|p| inside(worktree, &p.root))
        {
            return Ok(false);
        }
        self.unused_worktree(thread, worktree)
    }

    fn unused_worktree(&self, thread: &str, worktree: &str) -> Result<bool, Failure> {
        let family = self.read(
            "orchestration.getThreadFamily",
            &json!({ "threadId": thread }),
        )?;
        let gone = falls_with(thread, &family);
        let input = json!({ "worktreePath": worktree });
        let users = self.read("orchestration.getWorktreeThreadIds", &input)?;
        let users = users["threadIds"].as_array();
        Ok(users.is_some_and(|all| {
            all.iter()
                .all(|id| id.as_str().is_some_and(|id| gone.contains(id)))
        }))
    }

    /// Borra la copia de trabajo de un hilo ya borrado, si nadie la empezó a usar mientras tanto.
    pub fn remove_worktree(
        &self,
        thread: &str,
        project: &str,
        worktree: &str,
    ) -> Result<(), Failure> {
        let projects = self.projects()?;
        let Some(own) = projects.iter().find(|p| p.id == project) else {
            return Ok(());
        };
        if !self.unused_worktree(thread, worktree)? {
            return Ok(());
        }
        let input = json!({ "cwd": own.root, "path": worktree, "force": true });
        self.once("vcs.removeWorktree", &input).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(branch: Value, tree: (u64, u64)) -> FolderStatus {
        let mut raw = Value::Null;
        let local = json!({
            "isRepo": true, "refName": "riego", "branchChanges": branch,
            "workingTree": { "files": [], "insertions": tree.0, "deletions": tree.1 },
        });
        assert!(apply(
            &mut raw,
            &json!({ "_tag": "snapshot", "local": local, "remote": null })
        ));
        assert!(!apply(
            &mut raw,
            &json!({ "_tag": "remoteUpdated", "remote": null })
        ));
        FolderStatus::read(&raw)
    }

    #[test]
    fn que_cambios_se_cuentan() {
        let changes = |added, removed, base: Option<&str>| Changes {
            added,
            removed,
            base: base.map(str::to_string),
        };
        let branch = |a, r| json!({ "baseRef": "main", "insertions": a, "deletions": r });
        assert_eq!(
            status(branch(3, 1), (2, 0)).changes,
            changes(3, 1, Some("main"))
        );
        assert_eq!(status(branch(0, 0), (2, 0)).changes, changes(2, 0, None));
        assert_eq!(
            status(branch(0, 0), (0, 0)).changes,
            changes(0, 0, Some("main"))
        );
        assert_eq!(status(Value::Null, (0, 4)).changes, changes(0, 4, None));

        let preview = json!({ "sources": [
            { "kind": "working-tree", "files": [{ "additions": 9, "deletions": 9 }] },
            { "kind": "branch-range", "baseRef": "main", "files": [
                { "additions": 2, "deletions": 1 }, { "additions": 1, "deletions": 0 } ] },
        ] });
        assert_eq!(branch_total(&preview), Some(changes(3, 1, Some("main"))));
        assert_eq!(branch_total(&json!({ "sources": [] })), None);
    }

    #[test]
    fn quien_se_borra_con_un_hilo() {
        let one = |id: &str, parent: &str, side: bool, kind: &str| {
            json!({ "id": id, "lineage": {
                "parentThreadId": parent, "sideChat": side, "relationshipToParent": kind } })
        };
        let family = json!({ "threads": [
            one("nieto", "hijo", false, "subagent"), one("hijo", "a", false, "subagent"),
            one("costado", "a", true, "fork"), one("copia", "a", false, "fork"),
        ] });
        let mut gone: Vec<_> = falls_with("a", &family).into_iter().collect();
        gone.sort();
        assert_eq!(gone, ["a", "costado", "hijo", "nieto"]);
    }

    #[test]
    fn una_carpeta_dentro_de_otra() {
        assert!(inside("/a/b", "/a/b"));
        assert!(inside("/a/b/", "/a/b/c"));
        assert!(!inside("/a/b", "/a/bc"));
        assert!(!inside("/a/b/c", "/a/b"));
    }

    #[test]
    fn el_servidor_limpia_solo() {
        let general = |on: bool| json!({ "storageCleanup": { "worktreeOnDelete": on } });
        assert!(cleans_alone(&general(true), "p"));
        assert!(!cleans_alone(&general(false), "p"));
        let mut own = general(true);
        own["projectSettingsOverrides"]["p"]["worktreeCleanup"] = json!({ "mode": "off" });
        assert!(!cleans_alone(&own, "p"));
        assert!(cleans_alone(&own, "otro"));
    }
}
