//! Elegir un tramo de una respuesta y citarlo en el mensaje, con un comentario si se quiere. La cita es
//! una ficha adentro de lo escrito: viaja con el texto, y así se guarda y se manda. También, que un doble
//! clic tome un nombre entero. Se dibuja en `citar_ver.rs`.
//!
//! Comportamiento de T3 Code (MIT): `apps/web/src/components/chat/{AssistantSelectionToolbar,
//! AssistantCitationCommentEditor}.tsx` y `apps/web/src/lib/assistantTextSelection.ts`.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use rune::{
    ElementInfo, Live, PointerPress, SelectionChange, TextEdit, TextMark, TextSelection, Tx,
};
use t3_actions::mentions::Named;
use t3_state::Citation;
use t3_state::projection::VisibleItem;
use t3_state::sidebar::ThreadKey;

use crate::app::App;
use crate::compositor::{ESCRIBIR, Estado, Traba};
use crate::fichas;

/// El campo del comentario.
pub const COMENTAR: &str = "cita-comentario";

pub const MUY_LARGA: &str = "Selection is too long to cite";

/// Un texto dibujado, por su lugar en la ventana, y qué parte.
type Tramo = (String, Range<usize>);

#[derive(Default)]
pub struct Citar {
    /// Lo que tomó un doble clic, hasta que se suelta.
    doble: Option<Tramo>,
    pub elegido: Option<Elegido>,
    pub comentario: Option<Comentario>,
    /// Se elige con el dedo.
    pub dedo: Cell<bool>,
    /// Dónde se dibujó por última vez lo elegido.
    pub donde: Cell<[f32; 4]>,
    /// El puntero, la última vez que se movió sobre el hilo.
    pub puntero: Cell<Option<[f32; 2]>>,
    /// Cuánto se bajó la hoja con el dedo.
    pub hoja: Hoja,
}

/// La hoja de un celular, corrida de su lugar.
pub struct Hoja(pub Live<[f32; 2]>);

impl Default for Hoja {
    fn default() -> Self {
        Self(Live::new([0.0; 2]))
    }
}

/// Lo que quedó elegido en el hilo.
pub struct Elegido {
    pub key: ThreadKey,
    /// Es de una sola respuesta: se puede citar.
    pub cita: Option<Citation>,
    marcas: Vec<TextMark>,
    /// Se eligió de abajo hacia arriba.
    pub al_reves: bool,
    /// Se arrastró, y no fue de un doble clic.
    pub arrastrado: bool,
}

/// De dónde cuelga el comentario.
#[derive(Clone, Copy)]
pub enum Ancla {
    /// Se tocó Cite ahí: Save queda bajo el puntero.
    Puntero([f32; 2]),
    /// El renglón elegido, sin puntero de por medio.
    Renglon([f32; 4]),
    /// La ficha del mensaje.
    Ficha([f32; 2]),
}

/// El comentario de una cita que ya está en el mensaje.
pub struct Comentario {
    pub key: ThreadKey,
    pub cita: Citation,
    pub texto: TextEdit,
    pub marcas: Vec<TextMark>,
    pub donde: Ancla,
    /// Se abrió con el dedo: es una hoja que sale de abajo, sin teclado hasta tocar el campo.
    pub hoja: bool,
    /// Cuál es, si el mensaje la tiene repetida.
    cual: usize,
    /// La cita es de recién: cancelar la saca. Y si se le puso un espacio adelante, que también se va.
    nueva: Option<bool>,
    /// Se está preguntando si se tira lo escrito.
    pub tirar: bool,
}

/// Los signos invisibles que rodean al código entre comillas en un texto dibujado.
const ENTRA: &str = "\u{202f}\u{202f}\u{2066}";
const SALE: &str = "\u{2069}\u{202f}\u{202f}";

fn limpio(dibujado: &str) -> String {
    let invisible = |c: &char| !matches!(c, '\u{202f}' | '\u{2066}'..='\u{2069}');
    dibujado.chars().filter(invisible).collect()
}

/// Lo que tendría que tomar un doble clic que tomó `r`: el código entre comillas entero, y en
/// cualquier otro lado las palabras unidas por guiones. `None`: ya está bien.
fn entero(texto: &str, r: &Range<usize>) -> Option<Range<usize>> {
    let (antes, elegido, despues) = (
        texto.get(..r.start)?,
        texto.get(r.clone())?,
        &texto[r.end..],
    );
    if elegido.trim().is_empty() {
        return None;
    }
    let desde = antes.rfind(ENTRA).map(|i| i + ENTRA.len());
    let desde = desde.filter(|i| !antes[*i..].contains(SALE));
    let hasta = despues.find(SALE).map(|i| r.end + i);
    let hasta = hasta.filter(|i| !texto[r.end..*i].contains(ENTRA));
    let todo = match desde.zip(hasta) {
        Some((desde, hasta)) => desde..hasta,
        None => {
            // De a tramos: una palabra, sus guiones, la que sigue.
            let letra = |c: char| c.is_alphanumeric() || c == '_';
            if !elegido.chars().all(|c| letra(c) || c == '-') {
                return None;
            }
            let (mut hasta, mut toca) = (r.end, elegido.ends_with('-'));
            loop {
                let resto = &texto[hasta..];
                let sigue = |c: char| if toca { letra(c) } else { c == '-' };
                match resto.len() - resto.trim_start_matches(sigue).len() {
                    0 => break,
                    n => hasta += n,
                }
                toca = !toca;
            }
            let (mut desde, mut toca) = (r.start, elegido.starts_with('-'));
            loop {
                let sigue = |c: char| if toca { letra(c) } else { c == '-' };
                match texto[..desde].trim_end_matches(sigue).len() {
                    n if n == desde => break,
                    n => desde = n,
                }
                toca = !toca;
            }
            // El guion que cierra la palabra no es parte del nombre.
            let cola = hasta - desde - texto[desde..hasta].trim_end_matches('-').len();
            desde..(hasta - cola).max(r.end)
        }
    };
    (todo != *r).then_some(todo)
}

/// El ítem del que es una fila del hilo: `t-ID-0`.
fn item_de(ruta: &str) -> Option<&str> {
    let fila = ruta.split('/').find_map(|p| p.strip_prefix("t-"))?;
    let (id, parte) = fila.rsplit_once('-')?;
    let numero = parte.bytes().all(|b| b.is_ascii_digit());
    numero.then(|| id.split('#').next().unwrap_or(id))
}

/// Rune toma la palabra más cercana aunque se toque al costado del renglón. Si una letra antes y una
/// después se cae en el mismo lugar, ahí no había nada.
fn al_costado(ruta: &str, x: f32, y: f32, tx: &mut Tx) {
    const UNA_LETRA: f32 = 16.0;
    let antes = Rc::new(Cell::new(None));
    let despues = antes.clone();
    tx.text_offset_at(ruta, x - UNA_LETRA, y, move |_: &mut App, i, _| {
        antes.set(i);
    });
    tx.text_offset_at(ruta, x + UNA_LETRA, y, move |s: &mut App, i, tx| {
        if i.is_some() && i == despues.get() {
            s.citar.doble = None;
            tx.clear_text_selection();
        }
    });
}

/// Cambió lo elegido en el hilo.
pub fn eligio(s: &mut App, cambio: &SelectionChange, tx: &mut Tx) {
    s.citar.elegido = None;
    let antes = s.citar.doble.take();
    let Some(sel) = cambio.selection().filter(|sel| !sel.text().is_empty()) else {
        return;
    };
    let suyos = || sel.texts().iter().filter(|t| t.is_selected());
    let tramos: Vec<Tramo> = suyos().map(|t| (t.path().to_owned(), t.range())).collect();
    // Lo que apareció de golpe y no cambió hasta soltar es de un doble clic.
    let doble = match &tramos[..] {
        [uno] if cambio.started() || antes.as_ref() == Some(uno) => Some(uno.clone()),
        _ => None,
    };
    // Un doble clic donde no hay letras no toma nada, como en un navegador.
    if let Some((ruta, _)) = &doble
        && cambio.started()
    {
        if limpio(sel.text()).trim().is_empty() {
            return tx.clear_text_selection();
        }
        if let Some([x, y]) = s.citar.puntero.get().filter(|_| !s.citar.dedo.get()) {
            al_costado(ruta, x, y, tx);
        }
    }
    if cambio.dragging() {
        s.citar.doble = doble;
        return;
    }
    let marcas = suyos().map(rune::SelectedText::mark).collect();
    let al_reves = sel.backward();
    tx.read_elements(move |s: &mut App, todos, tx| {
        let texto = |ruta: &str| todos.iter().find(|e| e.path == ruta)?.text.as_deref();
        let mut arrastrado = true;
        if let Some((ruta, r)) = doble {
            if let Some(r) = texto(&ruta).and_then(|t| entero(t, &r)) {
                // Vuelve a avisar, ya con todo elegido.
                s.citar.doble = Some((ruta.clone(), r.clone()));
                return tx.select_text(ruta, r);
            }
            arrastrado = false;
        } else if let [(ruta, r)] = &tramos[..] {
            // Un triple clic toma el texto entero.
            arrastrado = texto(ruta).is_none_or(|t| *r != (0..t.len()));
        }
        let Some(key) = s.activo.clone() else {
            return;
        };
        // Con el mensaje listo para escribir, las manijas del celular son las de ese campo.
        if s.citar.dedo.get() {
            tx.blur();
        }
        s.citar.elegido = Some(Elegido {
            cita: s.citable(&key, &tramos, todos),
            key,
            marcas,
            al_reves,
            arrastrado,
        });
    });
}

impl App {
    /// La respuesta a la que pertenecen todos esos textos.
    fn respuesta_de<'a>(
        &self,
        mut rutas: impl Iterator<Item = &'a str>,
    ) -> Option<(&'a str, &VisibleItem)> {
        let id = item_de(rutas.next()?)?;
        if !rutas.all(|r| item_de(r) == Some(id)) {
            return None;
        }
        let v = self.item(&self.activo.as_ref()?.thread, id)?;
        (v.item["type"] == "assistant_message").then_some((id, v))
    }

    pub fn es_de_una_respuesta(&self, sel: &TextSelection) -> bool {
        let suyos = sel.texts().iter().filter(|t| t.is_selected());
        self.respuesta_de(suyos.map(|t| t.path())).is_some()
    }

    /// Lo elegido, si es de una sola respuesta.
    fn citable(
        &self,
        key: &ThreadKey,
        tramos: &[Tramo],
        todos: &[ElementInfo],
    ) -> Option<Citation> {
        let (primero, ultimo) = (tramos.first()?, tramos.last()?);
        let (id, v) = self.respuesta_de(tramos.iter().map(|t| &*t.0))?;
        let (mut todo, mut desde, mut hasta) = (String::new(), None, None);
        for e in todos.iter().filter(|e| item_de(&e.path) == Some(id)) {
            let Some(texto) = e.text.as_deref().filter(|t| !t.is_empty()) else {
                continue;
            };
            if !todo.is_empty() {
                todo.push('\n');
            }
            let hasta_ahi = |i: usize| texto.get(..i).map(|t| todo.len() + limpio(t).len());
            if e.path == primero.0 {
                desde = hasta_ahi(primero.1.start);
            }
            if e.path == ultimo.0 {
                hasta = hasta_ahi(ultimo.1.end);
            }
            todo.push_str(&limpio(texto));
        }
        let donde = [
            &*key.environment,
            &*v.source_thread_id,
            v.item["messageId"].as_str()?,
        ];
        Citation::select(donde, &todo, desde?..hasta?)
    }

    pub fn copiar_elegido(&mut self, tx: &mut Tx) {
        if let Some(texto) = tx.text_selection().map(|sel| sel.text().to_owned()) {
            tx.copy(texto);
        }
        if self.citar.dedo.get() {
            tx.clear_text_selection();
        }
    }

    /// Lo elegido pasa a ser una ficha en el mensaje, y se puede comentar. En un celular se sigue
    /// escribiendo, y el comentario se abre tocando la ficha.
    pub fn citar(&mut self, tx: &mut Tx) {
        let Some(Elegido {
            key,
            cita: Some(cita),
            marcas,
            ..
        }) = self.citar.elegido.take()
        else {
            return;
        };
        if cita.is_too_long() {
            self.escrito_mut().error = Some(MUY_LARGA.into());
            return;
        }
        let puede = self.activo.as_ref() == Some(&key)
            && self.pregunta().is_none()
            && self.comp.traba(&key) != Some(Traba::SoloLectura);
        if !puede {
            self.escrito_mut().error = Some(
                "The composer is not ready. Try citing after the connection or pending input is \
                 resolved."
                    .into(),
            );
            return;
        }
        let e = self.escrito_mut();
        e.error = None;
        let separada = e.poner_cita(&cita);
        let cual = fichas::cual(&e.texto, &cita.link(), e.texto.focus);
        self.comp.cambio();
        self.comp.guardar();
        tx.clear_text_selection();
        if self.citar.dedo.get() {
            return tx.focus(ESCRIBIR, false);
        }
        let donde = match tx.press_point() {
            Some(p) if !p.touch() => Ancla::Puntero([p.window_x, p.window_y]),
            _ => Ancla::Renglon(self.citar.donde.get()),
        };
        self.comentar(key, cita, marcas, donde, tx);
        if let Some(c) = &mut self.citar.comentario {
            (c.nueva, c.cual) = (Some(separada), cual);
        }
    }

    fn comentar(
        &mut self,
        key: ThreadKey,
        cita: Citation,
        marcas: Vec<TextMark>,
        donde: Ancla,
        tx: &mut Tx,
    ) {
        let hoja = self.citar.dedo.get();
        self.citar.hoja.0.snap([0.0; 2]);
        let mut texto = TextEdit::default();
        texto.replace_text(cita.comment.as_deref().unwrap_or_default());
        self.citar.comentario = Some(Comentario {
            key,
            cita,
            texto,
            marcas,
            donde,
            hoja,
            cual: 0,
            nueva: None,
            tirar: false,
        });
        match hoja {
            true => tx.blur(),
            false => tx.focus(COMENTAR, false),
        }
    }

    /// Tocar la ficha de una cita abre su comentario.
    pub fn comentar_ficha(&mut self, id: &str, en: PointerPress, tx: &mut Tx) -> bool {
        let (Some(Named::Quote { citation, .. }), Some(key)) =
            (fichas::que_es(id), self.activo.clone())
        else {
            return false;
        };
        self.comentar(key, *citation, Vec::new(), Ancla::Ficha([en.x, en.y]), tx);
        tx.text_offset_at(ESCRIBIR, en.x, en.y, |s: &mut App, donde, _| {
            let link = s.citar.comentario.as_ref().map(|c| c.cita.link());
            if let Some((link, donde)) = link.zip(donde) {
                let cual = fichas::cual(&s.escrito().texto, &link, donde);
                if let Some(c) = &mut s.citar.comentario {
                    c.cual = cual;
                }
            }
        });
        true
    }

    /// Cierra el comentario y guarda lo escrito.
    pub fn guardar_comentario(&mut self, tx: &mut Tx) {
        let Some(c) = self.citar.comentario.take() else {
            return;
        };
        let nueva = c.cita.clone().commented(&c.texto.text);
        if nueva != c.cita {
            self.cambiar_cita(&c, &nueva.link(), false);
        }
        if !c.hoja {
            tx.focus(ESCRIBIR, false);
        }
    }

    /// Cierra la hoja y saca la cita del mensaje.
    pub fn sacar_cita(&mut self) {
        if let Some(c) = self.citar.comentario.take() {
            self.cambiar_cita(&c, "", false);
        }
    }

    /// Cierra la hoja y va a la respuesta citada.
    pub fn ir_a_lo_citado(&mut self, tx: &mut Tx) {
        let Some(cita) = self.citar.comentario.as_ref().map(|c| c.cita.clone()) else {
            return;
        };
        self.guardar_comentario(tx);
        let key = ThreadKey {
            environment: cita.environment.as_str().into(),
            thread: cita.thread.as_str().into(),
        };
        if self.activo.as_ref() != Some(&key) {
            self.abrir(&key, tx);
        }
        self.va_a = Some((key, cita.message));
        self.poll_cita(tx);
    }

    pub fn copiar_lo_citado(&mut self, tx: &mut Tx) {
        if let Some(c) = &self.citar.comentario {
            tx.copy(c.cita.text.clone());
            tx.haptic(rune::Haptic::Selection);
        }
    }

    /// Cierra el comentario sin guardar. Si se escribió algo, primero lo pregunta.
    pub fn cancelar_comentario(&mut self, tx: &mut Tx) {
        let Some(c) = &mut self.citar.comentario else {
            return;
        };
        let antes = c.cita.comment.as_deref().unwrap_or_default();
        if !c.tirar && c.texto.text.trim() != antes.trim() {
            c.tirar = true;
            return tx.focus(COMENTAR, false);
        }
        if let Some(c) = self.citar.comentario.take()
            && let Some(separada) = c.nueva
        {
            self.cambiar_cita(&c, "", separada);
        }
        tx.focus(ESCRIBIR, false);
    }

    pub fn seguir_comentando(&mut self, tx: &mut Tx) {
        if let Some(c) = &mut self.citar.comentario {
            c.tirar = false;
        }
        tx.focus(COMENTAR, false);
    }

    /// Sin nada en su lugar se va también el espacio que la sigue, y el de adelante si `separada`.
    fn cambiar_cita(&mut self, c: &Comentario, por: &str, separada: bool) {
        let Some(e) = self.comp.hilos.get_mut(&c.key) else {
            return;
        };
        let mut todo = fichas::entero(&e.texto);
        let link = c.cita.link();
        let Some((desde, _)) = todo.match_indices(&link).nth(c.cual) else {
            return;
        };
        let mut r = desde..desde + link.len();
        if por.is_empty() {
            r.end += usize::from(todo[r.end..].starts_with(' '));
            r.start -= usize::from(separada && todo[..r.start].ends_with(' '));
        }
        todo.replace_range(r, por);
        fichas::poner(&mut e.texto, &todo);
        self.comp.cambio();
        self.comp.guardar();
    }

    pub fn mandar_con_cita(&mut self, tx: &mut Tx) {
        self.guardar_comentario(tx);
        self.accion_principal(false, true, tx);
    }
}

impl Estado {
    /// En el cursor, separada de lo que haya al lado. Devuelve si le puso un espacio adelante.
    fn poner_cita(&mut self, cita: &Citation) -> bool {
        let t = &mut self.texto;
        t.set_caret(t.focus);
        let pegada = t.text[..t.focus].ends_with(|c: char| !c.is_whitespace());
        let antes = if pegada { " " } else { "" };
        fichas::pegar(t, &format!("{antes}{} ", cita.link()));
        pegada
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_doble_clic_toma_el_nombre_entero() {
        let codigo = |que: &str| format!("Corré \u{2066}{ENTRA}{que}{SALE}\u{2069} y mirá");
        let toma = |texto: &str, que: &str| {
            let i = texto.find(que).unwrap();
            entero(texto, &(i..i + que.len())).map(|r| texto[r].to_owned())
        };
        let nombre = codigo("algo-asi");
        assert_eq!(toma(&nombre, "algo").as_deref(), Some("algo-asi"));
        assert_eq!(toma(&nombre, "algo-asi"), None);
        assert_eq!(toma(&nombre, "mirá"), None);
        let dos = format!("{} {}", codigo("a b.c"), codigo("d"));
        assert_eq!(toma(&dos, "b").as_deref(), Some("a b.c"));
        assert_eq!(toma(&dos, "mirá"), None);

        assert_eq!(
            toma("un src-main-x, ya", "main").as_deref(),
            Some("src-main-x")
        );
        assert_eq!(
            toma("usá --una-cosa", "cosa").as_deref(),
            Some("--una-cosa")
        );
        assert_eq!(toma("esto - eso", "esto"), None);
        assert_eq!(toma("esto- eso", "esto"), None);
        assert_eq!(toma("a, b", ", "), None);
        assert_eq!(toma("src-main", "-").as_deref(), Some("src-main"));
        // Sin espacios entre las palabras no hay que tomar el renglón.
        assert_eq!(toma("你好世界", "你好"), None);
    }

    #[test]
    fn de_que_respuesta_es_una_fila() {
        assert_eq!(item_de("raiz/t-i-1-0/#0/b0"), Some("i-1"));
        assert_eq!(item_de("raiz/t-i#modelo-0/b0"), Some("i"));
        assert_eq!(item_de("raiz/u-i/b0"), None);
        assert_eq!(item_de("raiz/t-i-x/b0"), None);
    }
}
