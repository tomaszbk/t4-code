//! Nombrar cosas adentro de un mensaje: qué se está escribiendo (`/`, `@` o `$`), qué se ofrece con
//! `@`, y cómo queda en el texto lo que se elige.
//!
//! Portado de T3 Code (MIT): `packages/shared/src/{composerTrigger,composerContextReferences}.ts` y
//! `packages/client-runtime/src/{composerThreadItems,composer-model-mentions,secretRequest}.ts`.

use std::ops::Range;

use serde_json::{Value, json};
use t3_state::Citation;
use t3_state::cite::shorten;
use t3_state::record::{str_of, text};

use crate::config::{Model, Provider};
use crate::failure::Failure;
use crate::server::Server;

/// Cuántos archivos se piden (`COMPOSER_PATH_SEARCH_LIMIT`).
const FILES: usize = 80;
const THREADS: usize = 5;
const PROJECTS: usize = 5;
const MODELS: usize = 8;
/// `COMPOSER_CONTEXT_LABEL_MAX_CHARS`, en unidades UTF-16.
const LABEL: usize = 200;
/// Cuánto entra en la ficha de una cita: unos 16em, como en T3.
const QUOTE: usize = 32;
const CONTEXT: &str = "t3-context://v1/thread/thread_";
/// Una respuesta que se contesta: ver [`crate::reply`].
pub(crate) const RESPONSE: &str = "t3-context://v1/response/";
const IMAGE: &str = "t3-context://v1/image/";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `/`: comandos y skills.
    Slash,
    /// `$`: solo skills.
    Skill,
    /// `@`: archivos, hilos, modelos y proyectos.
    Path,
}

/// Lo que se está escribiendo justo antes del cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trigger {
    pub kind: Kind,
    /// Sin el signo.
    pub query: String,
    /// En bytes, con el signo.
    pub range: Range<usize>,
}

impl Trigger {
    /// Es lo primero del mensaje.
    pub fn at_start(&self, text: &str) -> bool {
        text[..self.range.start].trim().is_empty()
    }

    /// Sigue siendo el mismo aunque se haya escrito más.
    pub fn is_same(&self, other: &Trigger) -> bool {
        self.kind == other.kind && self.range.start == other.range.start
    }
}

/// `detectComposerTrigger`, sin `#` ni `:`. `floor`: hasta dónde se puede mirar para atrás; lo de
/// antes es algo ya elegido.
pub fn trigger(text: &str, cursor: usize, floor: usize) -> Option<Trigger> {
    let before = text.get(floor..cursor)?;
    let start = before
        .char_indices()
        .rfind(|(_, c)| c.is_whitespace())
        .map_or(floor, |(i, c)| floor + i + c.len_utf8());
    let token = &text[start..cursor];
    let found = |kind, from: usize, sign: usize| Trigger {
        kind,
        query: text[from + sign..cursor].to_owned(),
        range: from..cursor,
    };
    if let Some(rest) = token.strip_prefix('/') {
        let ahead = &text[cursor..];
        let ahead = &ahead[..ahead.find(char::is_whitespace).unwrap_or(ahead.len())];
        // Otra barra en la palabra: es una ruta.
        let is_path = rest.contains(['/', '\\']) || ahead.contains(['/', '\\']);
        return (!is_path).then(|| found(Kind::Slash, start, 1));
    }
    // Una skill también empieza pegada a un signo de puntuación ancho: `请用，$review`.
    let word = token
        .char_indices()
        .rfind(|(_, c)| is_wide_punctuation(*c))
        .map_or(0, |(i, c)| i + c.len_utf8());
    let first = token[word..].chars().next();
    if let Some(sign) = first.filter(|c| is_currency(*c)) {
        let one = found(Kind::Skill, start + word, sign.len_utf8());
        return (!is_amount(&one.query)).then_some(one);
    }
    // En un archivo los signos anchos son parte del nombre, salvo que los siga otra `@`.
    let mut at = token.starts_with('@').then_some(0);
    for (i, _) in token.match_indices('@') {
        if token[..i].ends_with(is_wide_punctuation) {
            at = Some(i);
        }
    }
    let one = found(Kind::Path, start + at?, 1);
    (!names_lines(&one.query)).then_some(one)
}

/// `SCRIPT_PUNCTUATION`.
fn is_wide_punctuation(c: char) -> bool {
    matches!(c, '،' | '؛' | '؟' | '۔')
        || matches!(c, '\u{3001}'..='\u{3004}' | '\u{3008}'..='\u{3020}' | '\u{3030}')
        || matches!(c, '\u{3036}' | '\u{3037}' | '\u{303d}'..='\u{303f}')
        || matches!(c, '\u{ff01}'..='\u{ff0f}' | '\u{ff1a}'..='\u{ff20}')
        || matches!(c, '\u{ff3b}'..='\u{ff40}' | '\u{ff5b}'..='\u{ff65}')
        || matches!(c, '\u{ffe0}'..='\u{ffee}')
}

/// `\p{Sc}`.
fn is_currency(c: char) -> bool {
    matches!(
        c,
        '$' | '¢'..='¥' | '֏' | '؋' | '৲' | '৳' | '৻' | '૱' | '௹' | '฿' | '៛'
    ) || matches!(
        c,
        '\u{20a0}'..='\u{20cf}' | '﷼' | '﹩' | '＄' | '￠' | '￡' | '￥' | '￦'
    )
}

/// `isCurrencyAmountQuery`: `$5`, `$9.99`, `$10k`, `$5-10`, `$20/month` son plata.
fn is_amount(query: &str) -> bool {
    /// Lo que queda después de un número, con su sufijo y sin él.
    fn number(s: &str) -> Vec<&str> {
        if !s.starts_with(|c: char| c.is_ascii_digit()) {
            return Vec::new();
        }
        let rest = s.trim_start_matches(|c: char| c.is_ascii_digit() || ",._".contains(c));
        let mut out = vec![rest];
        match rest.chars().next() {
            Some('k' | 'K') => out.push(&rest[1..]),
            Some('m' | 'M' | 'b' | 'B' | 't' | 'T') => {
                out.push(&rest[1..]);
                out.extend(rest[1..].strip_prefix('n'));
            }
            Some('e' | 'E') => {
                let after = rest[1..].trim_start_matches(|c: char| c.is_ascii_digit());
                out.extend((after.len() + 1 < rest.len()).then_some(after));
            }
            _ => {}
        }
        out
    }
    let letters = |s: &str| {
        s.trim_start_matches(|c: char| c.is_ascii_alphabetic())
            .len()
    };
    let tail = |mut s: &str| {
        if let Some(rest) = s.strip_prefix('+') {
            s = &rest[rest.len() - letters(rest)..];
        } else {
            s = s.strip_prefix('%').unwrap_or(s);
        }
        while let Some(rest) = s.strip_prefix('/') {
            let rest = rest.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
            s = &rest[rest.len() - letters(rest)..];
        }
        s.chars()
            .all(|c| ".,;:!?*~\"'«“‘‹’”»›…)]}".contains(c) || is_wide_punctuation(c))
    };
    let query = query.strip_prefix('.').unwrap_or(query);
    number(query).into_iter().any(|rest| {
        let Some(to) = rest.strip_prefix(['-', '–']) else {
            return tail(rest);
        };
        let to = to.strip_prefix(is_currency).unwrap_or(to);
        tail(to) || number(to).into_iter().any(tail)
    })
}

/// `isLineReferenceQuery`: `@tabla.tsx:266-271` ya dice qué líneas; no queda nada que buscar.
fn names_lines(query: &str) -> bool {
    let query =
        query.trim_end_matches(|c: char| !(c.is_ascii_alphanumeric() || "_/\\".contains(c)));
    let digits = |s: &str| s.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    let first = &query[..digits(query)];
    if first.len() == query.len() {
        return false;
    }
    let is_place = |s: &str| {
        s.strip_suffix(':')
            .is_some_and(|name| !name.is_empty() && !name.ends_with(':'))
    };
    if is_place(first) {
        return true;
    }
    first.strip_suffix('-').is_some_and(|s| {
        let start = &s[..digits(s)];
        start.len() < s.len() && is_place(start)
    })
}

// ---- lo que se ofrece ----

/// Un archivo o una carpeta, desde la carpeta del hilo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub is_folder: bool,
}

impl Server {
    /// Los archivos y carpetas de `cwd` que se parecen a `query`, lo mejor primero. Vacío trae los
    /// de arriba de todo.
    pub fn search_files(&self, cwd: &str, query: &str) -> Result<Vec<Entry>, Failure> {
        let mut units = 0;
        let query: String = query
            .trim()
            .chars()
            .take_while(|c| {
                units += c.len_utf16();
                units <= 256
            })
            .collect();
        let asked = json!({ "cwd": cwd, "query": query.trim(), "limit": FILES });
        let found = self.read("projects.searchEntries", &asked)?;
        let all = found["entries"].as_array().into_iter().flatten();
        Ok(all
            .filter_map(|one| {
                Some(Entry {
                    path: text(one, "path")?.to_owned(),
                    is_folder: str_of(one, "kind") == "directory",
                })
            })
            .collect())
    }
}

/// Minúsculas y sin acentos.
fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| !matches!(c, '\u{300}'..='\u{36f}'))
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c => c,
        })
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Un hilo que se puede nombrar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadName {
    pub id: String,
    pub title: String,
    /// Cuándo se usó por última vez.
    pub at: i64,
}

/// Los hilos cuyo título tiene `query`: primero los que empiezan así, y entre iguales el más
/// reciente. T3 los ordena con el buscador de su paleta, que además perdona errores de tipeo.
pub fn threads(all: Vec<ThreadName>, query: &str) -> Vec<ThreadName> {
    let query = fold(query);
    if query.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<(usize, ThreadName)> = all
        .into_iter()
        // Con otro id la referencia no se podría leer.
        .filter(|one| one.id.len() <= 120 && is_context_id(&one.id))
        .filter_map(|one| {
            let title = fold(&one.title);
            let score = match title.find(&query)? {
                0 if title.len() == query.len() => 0,
                0 => 1,
                at if title[..at].ends_with(|c: char| !c.is_alphanumeric()) => 2,
                // Dos letras en el medio de una palabra no dicen nada: `re` está en `thread`.
                _ if query.chars().count() < 3 => return None,
                _ => 3,
            };
            Some((score, one))
        })
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.at.cmp(&a.1.at)));
    found.truncate(THREADS);
    found.into_iter().map(|(_, one)| one).collect()
}

/// `matchComposerProjectItems`: por el título o por el nombre de su carpeta. Los registros son los
/// del servidor.
pub fn projects<'a, T: AsRef<Value>>(all: &'a [T], query: &str) -> Vec<&'a Value> {
    let query = fold(query);
    if query.is_empty() {
        return Vec::new();
    }
    let names = |one: &Value| {
        let root = str_of(one, "workspaceRoot").trim_end_matches(['/', '\\']);
        [fold(str_of(one, "title")), fold(base_name(root))]
    };
    let mut found: Vec<(bool, &Value)> = all
        .iter()
        .map(AsRef::as_ref)
        .filter(|one| one["archivedAt"].is_null() && one["isScratch"] != true)
        .filter_map(|one| {
            let names = names(one);
            let hit = names.iter().any(|name| name.contains(&query));
            hit.then(|| (!names.contains(&query), one))
        })
        .collect();
    found.sort_by_key(|(partial, _)| *partial);
    found
        .into_iter()
        .take(PROJECTS)
        .map(|(_, one)| one)
        .collect()
}

/// Los modelos que se pueden nombrar: cada palabra tiene que empezar una palabra del modelo o de su
/// proveedor. Con una sola letra, ninguno: taparía a los archivos.
pub fn models<'a, P: AsRef<Provider>>(
    all: &'a [(P, Vec<Model>)],
    query: &str,
) -> Vec<(&'a Provider, &'a Model)> {
    let spaced = fold(&query.replace([':', '/'], " "));
    let split = spaced.replace('-', " ");
    if split.chars().filter(|c| !c.is_whitespace()).count() < 2 {
        return Vec::new();
    }
    for query in [&spaced, &split] {
        let words: Vec<&str> = query.split_whitespace().collect();
        let mut found: Vec<(usize, (&Provider, &Model))> = Vec::new();
        for (provider, models) in all {
            let provider = provider.as_ref();
            if !(provider.enabled && provider.installed && provider.available) {
                continue;
            }
            for model in models.iter().filter(|m| !m.is_legacy && !m.is_missing) {
                let name = fold(&model.name);
                let about = fold(&format!(
                    "{} {} {} {} {} {}",
                    model.name,
                    model.short_name.as_deref().unwrap_or_default(),
                    model.slug,
                    model.group.as_deref().unwrap_or_default(),
                    provider.driver,
                    provider.name
                ));
                if words.iter().all(|word| starts_a_word(&about, word)) {
                    // Primero los que lo tienen al empezar una palabra del nombre, y después adentro.
                    let far = |w: &&str| match name.contains(w) {
                        _ if starts_a_word(&name, w) => 0,
                        true => 1,
                        false => 2,
                    };
                    found.push((words.iter().map(far).sum(), (provider, model)));
                }
            }
        }
        if !found.is_empty() {
            found.sort_by_key(|(score, _)| *score);
            return found.into_iter().take(MODELS).map(|(_, one)| one).collect();
        }
    }
    Vec::new()
}

fn starts_a_word(value: &str, word: &str) -> bool {
    value
        .match_indices(word)
        .any(|(at, _)| !value[..at].ends_with(char::is_alphanumeric))
}

// ---- cómo queda en el texto ----

/// Algo que se nombró en un mensaje.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Named {
    /// Un archivo o una carpeta.
    File(String),
    Thread {
        id: String,
        title: String,
    },
    /// La respuesta a la que contesta. `context`: el id de su registro.
    Response {
        context: String,
        label: String,
    },
    /// Una imagen del mensaje, en el lugar del texto donde se la puso. `context`:
    /// [`Attachment::placed`](crate::Attachment::placed).
    Image {
        context: String,
        label: String,
    },
    /// Un tramo citado de una respuesta, y cómo se ve su ficha.
    Quote {
        citation: Box<Citation>,
        label: String,
    },
    Model {
        instance: String,
        model: String,
    },
    /// Una clave guardada en el servidor, y el archivo donde quedó.
    Secret {
        name: String,
        file: String,
    },
}

impl From<Citation> for Named {
    fn from(citation: Citation) -> Named {
        let label = shorten(&citation.label(), QUOTE);
        let citation = Box::new(citation);
        Named::Quote { citation, label }
    }
}

impl Named {
    /// Como lo lee el agente.
    pub fn text(&self) -> String {
        match self {
            Named::File(path) => file_link(path),
            Named::Thread { id, title } => format!("[{}]({CONTEXT}{id})", label(title, "thread")),
            Named::Response { context, label } => format!("[{label}]({RESPONSE}{context})"),
            Named::Image {
                context,
                label: name,
            } => {
                format!("![{}]({IMAGE}{context})", label(name, "image"))
            }
            Named::Quote { citation, .. } => citation.link(),
            Named::Model { instance, model } => format!("model:{instance}/{model}"),
            Named::Secret { name, file } => {
                format!("{name} (saved in `{file}`; read it inside commands and never print it)")
            }
        }
    }

    /// Como lo lee una persona.
    pub fn label(&self) -> &str {
        match self {
            Named::File(path) => match base_name(path) {
                "" => path,
                name => name,
            },
            Named::Thread { title, .. } => title,
            Named::Response { label, .. }
            | Named::Image { label, .. }
            | Named::Quote { label, .. } => label,
            Named::Model { model, .. } => model,
            Named::Secret { name, .. } => name,
        }
    }

    /// Lo contrario de [`Named::text`], para un texto entero.
    pub fn read(s: &str) -> Option<Named> {
        let (range, one) = find(s, 0)?;
        (range == (0..s.len())).then_some(one)
    }
}

/// Lo que se nombra en un mensaje, en orden.
pub fn named(text: &str) -> Vec<(Range<usize>, Named)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some((range, one)) = find(text, from) {
        from = range.end;
        out.push((range, one));
    }
    out
}

fn find(text: &str, from: usize) -> Option<(Range<usize>, Named)> {
    let bytes = text.as_bytes();
    (from..text.len())
        .filter(|at| text.is_char_boundary(*at))
        .find_map(|at| {
            let rest = &text[at..];
            let (len, one) = match bytes[at] {
                b'!' if rest.starts_with("![") => read_image(rest)?,
                b'[' => read_link(rest)?,
                b'm' if starts_name(text, at, " ,([\"'") => read_model(rest)?,
                c if c == b'_' || c.is_ascii_alphabetic() => {
                    let free = !text[..at].ends_with(|c: char| c == '_' || c.is_alphanumeric());
                    read_secret(rest).filter(|_| free)?
                }
                _ => return None,
            };
            Some((at..at + len, one))
        })
}

fn starts_name(text: &str, at: usize, after: &str) -> bool {
    text[..at]
        .chars()
        .next_back()
        .is_none_or(|c| c.is_whitespace() || after.contains(c))
}

fn read_image(s: &str) -> Option<(usize, Named)> {
    let middle = s.find("](")?;
    let name = s[2..middle].to_owned();
    let to = s[middle + 2..].strip_prefix(IMAGE)?;
    let context = &to[..to.find(')')?];
    let len = middle + 2 + IMAGE.len() + context.len() + 1;
    let context = is_context_id(context).then(|| context.to_owned())?;
    (!name.contains('\n')).then_some((
        len,
        Named::Image {
            context,
            label: name,
        },
    ))
}

fn read_link(s: &str) -> Option<(usize, Named)> {
    if let Some((len, one)) = Citation::read(s) {
        return Some((len, one.into()));
    }
    let middle = s.find("](")?;
    let end = middle + 2 + s[middle + 2..].find(')')?;
    let (name, to) = (&s[1..middle], &s[middle + 2..end]);
    if name.contains('\n') || to.contains(char::is_whitespace) {
        return None;
    }
    if let Some(id) = to.strip_prefix(CONTEXT) {
        let title = name.to_owned();
        let id = is_context_id(id).then(|| id.to_owned())?;
        return Some((end + 1, Named::Thread { id, title }));
    }
    if let Some(context) = to.strip_prefix(RESPONSE) {
        let context = is_context_id(context).then(|| context.to_owned())?;
        let label = name.to_owned();
        return Some((end + 1, Named::Response { context, label }));
    }
    // Solo los que escribe el compositor: cualquier otro enlace es texto.
    let path = decode(to)?;
    let whole = &s[..=end];
    let bare = path.strip_prefix("./").map(str::to_owned);
    [bare, Some(path)]
        .into_iter()
        .flatten()
        .find(|path| file_link(path) == whole)
        .map(|path| (end + 1, Named::File(path)))
}

fn read_model(s: &str) -> Option<(usize, Named)> {
    let rest = s.strip_prefix("model:")?;
    let (instance, model) = rest.split_once('/')?;
    let is_id = instance.starts_with(|c: char| c.is_ascii_alphabetic())
        && instance
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-".contains(c));
    let model = &model[..model
        .find(|c: char| c.is_whitespace() || ",\"'".contains(c))
        .unwrap_or(model.len())];
    // La puntuación que cierra la frase no es parte del nombre.
    let mut model = model.trim_end_matches(['.', ';', ':', '!', '?']);
    while let Some(less) = model.strip_suffix(')').filter(|m| !m.contains('(')) {
        model = less;
    }
    (is_id && !model.is_empty()).then(|| {
        let (instance, model) = (instance.to_owned(), model.to_owned());
        let len = "model:".len() + instance.len() + 1 + model.len();
        (len, Named::Model { instance, model })
    })
}

fn read_secret(s: &str) -> Option<(usize, Named)> {
    let (name, rest) = s.split_once(" (saved in `")?;
    let (file, rest) = rest.split_once('`')?;
    rest.strip_prefix("; read it inside commands and never print it)")?;
    let one = Named::Secret {
        name: is_secret_name(name).then(|| name.to_owned())?,
        file: file.to_owned(),
    };
    Some((one.text().len(), one))
}

/// Sirve como variable de entorno.
pub fn is_secret_name(name: &str) -> bool {
    name.len() <= 64
        && name.starts_with(|c: char| c == '_' || c.is_ascii_alphabetic())
        && name.chars().all(|c| c == '_' || c.is_ascii_alphanumeric())
}

/// Los registros que acompañan al texto para que el agente encuentre los hilos nombrados, las
/// imágenes puestas en él y la respuesta que se contesta. `known`: los que no se pueden armar con el texto.
pub(crate) fn context(message: &str, environment: &str, known: &[Value]) -> Option<Value> {
    let mut records: Vec<Value> = Vec::new();
    for (_, one) in named(message) {
        let record = match one {
            Named::Thread { id, title } if !environment.is_empty() => json!({
                "version": 1, "kind": "thread", "contextId": format!("thread_{id}"),
                "label": title, "environmentId": environment, "threadId": id, "title": title,
            }),
            Named::Response { context, .. } | Named::Image { context, .. } => {
                let mut known = known.iter();
                match known.find(|one| one["contextId"] == *context) {
                    Some(record) => record.clone(),
                    None => continue,
                }
            }
            _ => continue,
        };
        if !records
            .iter()
            .any(|r| r["contextId"] == record["contextId"])
        {
            records.push(record);
        }
    }
    (!records.is_empty()).then(|| json!({ "version": 1, "records": records }))
}

pub(crate) fn is_context_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-".contains(c))
}

/// `sanitizeComposerContextLabel`.
pub(crate) fn label(title: &str, or: &str) -> String {
    let clean = title.replace(['[', ']', '\\'], " ");
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut units = 0;
    let cut: String = clean
        .chars()
        .take_while(|c| {
            units += c.len_utf16();
            units <= LABEL
        })
        .collect();
    match cut.trim() {
        "" => or.into(),
        cut => cut.to_owned(),
    }
}

pub fn base_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// `serializeComposerFileLink`.
fn file_link(path: &str) -> String {
    let mut name = String::new();
    for c in base_name(path).chars() {
        match c {
            '[' => name.push_str("&#91;"),
            ']' => name.push_str("&#93;"),
            '\\' | '*' | '_' | '~' | '&' | '`' | '<' => name.extend(['\\', c]),
            c => name.push(c),
        }
    }
    let dot = if needs_dot(path) { "./" } else { "" };
    format!("[{name}]({dot}{})", encode(path))
}

/// `encodeURI`, y además lo que Markdown entendería de otra forma.
fn encode(path: &str) -> String {
    let mut out = String::new();
    for byte in path.bytes() {
        match byte {
            b if b.is_ascii_alphanumeric() || b"-_.!~*';/:@+$,=".contains(&b) => {
                out.push(b as char)
            }
            b => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn decode(s: &str) -> Option<String> {
    let mut out = Vec::with_capacity(s.len());
    let mut bytes = s.bytes();
    while let Some(byte) = bytes.next() {
        out.push(match byte {
            b'%' => {
                let digit = |b: Option<u8>| (b? as char).to_digit(16);
                (digit(bytes.next())? * 16 + digit(bytes.next())?) as u8
            }
            b => b,
        });
    }
    String::from_utf8(out).ok()
}

/// Una ruta que sola no parece un archivo lleva `./`. Es la regla de `parseMarkdownFileLink`
/// reducida: ante la duda lo pone, que no cambia a qué archivo lleva.
fn needs_dot(path: &str) -> bool {
    let drive = path.as_bytes().get(1) == Some(&b':')
        && path.starts_with(|c: char| c.is_ascii_alphabetic());
    if path.starts_with(['/', '\\']) || drive || path.is_empty() {
        return false;
    }
    if path.starts_with("./") || path.starts_with("../") || path.starts_with("~/") {
        return false;
    }
    let is_plain = |part: &str| {
        !part.is_empty()
            && part.trim() == part
            && part
                .chars()
                .all(|c| c.is_alphanumeric() || " ._$+@()[]&',!#%?-".contains(c))
            && !(part.len() > 2 && part.chars().all(|c| c == '.'))
    };
    let parts: Vec<&str> = path.trim_end_matches('/').split('/').collect();
    if !parts.iter().all(|part| is_plain(part)) {
        return true;
    }
    let bare = !path.contains('/');
    let known = [
        "Dockerfile",
        "Gemfile",
        "Justfile",
        "LICENSE",
        "Makefile",
        "Procfile",
        "README",
    ];
    let has_extension = path
        .rsplit_once('.')
        .is_some_and(|(_, end)| !end.is_empty() && !end.contains(' '));
    bare && !known.contains(&path) && (path.contains('@') || !has_extension)
}

/// El texto como lo lee una persona: cada cosa nombrada, por su nombre.
pub fn plain(text: &str) -> String {
    let (mut out, mut from) = (String::new(), 0);
    for (range, one) in named(text) {
        out.push_str(&text[from..range.start]);
        out.push_str(one.label());
        from = range.end;
    }
    out + &text[from..]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// Con el cursor donde está la barra vertical.
    fn at(text: &str) -> Option<(Kind, String)> {
        let cursor = text.find('|').unwrap();
        let one = trigger(&text.replacen('|', "", 1), cursor, 0)?;
        Some((one.kind, one.query))
    }

    #[test]
    fn que_se_esta_escribiendo() {
        let is = |text: &str, kind, query: &str| {
            assert_eq!(at(text), Some((kind, query.to_owned())), "{text}");
        };
        is("/|", Kind::Slash, "");
        is("mirá /mod|", Kind::Slash, "mod");
        is("hola\n@src/ap|", Kind::Path, "src/ap");
        is("@sr|c", Kind::Path, "sr");
        is("$rev|", Kind::Skill, "rev");
        is("€rev|", Kind::Skill, "rev");
        is("请用，$rev|", Kind::Skill, "rev");
        is("请看，@src|", Kind::Path, "src");
        is("@计划（中文）|", Kind::Path, "计划（中文）");
        is("$3d-model|", Kind::Skill, "3d-model");
        for nothing in [
            "|",
            "hola|",
            "a@b|",
            "/usr/b|",
            "/us|r/bin",
            "@a.rs:12|",
            "@a.rs:12-40|",
            "@a b|",
        ] {
            assert_eq!(at(nothing), None, "{nothing}");
        }
        for money in [
            "5", "9.99", "10k", "5-10", "5-", "1,000+", "5+tax", "20/month", "3/1M", "10k.",
        ] {
            assert_eq!(at(&format!("${money}|")), None, "{money}");
        }
        // Una ficha termina donde termina, aunque su nombre lleve el signo.
        assert_eq!(trigger("@types", 6, 6), None);
        let one = trigger("  /x", 4, 0).unwrap();
        assert!(one.at_start("  /x") && !one.at_start("a /x"));
    }

    #[test]
    fn ida_y_vuelta() {
        let file = |path: &str| Named::File(path.into());
        assert_eq!(
            file("docs/My File (draft).md").text(),
            "[My File (draft).md](docs/My%20File%20%28draft%29.md)"
        );
        assert_eq!(
            file("pkg/__init__.py").text(),
            "[\\_\\_init\\_\\_.py](pkg/__init__.py)"
        );
        assert_eq!(file("C:\\r\\a.ts").text(), "[a.ts](C:%5Cr%5Ca.ts)");
        assert_eq!(file("apps").text(), "[apps](./apps)");
        assert_eq!(file("a.rs").text(), "[a.rs](a.rs)");
        let all = [
            file("docs/My File (draft).md"),
            file("apps"),
            file("a/[id]/é.tsx"),
            file("/tmp/uno"),
            Named::Thread {
                id: "0-a".into(),
                title: "Arreglar la barra".into(),
            },
            Named::Image {
                context: "image_0-b".into(),
                label: "image.png".into(),
            },
            Named::Model {
                instance: "codex".into(),
                model: "gpt-5.5".into(),
            },
            Named::Secret {
                name: "API_KEY".into(),
                file: "/s/secrets/files/0a".into(),
            },
        ];
        let mut text = "Mirá".to_owned();
        for one in &all {
            text += &format!(" {} y", one.text());
            assert_eq!(Named::read(&one.text()).as_ref(), Some(one));
        }
        let found: Vec<Named> = named(&text).into_iter().map(|(_, one)| one).collect();
        assert_eq!(found, all);
        assert_eq!(
            plain(&text),
            "Mirá My File (draft).md y apps y é.tsx y uno y Arreglar la barra y image.png y gpt-5.5 y API_KEY y"
        );
        // Un enlace que escribió la persona sigue siendo texto.
        assert!(named("[acá](https://a.b/c) ![b](https://a.b/c.png) y remodel:a/b").is_empty());
        let (range, _) = &named("(model:codex/gpt-5.5).")[0];
        assert_eq!(*range, 1..20);

        let context = context(&format!("{0} {0}", all[4].text()), "pc", &[]).unwrap();
        assert_eq!(context["records"].as_array().unwrap().len(), 1);
        assert_eq!(context["records"][0]["contextId"], "thread_0-a");
        assert_eq!(context["records"][0]["environmentId"], "pc");
    }

    #[test]
    fn que_se_ofrece() {
        let one = |id: &str, title: &str, at| ThreadName {
            id: id.into(),
            title: title.into(),
            at,
        };
        let all = vec![
            one("a", "La barra de costado", 9),
            one("b", "Barra nueva", 1),
            one("c", "Barra vieja", 5),
            one("d", "Embarrado", 8),
            one("e f", "Barra", 9),
        ];
        let ids: Vec<String> = threads(all.clone(), "BÁRRA")
            .into_iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(ids, ["c", "b", "a", "d"]);
        assert!(threads(all, "").is_empty());

        let project =
            |title: &str, root: &str| Arc::new(json!({ "title": title, "workspaceRoot": root }));
        let all = [
            project("Sitio", "/x/web-vieja"),
            project("Tienda", "/x/web/"),
        ];
        let found: Vec<&str> = projects(&all, "web")
            .iter()
            .map(|p| str_of(p, "title"))
            .collect();
        assert_eq!(found, ["Tienda", "Sitio"]);
        assert!(
            projects(&all, "x").is_empty(),
            "la carpeta de arriba no cuenta"
        );

        let provider = Arc::new(
            Provider::read(&json!({
                "instanceId": "codex", "driver": "codex", "enabled": true, "installed": true,
                "status": "ready", "models": [
                    { "slug": "gpt-5.5", "name": "GPT-5.5" },
                    { "slug": "gpt-5.5-mini", "name": "GPT-5.5 Mini" },
                ],
            }))
            .unwrap(),
        );
        let all = [(provider.clone(), provider.models.clone())];
        let find =
            |query| -> Vec<&str> { models(&all, query).iter().map(|(_, m)| &*m.slug).collect() };
        assert_eq!(find("gpt-5.5-m"), ["gpt-5.5-mini"]);
        assert_eq!(find("codex:mini"), ["gpt-5.5-mini"]);
        assert_eq!(find("codex").len(), 2);
        assert!(find("g").is_empty() && find("pt").is_empty());
    }
}
