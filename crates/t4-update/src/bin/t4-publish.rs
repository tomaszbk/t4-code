//! Para `tools/publicar.sh`: la llave pública que lleva la app, y sumar una versión a la carpeta.
//!
//!   t4-publish key LLAVE
//!   t4-publish T4.app CARPETA LLAVE [T4.apk]     (qué cambió, por la entrada, una cosa por renglón)

use std::path::Path;
use std::process::ExitCode;

use t4_update::{public_key, publish, signing_key};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        ["key", key] => signing_key(Path::new(key)).map(|k| println!("{}", public_key(&k))),
        [app, folder, key, ref apk @ ..] if apk.len() < 2 => {
            signing_key(Path::new(key)).and_then(|key| {
                let notes: Result<Vec<String>, _> = std::io::stdin().lines().collect();
                let notes = notes.map_err(|e| e.to_string())?;
                let r = publish(
                    Path::new(app),
                    apk.first().map(Path::new),
                    Path::new(folder),
                    &key,
                    notes,
                )?;
                println!("{}", r.version);
                Ok(())
            })
        }
        _ => Err("usage: t4-publish key KEY | t4-publish T4.app FOLDER KEY [T4.apk]".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("t4-publish: {e}");
            ExitCode::FAILURE
        }
    }
}
