//! Lo que se nombra en un mensaje se ve como una ficha con su nombre, y se manda y se guarda como el
//! texto que entiende el agente. El id de cada ficha es ese texto.

use rune::{Mark, MarkRange, TextEdit};
use t3_actions::mentions::{Named, named, plain};

/// Con fichas, pero sin negritas, listas ni nada más de un editor con formato.
fn preparar(t: &mut TextEdit) {
    if !t.is_rich() {
        *t = std::mem::take(t).rich().allow_marks([]).allow_blocks([]);
    }
}

/// Lo escrito, como lo lee el agente.
pub fn entero(t: &TextEdit) -> String {
    let (mut todo, mut desde) = (String::new(), 0);
    for (r, id) in t.pills() {
        todo.push_str(&t.text[desde..r.start]);
        todo.push_str(id);
        desde = r.end;
    }
    todo + &t.text[desde..]
}

/// Lo contrario: reemplaza lo escrito sin quitar el foco.
pub fn poner(t: &mut TextEdit, texto: &str) {
    let nombrado = named(texto);
    if nombrado.is_empty() {
        return t.replace_text(texto);
    }
    preparar(t);
    let (mut corrido, mut marcas) = (0, Vec::new());
    for (r, que) in nombrado {
        let start = r.start - corrido;
        let end = start + que.label().len();
        corrido += r.len() - que.label().len();
        let mark = Mark::Pill(texto[r].to_owned());
        marcas.push(MarkRange { start, end, mark });
    }
    t.replace_text(plain(texto));
    t.set_marks(marcas);
}

/// Reemplaza un tramo por una ficha y un espacio.
pub fn meter(t: &mut TextEdit, r: std::ops::Range<usize>, id: String, nombre: &str) {
    preparar(t);
    t.replace_with_pill(r, id, nombre);
    t.insert(" ");
}

/// Pega un texto que nombra cosas, por ejemplo copiado de otro mensaje.
pub fn pegar(t: &mut TextEdit, texto: &str) {
    preparar(t);
    let mut desde = 0;
    for (r, que) in named(texto) {
        t.insert(&texto[desde..r.start]);
        t.insert_pill(&texto[r.clone()], que.label());
        desde = r.end;
    }
    t.insert(&texto[desde..]);
}

/// Hasta dónde llega lo ya elegido antes del cursor.
pub fn piso(t: &TextEdit) -> usize {
    let antes = t.pills().map(|(r, _)| r.end).filter(|e| *e <= t.focus);
    antes.max().unwrap_or(0)
}

/// Lo que nombra una ficha. `None`: una skill.
pub fn que_es(id: &str) -> Option<Named> {
    Named::read(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_ve_el_nombre_y_se_manda_el_texto() {
        let crudo = "Mirá [a.rs](src/a.rs) y model:codex/gpt-5.5, dale";
        let mut t = TextEdit::new("");
        poner(&mut t, crudo);
        assert_eq!(t.text, "Mirá a.rs y gpt-5.5, dale");
        assert_eq!(entero(&t), crudo);
        t.set_caret(t.text.len());
        meter(&mut t, 0..0, "$review".into(), "Review");
        assert_eq!(entero(&t), format!("$review {crudo}"));
        // Borrar una ficha la borra entera, y vaciar deja un campo como nuevo.
        t.set_caret("Review".len());
        assert_eq!(piso(&t), "Review".len());
        poner(&mut t, "nada");
        assert_eq!((entero(&t).as_str(), t.pills().count()), ("nada", 0));
        pegar(&mut t, " [b](./b)");
        assert_eq!((entero(&t).as_str(), &*t.text), ("nada [b](./b)", "nada b"));
    }
}
