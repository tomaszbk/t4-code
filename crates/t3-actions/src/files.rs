//! Los archivos de la carpeta de un hilo: qué hay en cada carpeta, y qué dice cada uno.
//!
//! Portado de T3 Code (MIT): `apps/web/src/components/files/{useDirectoryEntries,filePreviewMode}.ts`.

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use t3_state::record::{str_of, text};

use crate::failure::{Failure, Refusal};
use crate::server::Server;

/// Lo que hay en una carpeta.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Item {
    /// Desde la carpeta del hilo.
    pub path: String,
    pub is_folder: bool,
    /// Git no lo sigue.
    pub is_ignored: bool,
}

/// Un archivo de texto.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Contents {
    pub text: String,
    pub bytes: u64,
    /// Es más largo: `text` es el principio.
    pub is_cut: bool,
    /// Un enlace lo lleva afuera de la carpeta, donde el servidor no deja escribir.
    pub is_read_only: bool,
}

fn items(found: &Value) -> Vec<Item> {
    let all = found["entries"].as_array().into_iter().flatten();
    all.filter_map(|one| {
        Some(Item {
            path: text(one, "path")?.to_owned(),
            is_folder: str_of(one, "kind") == "directory",
            is_ignored: one["ignored"] == true,
        })
    })
    .collect()
}

/// La carpeta en la que está, o vacío.
pub fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

impl Server {
    /// Lo que hay en `folder`, que es relativa a `cwd`; vacía es la de arriba.
    pub fn list_folder(&self, cwd: &str, folder: &str) -> Result<Vec<Item>, Failure> {
        let mut asked = json!({ "cwd": cwd });
        if !folder.is_empty() {
            asked["directoryPath"] = folder.into();
        }
        let mut found = items(&self.read("projects.listEntries", &asked)?);
        // Un servidor puede mandar también lo que hay más adentro.
        found.retain(|one| parent(&one.path) == folder);
        Ok(found)
    }

    /// Los que se parecen a `query`, y si había más.
    pub fn find_files(&self, cwd: &str, query: &str) -> Result<(Vec<Item>, bool), Failure> {
        let asked = json!({ "cwd": cwd, "query": query, "limit": 200 });
        let found = self.read("projects.searchEntries", &asked)?;
        Ok((items(&found), found["truncated"] == true))
    }

    pub fn read_file(&self, cwd: &str, path: &str) -> Result<Contents, Failure> {
        let asked = json!({ "cwd": cwd, "relativePath": path });
        let found = self.read("projects.readFile", &asked)?;
        Ok(Contents {
            text: str_of(&found, "contents").to_owned(),
            bytes: found["byteLength"].as_u64().unwrap_or(0),
            is_cut: found["truncated"] == true,
            is_read_only: found["readOnly"] == true,
        })
    }

    /// Guarda un archivo solo si todavía dice alguno de los textos de `replaces`, que son de
    /// [`revision`]. Repetirlo no hace nada: por eso, si se corta, se repite. `None`: lo pisa.
    pub fn write_file(
        &self,
        cwd: &str,
        path: &str,
        contents: &str,
        replaces: Option<&[String]>,
    ) -> Result<(), Failure> {
        let mut asked = json!({ "cwd": cwd, "relativePath": path, "contents": contents });
        if let Some(replaces) = replaces {
            // Los servidores hasta 0.1.17 no miran `ifRevisions` y pisan lo que haya.
            let is_ours = match self.read_file(cwd, path) {
                Ok(now) => {
                    !now.is_cut && (now.text == contents || replaces.contains(&revision(&now.text)))
                }
                Err(Failure::Refused(_)) => false,
                Err(cut) => return Err(cut),
            };
            if !is_ours {
                return Err(Failure::Refused(Refusal {
                    reason: CHANGED.into(),
                    ..Refusal::default()
                }));
            }
            asked["ifRevisions"] = replaces.into();
        }
        let done = match replaces {
            Some(_) => self.read("projects.writeFile", &asked),
            None => self.once("projects.writeFile", &asked),
        };
        done.map(|_| ())
    }
}

const CHANGED: &str = "changed_on_disk";

/// `fileContentRevision`: el nombre de un texto, para decir cuál se reemplaza.
pub fn revision(contents: &str) -> String {
    let hash = Sha256::digest(contents.as_bytes());
    let hash: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{}:{hash}", contents.encode_utf16().count())
}

/// Lo cambió otro desde que se leyó: no se escribió nada.
pub fn changed_on_disk(failure: &Failure) -> bool {
    failure.refusal().is_some_and(|said| said.reason == CHANGED)
}

/// `filePreviewReadErrorMessage`: por qué no se pudo leer un archivo, si el servidor lo explicó.
pub fn unreadable(failure: &Failure) -> Option<&'static str> {
    Some(match failure.refusal()?.reason.as_str() {
        "path_not_file" => "The path is a directory or special file, not a regular file.",
        "binary_file" => "The file is binary and cannot be displayed as text.",
        "workspace_path_outside_root" => "The requested path is outside the workspace.",
        "resolved_path_outside_root" => "The path resolves to a location outside the workspace.",
        "operation_failed" => {
            "The file could not be accessed or read. It may be missing or inaccessible."
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_knows_what_is_ignored() {
        let found = json!({ "entries": [
            { "path": "src", "kind": "directory" },
            { "path": "target", "kind": "directory", "ignored": true },
            { "path": "src/a.rs", "kind": "file" },
            { "kind": "file" },
        ]});
        let all = items(&found);
        assert_eq!(all.len(), 3);
        assert!(all[0].is_folder && !all[0].is_ignored && all[1].is_ignored);
        assert_eq!(
            revision("ñ😀"),
            "3:d0aed7027fa2ae43f164f1ec4e3f6f6fa7ef17078afcd06dd077cd8f5d43e7e7",
        );
        assert_eq!((parent("src"), parent("src/red/a.rs")), ("", "src/red"));
    }
}
