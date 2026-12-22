//! Tarjetas para lo que OpenCode no tiene.
//!
//! session-view dibuja como tarjeta nativa un bloque ` ```ui ` dentro del texto del asistente: un
//! esquema de una pieza por línea (`box`, `item`, `kv`, `text`, `chips`…, crate `rune-parts` de
//! OpenCode). Es el único punto de extensión que no pide parchearlo.

use std::fmt::Write;

#[derive(Clone, Copy)]
pub enum Marca {
    Hecho,
    EnCurso,
    Pendiente,
    Riesgo,
}

impl Marca {
    fn as_str(self) -> &'static str {
        match self {
            Self::Hecho => "done",
            Self::EnCurso => "working",
            Self::Pendiente => "quiet",
            Self::Riesgo => "risk",
        }
    }
}

pub struct Tarjeta(String);

impl Tarjeta {
    pub fn nueva(titulo: &str) -> Self {
        Self(format!("```ui\nbox {}\n", linea(titulo)))
    }

    fn pieza(mut self, clase: &str, resto: std::fmt::Arguments) -> Self {
        let _ = writeln!(self.0, "  {clase} {resto}");
        self
    }

    /// Un párrafo por línea no vacía del texto.
    pub fn texto(mut self, s: &str) -> Self {
        for l in s.lines().map(linea).filter(|l| !l.is_empty()) {
            self = self.pieza("text", format_args!("{l}"));
        }
        self
    }

    pub fn item(self, marca: Marca, etiqueta: &str, detalle: Option<&str>) -> Self {
        let etiqueta = linea(etiqueta).replace(" · ", " - ");
        match detalle.map(linea).filter(|d| !d.is_empty()) {
            Some(d) => self.pieza(
                "item",
                format_args!("{{{}}} {etiqueta} · {d}", marca.as_str()),
            ),
            None => self.pieza("item", format_args!("{{{}}} {etiqueta}", marca.as_str())),
        }
    }

    pub fn dato(self, nombre: &str, valor: Option<&str>) -> Self {
        match valor.map(linea).filter(|v| !v.is_empty()) {
            Some(v) => self.pieza(
                "kv",
                format_args!("{}: {v}", linea(nombre).replace(':', "")),
            ),
            None => self,
        }
    }

    pub fn opciones<'a>(self, opciones: impl IntoIterator<Item = &'a str>) -> Self {
        let lista: Vec<_> = opciones
            .into_iter()
            .map(|o| linea(o).replace(',', ""))
            .collect();
        if lista.is_empty() {
            self
        } else {
            self.pieza("chips", format_args!("{}", lista.join(", ")))
        }
    }

    pub fn fin(mut self) -> String {
        self.0.push_str("```");
        self.0
    }
}

/// En una sola línea, sin nada que cierre el bloque o abra un atributo.
fn linea(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace("```", "'''")
        .replace('{', "(")
        .replace('}', ")")
}
