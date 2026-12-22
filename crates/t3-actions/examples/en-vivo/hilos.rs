//! Crear hilos y proyectos, y la configuración.

use std::process::Command;

use t3_actions::threads::Workspace;
use t3_actions::{Message, Selection, slash};
use t3_state::record::str_of;

use crate::stage::{LIMIT, Outcome, Stage, now, said, script};

fn git(root: &str, args: &[&str]) -> Outcome {
    let done = Command::new("git").current_dir(root).args(args).output()?;
    if done.status.success() {
        return Ok(());
    }
    Err(String::from_utf8_lossy(&done.stderr).into_owned().into())
}

pub fn run(t: &mut Stage) -> Outcome {
    let feed = t.server.watch_config(|| {})?;
    let config = feed
        .wait(LIMIT, |now| {
            now.provider("guion")
                .is_some_and(|p| p.is_healthy() && !p.models.is_empty())
        })
        .ok_or("el guion no está listo")?;
    t.check(
        "configuración: proveedores y modelos de prueba",
        config
            .provider("guion")
            .is_some_and(|p| p.is_healthy() && p.models.len() >= 2),
    );
    println!(
        "dato  {}: modelos del guion → {:?}",
        t.name,
        config.provider("guion").map(|p| (
            p.is_healthy(),
            p.models.iter().map(|m| m.slug.clone()).collect::<Vec<_>>()
        ))
    );
    t.check(
        "configuración: la misma leída una vez",
        config.providers.len() == t.config.providers.len(),
    );
    let picked = config.default_selection(Some(&t.project), None, now());
    println!(
        "dato  {}: modelo por defecto sin nada previo → {picked:?}",
        t.name
    );
    let provider = config.provider("guion").ok_or("falta")?;
    let place = slash::SlashPlace {
        cwd: Some(&t.root),
        at_start: true,
        can_compact: true,
        can_store_secret: true,
        can_fork: true,
        can_clear: config.has("freshContext"),
    };
    t.check(
        "menú de /: siempre está elegir modelo",
        !slash::menu(provider, place, "").is_empty(),
    );

    let mut new = t.new_thread()?;
    t.check(
        "hilo nuevo: carpeta sin git trabaja en el proyecto",
        new.workspace == Workspace::Project,
    );
    t.check(
        "hilo nuevo: usa el último modelo",
        new.selection == Selection::new("guion", "guion"),
    );
    new.selection.model = "guion-2".into();
    let message = Message::new(script(&["di hola"]));
    t.server.launch(&new, Some(&message))?;
    let p = t.idle(&new.id)?;
    t.check(
        "crear con mensaje: uno solo, con el modelo elegido",
        said(&p).len() == 1 && str_of(&p.thread["modelSelection"], "model") == "guion-2",
    );
    let bare = t.new_thread()?;
    t.server.launch(&bare, None)?;
    t.check("crear vacío", t.server.thread(&bare.id)?.runs.is_empty());

    // Con git y el proyecto configurado para trabajar aparte.
    git(&t.root, &["init", "-q", "-b", "main"])?;
    git(
        &t.root,
        &[
            "-c",
            "user.name=t4",
            "-c",
            "user.email=t4@example.invalid",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "uno",
        ],
    )?;
    std::fs::write(
        format!("{}/t3.json", t.root),
        r#"{ "defaultThreadEnvMode": "worktree" }"#,
    )?;
    let apart = t.new_thread()?;
    t.check(
        "t3.json pide una copia aparte",
        apart.workspace
            == Workspace::Worktree {
                base: "main".into(),
                from_origin: true,
            },
    );
    t.server
        .launch(&apart, Some(&Message::new(script(&["di aparte"]))))?;
    let p = t.idle(&apart.id)?;
    let tree = str_of(&p.thread, "worktreePath").to_string();
    t.check(
        "crear en una copia aparte",
        !tree.is_empty() && std::path::Path::new(&tree).exists(),
    );

    let home = t.server.browse("~/")?;
    t.check(
        "explorar la carpeta personal",
        home.path.starts_with('/') && !home.entries.is_empty(),
    );
    let parent = std::path::Path::new(&t.root).parent().ok_or("sin padre")?;
    let own = t.root.rsplit('/').next().unwrap_or("");
    let found = t
        .server
        .browse(&format!("{}/{}", parent.display(), &own[..12]))?;
    t.check(
        "explorar filtrando por nombre",
        found.entries == [(own.to_string(), t.root.clone())],
    );
    let missing = t.server.browse("/no/existe/esto/");
    t.refused("explorar una carpeta que no está", missing);
    let again = t.server.add_project(&format!("{}/", t.root), false)?;
    t.check(
        "agregar una carpeta que ya es proyecto devuelve ese",
        again.existed && again.id == str_of(&t.project, "id"),
    );
    let nowhere = t.server.add_project("/no/existe/esto", false);
    t.refused("agregar una carpeta que no está", nowhere);

    Ok(())
}
