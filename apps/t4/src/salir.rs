//! Cerrar la app sin perder nada: guarda lo que falta, y si algo no se puede guardar, pregunta.

use rune::{El, QuitResponse, Tx};

use crate::app::App;
use crate::borrar::confirmacion;

impl App {
    /// ⌘Q, cerrar la ventana o apagar la computadora.
    pub fn pedir_salir(&mut self, tx: &mut Tx) -> QuitResponse {
        self.pregunta_al_salir = !self.guardar_todo(tx);
        match self.pregunta_al_salir {
            true => QuitResponse::Defer,
            false => self.cerrar_o_cambiar(),
        }
    }

    pub fn responder_salir(&mut self, si: bool, tx: &mut Tx) {
        self.pregunta_al_salir = false;
        if !si {
            self.actualizar.cambio = None;
            self.ir_a_lo_sin_guardar(tx);
        } else if self.cerrar_o_cambiar() == QuitResponse::Quit {
            tx.quit();
        }
    }

    /// Con la pregunta puesta terminó de guardarse: ya no hay nada que preguntar.
    pub fn poll_salir(&mut self, tx: &mut Tx) {
        if self.pregunta_al_salir && self.sin_guardar().next().is_none() {
            self.pregunta_al_salir = false;
            tx.request_quit();
        }
    }

    /// Ya se cierra: espera a que esté en el disco cómo quedó la ventana y lo escrito en los chats.
    pub fn antes_de_salir(&mut self) {
        self.guardar_ya();
        self.corre.soltar_lo_de_aca();
        self.guarda_interfaz = None;
        self.guarda_panel = None;
        self.comp.terminar_de_guardar();
        self.nuevos.terminar_de_guardar();
        self.iconos.terminar_de_guardar();
    }
}

pub fn dialogo(s: &App) -> Option<El> {
    if !s.pregunta_al_salir {
        return None;
    }
    let faltan: Vec<_> = s.sin_guardar().collect();
    let titulo = match &faltan[..] {
        [a] => format!("Quit without saving \"{}\"?", a.nombre()),
        todos => format!("Quit without saving {} files?", todos.len()),
    };
    let por = match faltan.first()? {
        a if a.choca => "It changed on disk while you were editing.",
        a => a.por.as_deref().unwrap_or("The server is not answering."),
    };
    let de_quien = match &faltan[..] {
        [_] => String::new(),
        todos => format!("{}: ", todos[0].nombre()),
    };
    Some(confirmacion(
        ["salir-velo", "salir-dialogo", "salir-no", "salir-si"],
        titulo,
        format!("{de_quien}{por}\nIf you quit now, what you wrote is lost."),
        App::responder_salir,
        s.tema(),
    ))
}
