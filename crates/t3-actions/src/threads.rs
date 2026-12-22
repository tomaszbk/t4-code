//! Crear un hilo eligiendo solo la PC y el proyecto, y crear un proyecto desde una carpeta.
//!
//! Portado de T3 Code (MIT): `apps/web/src/hooks/useHandleNewThread.ts`,
//! `packages/shared/src/projectSettings.ts` y `packages/contracts/src/{project,filesystem}.ts`.

use serde_json::{Value, json};
use t3_state::Effect;
use t3_state::record::{id, str_of, text};

use crate::config::{Config, InteractionMode, RuntimeMode};
use crate::failure::Failure;
use crate::mentions::plain;
use crate::messages::Message;
use crate::selection::Selection;
use crate::server::{LAUNCH, Pending, Receipt, Server};

/// Dónde trabaja el hilo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Workspace {
    /// En la carpeta del proyecto.
    Project,
    /// En una copia aparte (`git worktree`), que arma el servidor.
    Worktree {
        /// La rama de la que sale.
        base: String,
        /// Desde esa rama en el remoto, no desde lo que haya en la carpeta.
        from_origin: bool,
    },
}

/// Un hilo por crear, ya con los valores que usaría T3. Sale de [`Server::new_thread`]; se puede
/// cambiar cualquier campo antes de mandarlo.
#[derive(Debug, Clone)]
pub struct NewThread {
    /// Su identidad, ya puesta: se puede abrir antes de que el servidor conteste.
    pub id: String,
    pub project: String,
    pub selection: Selection,
    pub runtime_mode: RuntimeMode,
    pub interaction_mode: InteractionMode,
    pub workspace: Workspace,
}

/// Un proyecto, tal como hace falta para elegirlo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub id: String,
    pub title: String,
    pub root: String,
    /// Ya existía uno en esa carpeta.
    pub existed: bool,
    /// La fila entera, como la piden [`Server::new_thread`] y [`Config`].
    pub row: Value,
}

/// Una rama de la que puede salir una copia aparte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch {
    pub name: String,
    /// La que tiene puesta la carpeta.
    pub current: bool,
    pub is_default: bool,
    /// Solo está en el remoto: el nombre ya dice cuál (`origin/x`).
    pub is_remote: bool,
}

/// Lo que hay en una carpeta del servidor. Solo subcarpetas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    pub path: String,
    /// Nombre y ruta completa.
    pub entries: Vec<(String, String)>,
}

/// El título hasta que el servidor escriba uno: el principio del mensaje.
fn title(message: Option<&Message>) -> String {
    const MAX: usize = 50;
    let Some(message) = message else {
        return "New thread".into();
    };
    let line = plain(&message.text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if !line.is_empty() {
        let short: String = line.chars().take(MAX).collect();
        return match short.len() < line.len() {
            true => format!("{}...", short.trim_end()),
            false => short,
        };
    }
    match message.attachments.as_slice() {
        [] => "New thread".into(),
        [one] => one.name.clone(),
        many => format!("{} files", many.len()),
    }
}

/// Para comparar carpetas: sin la barra final.
fn trim_path(path: &str) -> &str {
    match path.trim_end_matches(['/', '\\']) {
        "" => path,
        rest => rest,
    }
}

/// `isNewProjectFolder`: una carpeta directamente adentro de donde T3 crea proyectos.
fn is_fresh_folder(root: &str, projects_root: &str) -> bool {
    trim_path(root)
        .strip_prefix(trim_path(projects_root))
        .and_then(|rest| rest.strip_prefix(['/', '\\']))
        .is_some_and(|name| !name.is_empty() && !name.contains(['/', '\\']))
}

fn launch_command(new: &NewThread, message: Option<&Message>) -> Result<Pending, Failure> {
    if let Some(why) = message.and_then(Message::problem) {
        return Err(Failure::NotAllowed(why));
    }
    let mut payload = json!({
        "creationSource": "web",
        "threadId": new.id,
        "projectId": new.project,
        "title": title(message),
        "generateTitle": true,
        "modelSelection": new.selection.json(),
        "runtimeMode": new.runtime_mode.as_str(),
        "interactionMode": new.interaction_mode.as_str(),
        "workspaceStrategy": match &new.workspace {
            Workspace::Project => json!({ "type": "root" }),
            Workspace::Worktree { base, from_origin } => json!({
                "type": "worktree", "baseRef": base, "startFromOrigin": from_origin,
            }),
        },
    });
    let thread = new.id.clone();
    let effect = match message {
        Some(message) => {
            payload["initialMessage"] = message.body();
            Effect::Message {
                thread,
                message: message.id.clone(),
            }
        }
        None => Effect::Thread { thread },
    };
    Ok(Pending::new(LAUNCH, payload, effect))
}

impl Pending {
    /// Un hilo nuevo con su primer mensaje, sin mandar nada. Como los mensajes, se puede guardar en disco
    /// y se manda con [`Server::deliver`].
    pub fn launch(new: &NewThread, message: &Message) -> Result<Pending, Failure> {
        launch_command(new, Some(message))
    }
}

impl Server {
    /// Prepara un hilo con los valores por defecto de T3 para ese proyecto (la fila de la lista).
    /// `last` es el modelo del hilo abierto o el último usado; `now`, la hora en milisegundos.
    ///
    /// Puede hacer un par de lecturas cortas para decidir dónde trabaja.
    pub fn new_thread(
        &self,
        config: &Config,
        project: &Value,
        last: Option<&Selection>,
        now: i64,
    ) -> Result<NewThread, Failure> {
        let selection = config
            .default_selection(Some(project), last, now)
            .ok_or_else(|| Failure::not_allowed("No agent is available on this machine."))?;
        Ok(NewThread {
            id: t3_wire::new_id(),
            project: id(project).into(),
            selection,
            runtime_mode: config.default_runtime_mode(Some(project)),
            interaction_mode: InteractionMode::Default,
            workspace: self.workspace(config, project)?,
        })
    }

    /// Dónde trabajaría un hilo nuevo de ese proyecto. Hace un par de lecturas cortas.
    pub fn workspace(&self, config: &Config, project: &Value) -> Result<Workspace, Failure> {
        let root = str_of(project, "workspaceRoot");
        let wants = match config.default_worktree(Some(project)) {
            Some(false) => false,
            Some(true) => {
                let own = &config.settings["projectSettingsOverrides"][id(project)];
                // Un proyecto recién creado todavía no tiene nada que copiar.
                !(own["defaultThreadEnvMode"].is_null()
                    && project["defaultThreadEnvMode"].is_null()
                    && config
                        .new_projects_root
                        .as_deref()
                        .is_some_and(|parent| is_fresh_folder(root, parent))
                    && !self.has_threads(id(project))?)
            }
            None => self.project_file_wants_worktree(root),
        };
        // Sin ninguna rama (repo recién creado) no hay de dónde sacar una copia.
        Ok(match wants.then(|| self.base_branch(root)).flatten() {
            Some(base) => Workspace::Worktree {
                base,
                from_origin: config.worktrees_from_origin(Some(project)),
            },
            None => Workspace::Project,
        })
    }

    fn has_threads(&self, project: &str) -> Result<bool, Failure> {
        let shell = self.shell()?;
        Ok(shell["threads"].as_array().is_some_and(|all| {
            all.iter()
                .any(|thread| str_of(thread, "projectId") == project)
        }))
    }

    /// `defaultThreadEnvMode` del `t3.json` del proyecto. Sin archivo, o ilegible, no.
    fn project_file_wants_worktree(&self, root: &str) -> bool {
        let request = json!({ "cwd": root, "relativePath": "t3.json", "allowMissing": true });
        self.read("projects.readFile", &request)
            .ok()
            .filter(|file| file["exists"] != Value::Bool(false))
            .and_then(|file| serde_json::from_str::<Value>(str_of(&file, "contents")).ok())
            .is_some_and(|file| str_of(&file, "defaultThreadEnvMode") == "worktree")
    }

    /// `resolveDefaultWorktreeBaseBranch`: la rama principal, o la actual. Fuera de git, `None`.
    fn base_branch(&self, root: &str) -> Option<String> {
        let found = self
            .read("vcs.listRefs", &json!({ "cwd": root, "limit": 2 }))
            .ok()?;
        let refs = found["refs"].as_array()?;
        ["isDefault", "current"]
            .iter()
            .find_map(|mark| refs.iter().find(|one| one[mark] == Value::Bool(true)))
            .and_then(|one| text(one, "name"))
            .map(str::to_string)
    }

    /// Las ramas de esa carpeta que tienen `query`, la principal y la actual primero. Fuera de git,
    /// ninguna.
    pub fn branches(&self, root: &str, query: &str) -> Result<Vec<Branch>, Failure> {
        let mut request = json!({ "cwd": root, "limit": 100 });
        if !query.trim().is_empty() {
            request["query"] = query.trim().into();
        }
        let found = self.read("vcs.listRefs", &request)?;
        let all = found["refs"].as_array().into_iter().flatten();
        let mut all: Vec<Branch> = all
            .filter_map(|one| {
                Some(Branch {
                    name: text(one, "name")?.into(),
                    current: one["current"] == Value::Bool(true),
                    is_default: one["isDefault"] == Value::Bool(true),
                    is_remote: one["isRemote"] == Value::Bool(true),
                })
            })
            .collect();
        all.sort_by_key(|one| (!one.is_default, !one.current));
        Ok(all)
    }

    /// Crea el hilo y, si se pasa, manda el primer mensaje con él.
    pub fn launch(&self, new: &NewThread, message: Option<&Message>) -> Result<Receipt, Failure> {
        self.run(launch_command(new, message)?)
    }

    /// Las subcarpetas de `path`. Lo que siga a la última barra filtra por comienzo del nombre: `~/pro`
    /// lista las carpetas de la casa que empiezan con `pro`.
    pub fn browse(&self, path: &str) -> Result<Folder, Failure> {
        let found = self.read("filesystem.browse", &json!({ "partialPath": path }))?;
        Ok(Folder {
            path: str_of(&found, "parentPath").into(),
            entries: found["entries"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|one| Some((text(one, "name")?.into(), text(one, "fullPath")?.into())))
                .collect(),
        })
    }

    /// Los proyectos del servidor.
    pub fn projects(&self) -> Result<Vec<Project>, Failure> {
        let found = self.get("/api/projects")?;
        Ok(found["projects"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|one| one["deletedAt"].is_null() && one["archivedAt"].is_null())
            .map(|one| Project {
                id: id(one).into(),
                title: str_of(one, "title").into(),
                root: str_of(one, "workspaceRoot").into(),
                existed: true,
                row: one.clone(),
            })
            .collect())
    }

    /// Un proyecto en esa carpeta. Si ya hay uno, devuelve ese. `create` hace la carpeta si falta.
    pub fn add_project(&self, root: &str, create: bool) -> Result<Project, Failure> {
        let root = trim_path(root.trim());
        if root.is_empty() {
            return Err(Failure::not_allowed("Choose a folder."));
        }
        let same = |all: Vec<Project>| all.into_iter().find(|one| trim_path(&one.root) == root);
        if let Some(found) = same(self.projects()?) {
            return Ok(found);
        }
        let id = t3_wire::new_id();
        let name = root.rsplit(['/', '\\']).next().unwrap_or(root);
        let mut payload = json!({
            "type": "project.create", "projectId": id, "title": name, "workspaceRoot": root,
        });
        if create {
            payload["createWorkspaceRootIfMissing"] = true.into();
        }
        self.run(Pending::project(payload, &id))?;
        // El servidor puede haber escrito la ruta de otra forma (`~`, enlaces).
        self.projects()?
            .into_iter()
            .find(|one| one.id == id)
            .map(|one| Project {
                existed: false,
                ..one
            })
            .ok_or_else(|| Failure::not_allowed("The project was created but is not listed."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titulo_provisorio() {
        let of = |text: &str| title(Some(&Message::new(text)));
        assert_eq!(title(None), "New thread");
        assert_eq!(of("  arreglar \n el   login "), "arreglar el login");
        assert_eq!(of(&"ñ".repeat(50)), "ñ".repeat(50));
        assert_eq!(of(&"ñ".repeat(51)), format!("{}...", "ñ".repeat(50)));
    }

    #[test]
    fn un_hilo_por_crear_sobrevive_a_un_cierre() {
        let new = NewThread {
            id: "t".into(),
            project: "p".into(),
            selection: Selection::new("guion", "guion"),
            runtime_mode: RuntimeMode::FullAccess,
            interaction_mode: InteractionMode::Default,
            workspace: Workspace::Project,
        };
        let message = Message::new("hola");
        let pending = Pending::launch(&new, &message).unwrap();
        let saved = pending.saved().unwrap().clone();
        let back = Pending::restore(saved.clone()).unwrap();
        assert_eq!((back.id(), back.saved()), (pending.id(), Some(&saved)));
        let out = back.outgoing().unwrap();
        assert_eq!(
            (out.thread, out.message, out.text),
            ("t", &*message.id, "hola")
        );
        assert!(Pending::launch(&new, &Message::new(" ")).is_err());
    }

    #[test]
    fn carpetas_nuevas() {
        assert!(is_fresh_folder("/u/t3/app/", "/u/t3"));
        assert!(!is_fresh_folder("/u/t3", "/u/t3/"));
        assert!(!is_fresh_folder("/u/t3/app/sub", "/u/t3"));
        assert!(!is_fresh_folder("/u/t34/app", "/u/t3"));
        assert_eq!((trim_path("/"), trim_path("/a//")), ("/", "/a"));
    }
}
