//! Prueba cada acción contra servidores de prueba propios y comprueba el efecto **en el servidor**.
//!
//! ```sh
//! cargo run -p t3-actions --example en-vivo -- [grupo…]     # sin nada, todos a la vez
//! ```
//!
//! Necesita dos servidores (`T4_A` y `T4_B`, puertos; 3907 y 3908 si faltan) preparados con
//! `tools/test-server` y emparejados: el token de cada uno en `.local/token-<puerto>`. Usan el agente
//! con guion, que no gasta modelo. No correrlo contra el servidor de verdad: crea hilos y vínculos.

mod corte;
mod equipos;
mod hilos;
mod lista;
mod mensajes;
mod pedidos;
#[path = "../../../../probes/t4-probe/src/proxy.rs"]
mod proxy;
mod stage;

use std::process::ExitCode;
use std::time::Instant;

use stage::{Outcome, Stage};

type Group = (&'static str, fn(&mut Stage) -> Outcome);

const GROUPS: [Group; 10] = [
    ("mensajes", mensajes::turns),
    ("fondo", mensajes::background),
    ("cola", mensajes::queue),
    ("adjuntos", mensajes::attachments),
    ("hilos", hilos::run),
    ("lista", lista::run),
    ("pedidos", pedidos::asks),
    ("tarjetas", pedidos::cards),
    ("corte", corte::run),
    ("equipos", equipos::run),
];

fn main() -> ExitCode {
    let wanted: Vec<String> = std::env::args().skip(1).collect();
    let started = Instant::now();
    let failed: usize = std::thread::scope(|scope| {
        let running: Vec<_> = GROUPS
            .iter()
            .filter(|(name, _)| wanted.is_empty() || wanted.iter().any(|one| one == name))
            .map(|&(name, group)| {
                scope.spawn(move || {
                    let mut stage = match Stage::new(name) {
                        Ok(stage) => stage,
                        Err(error) => {
                            println!("FALLA {name}: no se pudo preparar: {error}");
                            return 1;
                        }
                    };
                    if let Err(error) = group(&mut stage) {
                        stage.fail(&format!("se detuvo: {error}"));
                    }
                    stage.failed
                })
            })
            .collect();
        running.into_iter().map(|one| one.join().unwrap_or(1)).sum()
    });
    println!(
        "{failed} fallas en {:.1} s",
        started.elapsed().as_secs_f64()
    );
    if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
