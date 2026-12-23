//! Los ajustes que guarda cada servidor, en la ventana de Settings.

use rune::{El, Tx, col, icon, row, text};
use serde_json::Value;

use crate::ajustes::{Lista, Pagina};
use crate::ajustes_servidor::{Control, FILAS, Fila};
use crate::ajustes_ver::{
    ANCHO_AVISOS, Medidas, Opcion, desplegable, elegible, fila, llave, seccion,
};
use crate::app::App;
use crate::iconos as i;
use crate::tema::{Tema, sm};

const SERVIDOR: &str = "ajuste-servidor";

/// Ancla, nombre, ancho y opciones de una lista.
type Abierta = (&'static str, &'static str, f32, Vec<Opcion>);

pub fn servidores(s: &App) -> Abierta {
    let actual = s.servidor_de_ajustes().map(|a| a.0);
    let una = |(id, nombre): &(std::sync::Arc<str>, String)| {
        let elegida = actual.as_ref() == Some(id);
        let id = id.clone();
        Opcion {
            dice: nombre.clone(),
            elegida,
            elegir: Box::new(move |s, _| s.elegir_servidor_de_ajustes(id.clone())),
        }
    };
    let todos = s.servidores.iter().map(una).collect();
    (SERVIDOR, "Environment", ANCHO_AVISOS, todos)
}

pub fn opciones(s: &App, n: usize) -> Option<Abierta> {
    let f = &FILAS[n];
    let (id, _) = s.servidor_de_ajustes()?;
    let config = s.comp.config(&id)?;
    let actual = s.valor_del_servidor(&id, f, &config.settings);
    let una = |(valor, dice): (Value, String)| {
        let id = id.clone();
        Opcion {
            dice,
            elegida: f.es(&valor, &actual),
            elegir: Box::new(move |s, _| s.ajustar_servidor(id.clone(), f.campo, valor.clone())),
        }
    };
    let todas = f.opciones(&config).into_iter().map(una).collect();
    Some((f.clave, f.titulo, ANCHO_AVISOS, todas))
}

/// De quién son los ajustes, y los de esa página.
pub fn secciones(s: &App, pagina: Pagina, m: &Medidas, t: &Tema) -> Vec<El> {
    let c = &t.c;
    let nota = |dice: &str, color| {
        text(dice.to_owned())
            .font(sm(400.0))
            .color(color)
            .wrap()
            .w_full()
            .px(16.0)
    };
    let Some((id, nombre)) = s.servidor_de_ajustes() else {
        let dice = "Connect an environment to change its settings.";
        return vec![nota(dice, c.muted_foreground)];
    };
    let mut todo = Vec::new();
    // Con uno solo no hay nada que elegir.
    if s.servidores.len() > 1 {
        // `SettingsScopeSentence`: un renglón, no una sección.
        let cual = elegible(
            row(),
            SERVIDOR,
            "Environment",
            nombre,
            Lista::Servidor,
            s,
            t,
        )
        .max_w(240.0)
        .h(24.0)
        .px(8.0)
        .child(icon(&i::EQUIPO, 14.0).color(c.muted_foreground))
        .child(
            text(nombre.to_owned())
                .font(sm(400.0))
                .color(c.foreground)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
        .child(icon(&i::ABAJO, 12.0).color(c.muted_foreground));
        todo.push(
            row()
                .w_full()
                .px(16.0)
                .gap(6.0)
                .center_y()
                .child(
                    text("Applying settings on")
                        .font(sm(400.0))
                        .color(c.muted_foreground)
                        .shrink_by(0.0),
                )
                .child(cual),
        );
    }
    if let Some(por) = &s.ajustes.servidor.falla {
        todo.push(col().w_full().child(nota(por, c.error_foreground)));
    }
    let config = s.comp.config(&id).filter(|_| s.conectado(&id));
    let Some(config) = config else {
        let dice = "This environment is not connected.";
        todo.push(nota(dice, c.muted_foreground));
        return todo;
    };
    if pagina == Pagina::Providers {
        todo.extend(crate::proveedores_ver::seccion(s, &config, m, t));
    }
    let ajustes = &config.settings;
    let suyas = FILAS.iter().enumerate();
    let suyas = suyas.filter(|(_, f)| f.pagina == pagina && f.se_muestra(ajustes));
    let una = |(n, f): (usize, &'static Fila)| {
        let valor = s.valor_del_servidor(&id, f, ajustes);
        let id = id.clone();
        let control = match f.control {
            Control::Perilla => {
                let si = valor == Value::Bool(true);
                let cambiar = move |s: &mut App, _: &mut Tx| {
                    s.ajustar_servidor(id.clone(), f.campo, Value::Bool(!si));
                };
                llave(f.clave, f.titulo, si, false, cambiar, t)
            }
            _ => desplegable(
                f.clave,
                f.titulo,
                &f.dice(&valor, &config),
                Lista::Fila(n),
                ANCHO_AVISOS,
                s,
                t,
            ),
        };
        (f.grupo, fila(f.titulo, f.detalle, Some(control), m, t))
    };
    let mut grupos: Vec<(&'static str, Vec<El>)> = Vec::new();
    for (grupo, fila) in suyas.map(una) {
        match grupos.last_mut().filter(|g| g.0 == grupo) {
            Some(g) => g.1.push(fila),
            None => grupos.push((grupo, vec![fila])),
        }
    }
    todo.extend(
        grupos
            .into_iter()
            .map(|(dice, filas)| seccion(dice, filas, t)),
    );
    todo
}
