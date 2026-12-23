//! Lo que se nombra en un mensaje se ve como una ficha con su nombre, y se manda y se guarda como el
//! texto que entiende el agente. El id de cada ficha es ese texto.

use rune::{Mark, MarkRange, TextEdit};
use t3_actions::mentions::{Named, named};

/// El lápiz que cierra una cita: tocarla la edita. Es una letra de `fuentes/lapiz.ttf`.
pub const LAPIZ: char = '\u{e3a1}';

/// Lo que se lee en la ficha.
fn dice(que: &Named) -> String {
    let mut dice = que.label().to_owned();
    if let Named::Quote { .. } = que {
        dice.push(LAPIZ);
    }
    dice
}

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
    let (mut se_lee, mut desde, mut marcas) = (String::new(), 0, Vec::new());
    for (r, que) in nombrado {
        se_lee.push_str(&texto[desde..r.start]);
        desde = r.end;
        let start = se_lee.len();
        se_lee.push_str(&dice(&que));
        let (end, mark) = (se_lee.len(), Mark::Pill(texto[r].to_owned()));
        marcas.push(MarkRange { start, end, mark });
    }
    se_lee.push_str(&texto[desde..]);
    t.replace_text(se_lee);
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
    let nombrado = named(texto);
    if !nombrado.is_empty() {
        preparar(t);
    }
    let mut desde = 0;
    for (r, que) in nombrado {
        t.insert(&texto[desde..r.start]);
        t.insert_pill(&texto[r.clone()], &dice(&que));
        desde = r.end;
    }
    t.insert(&texto[desde..]);
}

/// Lo mismo donde está el cursor, separado de lo que haya al lado.
pub fn pegar_suelto(t: &mut TextEdit, texto: &str) {
    let (a, b) = (t.anchor.min(t.focus), t.anchor.max(t.focus));
    let texto = crate::dictado::separado(&t.text[..a], texto, &t.text[b..]);
    pegar(t, &texto);
}

/// Saca las fichas de lo que ya no va, con el espacio que las sigue. El cursor queda donde estaba.
pub fn sacar(t: &mut TextEdit, cual: impl Fn(&Named) -> bool) {
    let suyas = t
        .pills()
        .filter(|(_, id)| que_es(id).is_some_and(|q| cual(&q)));
    let suyas: Vec<_> = suyas.map(|(r, _)| r).collect();
    for r in suyas.into_iter().rev() {
        let fin = r.end + usize::from(t.text[r.end..].starts_with(' '));
        let donde = match t.focus {
            f if f >= fin => f - (fin - r.start),
            f => f.min(r.start),
        };
        (t.anchor, t.focus) = (r.start, fin);
        t.insert("");
        t.set_caret(donde);
    }
}

/// Qué número de ficha es la que está en `donde`, entre las que son iguales.
pub fn cual(t: &TextEdit, id: &str, donde: usize) -> usize {
    let iguales = t.pills().filter(|(_, este)| *este == id);
    let hasta_ahi = iguales.filter(|(r, _)| r.start <= donde).count();
    hasta_ahi.saturating_sub(1)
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
        // Sacar las de una cosa deja las otras y el cursor donde estaba.
        poner(&mut t, "uno [a](./a) dos [b](./b) [a](./a) tres");
        assert_eq!(&*t.text, "uno a dos b a tres");
        t.set_caret("uno a dos b".len());
        sacar(&mut t, |q| *q == Named::File("a".into()));
        assert_eq!(entero(&t), "uno dos [b](./b) tres");
        assert_eq!(t.focus, "uno dos b".len());
    }
}
