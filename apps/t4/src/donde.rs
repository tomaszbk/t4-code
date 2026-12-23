//! Cuánto tiene cada computadora, para decidir en cuál corre el agente de un hilo nuevo. La regla
//! está en [`t3_actions::place`].

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use t3_actions::{Machine, Server};
use t3_state::sidebar::Connection;

use crate::app::App;

/// Cada cuánto se vuelve a preguntar: pudo entrar otra cuenta.
const CADA: f64 = 10.0 * 60.0;

type Llega = (Arc<str>, Option<Machine>);

pub struct Donde {
    preguntado: HashMap<Arc<str>, f64>,
    andando: HashSet<Arc<str>>,
    buzon: (Sender<Llega>, Receiver<Llega>),
}

impl Default for Donde {
    fn default() -> Self {
        Self {
            preguntado: HashMap::new(),
            andando: HashSet::new(),
            buzon: channel(),
        }
    }
}

impl App {
    pub fn poll_donde(&mut self) {
        let mut todas = self.comp.maquinas.clone();
        while let Ok((id, m)) = self.donde.buzon.1.try_recv() {
            self.donde.andando.remove(&id);
            // Sin respuesta queda lo que se sabía.
            if let Some(m) = m {
                todas.insert(id, m);
            }
        }
        todas.retain(|id, _| self.servidores.iter().any(|(s, _)| s == id));
        let lado = self.barra.lado.clone();
        let conectadas = lado.environments.iter();
        let conectadas: HashSet<_> = conectadas
            .filter(|e| e.link == Connection::Online)
            .map(|e| &e.id)
            .collect();
        for (id, m) in &mut todas {
            m.online = conectadas.contains(id);
            // El nombre que se le puso en la app también vale.
            m.names.truncate(1);
            m.names.push(self.nombre_de_equipo(id).to_owned());
        }
        self.comp.poner_maquinas(todas);
        // Con una sola no hay nada que elegir.
        if self.servidores.len() < 2 {
            return;
        }
        for id in conectadas {
            let antes = self.donde.preguntado.get(id);
            if self.donde.andando.contains(id) || antes.is_some_and(|a| self.reloj - a < CADA) {
                continue;
            }
            let Some(link) = self.enlaces.get(id).cloned() else {
                continue;
            };
            let (de, sale, avisar) = (id.clone(), self.donde.buzon.0.clone(), self.avisador());
            let va = std::thread::Builder::new()
                .name("t4-donde".into())
                .spawn(move || {
                    let _ = sale.send((de, Server::new(link).machine().ok()));
                    avisar();
                });
            self.donde.preguntado.insert(id.clone(), self.reloj);
            if va.is_ok() {
                self.donde.andando.insert(id.clone());
            }
        }
    }
}

#[cfg(test)]
mod pruebas {
    use t3_state::Link;

    use super::*;
    use crate::almacen::Almacen;

    #[test]
    #[ignore = "necesita un servidor de prueba"]
    fn recursos_en_vivo() {
        let casa = crate::pruebas::con_servidor::casa();
        let sesion = Almacen::en(casa).unwrap().servidores().unwrap()[0].sesion();
        assert!(!sesion.base().contains("3773"));
        let m = Server::new(Link::open(sesion).unwrap()).machine().unwrap();
        assert!(m.online && !m.names[0].is_empty());
        assert!(m.power() > 0.0, "{m:?}");
    }
}
