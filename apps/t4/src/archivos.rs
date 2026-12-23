//! Los archivos nombrados en una respuesta se ven como enlaces, con su ícono y sin la carpeta, como
//! en T3: `` `src/math.ts:12` `` se lee "math.ts · L12".
//!
//! Las reglas para reconocerlos son las de `inlineCodeFilePathCandidate`, `isMarkdownFileLinkLabel`
//! y `fileLinkLabel` en `packages/shared/src/{markdownLinks,fileLinks}.ts` de T3 Code (MIT).

use std::collections::BTreeMap;
use std::ops::Range;
use std::path::{Path, PathBuf};

use crate::tabla;
use rune::{Color, PillStyle};
use rune_markdown::{Event, Parser, Tag, TagEnd};

/// Destino de lo que se muestra con ícono y sin carpeta.
const FICHA: &str = "t4-file:";
/// Destino de un enlace a un archivo que ya traía su propio texto.
const TEXTO: &str = "t4-path:";

const RAICES: [&str; 24] = [
    "/Users/",
    "/home/",
    "/tmp/",
    "/var/",
    "/etc/",
    "/opt/",
    "/mnt/",
    "/Volumes/",
    "/private/",
    "/root/",
    "/usr/",
    "/bin/",
    "/sbin/",
    "/lib/",
    "/lib64/",
    "/srv/",
    "/dev/",
    "/proc/",
    "/sys/",
    "/run/",
    "/boot/",
    "/media/",
    "/workspace/",
    "/workspaces/",
];

#[rustfmt::skip]
const SIN_EXTENSION: [&str; 37] = [
    "Makefile", "makefile", "GNUmakefile", "Dockerfile", "Containerfile", "Justfile", "justfile",
    "Rakefile", "Gemfile", "Procfile", "Brewfile", "Caddyfile", "Vagrantfile", "Jenkinsfile",
    "Podfile", "Fastfile", "Appfile", "Pipfile", "Tiltfile", "Earthfile", "Snakefile",
    "Dangerfile", "Guardfile", "Capfile", "Cartfile", "Berksfile", "BUILD", "WORKSPACE", "LICENSE",
    "LICENCE", "COPYING", "NOTICE", "AUTHORS", "CONTRIBUTORS", "CHANGELOG", "README", "CODEOWNERS",
];

#[rustfmt::skip]
const DOMINIOS: [&str; 24] = [
    "com", "net", "org", "io", "dev", "app", "ai", "co", "edu", "gov", "mil", "info", "biz", "xyz",
    "me", "tv", "gg", "chat", "cloud", "site", "online", "tech", "store", "link",
];

#[rustfmt::skip]
const PAISES: [&str; 32] = [
    "uk", "de", "fr", "nl", "se", "no", "fi", "dk", "pl", "ch", "at", "be", "es", "it", "pt", "eu",
    "us", "ca", "au", "nz", "jp", "kr", "cn", "br", "ru", "mx", "ie", "cz", "tr", "sg", "hk", "cc",
];

/// Un archivo y, si se la nombró, la línea.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Archivo {
    pub ruta: String,
    pub linea: Option<u32>,
    /// La columna, o la última línea de un rango.
    hasta: Option<(bool, u32)>,
}

impl Archivo {
    pub fn nuevo(ruta: String) -> Archivo {
        Archivo {
            ruta,
            linea: None,
            hasta: None,
        }
    }

    /// `a.rs:12`, `a.rs:12:3`, `a.rs:12-20` o `a.rs#L12`.
    fn leer(texto: &str) -> Archivo {
        let (ruta, posicion) = partir(texto);
        let n = |s: &str| s.parse::<u32>().ok();
        let numeros = posicion.trim_start_matches([':', '#', 'L', 'l']);
        let corte = numeros.find(|c: char| !c.is_ascii_digit());
        let (linea, resto) = numeros.split_at(corte.unwrap_or(numeros.len()));
        let hasta = match resto.as_bytes().first() {
            Some(b':') => n(&resto[1..]).map(|c| (false, c)),
            Some(b'-') => n(resto[1..].trim_start_matches(['L', 'l'])).map(|l| (true, l)),
            _ => None,
        };
        Archivo {
            ruta: ruta.to_owned(),
            linea: n(linea),
            hasta,
        }
    }

    /// Uno que nombró un programa en la terminal: ya viene con su carpeta, y a veces como `file://`.
    pub fn de_terminal(texto: &str) -> Option<Archivo> {
        let ruta = match texto.strip_prefix("file://") {
            // Lo que va antes de la primera barra es la PC.
            Some(r) => &r[r.find('/')?..],
            None => texto,
        };
        Some(Archivo::leer(ruta)).filter(|a| !a.ruta.is_empty())
    }

    pub fn columna(&self) -> Option<u32> {
        self.hasta.filter(|h| !h.0).map(|h| h.1)
    }

    /// Dónde está, si se la nombró desde `carpeta`.
    pub fn en(&self, carpeta: &str) -> PathBuf {
        match self.ruta.strip_prefix("~/") {
            Some(r) => std::env::home_dir().unwrap_or_default().join(r),
            None => Path::new(carpeta).join(&self.ruta),
        }
    }

    fn nombre(&self) -> &str {
        base(self.ruta.trim_end_matches('/'))
    }

    fn se_lee(&self, carpeta: Option<&str>) -> String {
        let mut dice = self.nombre().to_owned();
        if let Some(c) = carpeta {
            dice = format!("{dice} · {c}");
        }
        if let Some(l) = self.linea {
            dice = format!("{dice} · L{l}");
            match self.hasta {
                Some((true, fin)) => dice = format!("{dice}–{fin}"),
                Some((false, columna)) => dice = format!("{dice}:C{columna}"),
                None => {}
            }
        }
        dice
    }
}

impl std::fmt::Display for Archivo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.ruta)?;
        match (self.linea, self.hasta) {
            (Some(l), Some((true, fin))) => write!(f, ":{l}-{fin}"),
            (Some(l), Some((false, columna))) => write!(f, ":{l}:{columna}"),
            (Some(l), None) => write!(f, ":{l}"),
            (None, _) => Ok(()),
        }
    }
}

/// Cómo se dibuja: el ícono de su tipo y el nombre de color (`--context-chip-file`), sin fondo.
pub fn ficha(oscuro: bool, url: &str) -> Option<PillStyle> {
    let tinta = match oscuro {
        true => Color::srgba_u8(0x0d, 0x9a, 0xb4, 255),
        false => Color::srgba_u8(0x00, 0x6d, 0x80, 255),
    };
    let liso = match oscuro {
        true => Color::srgba_u8(0xf5, 0xf5, 0xf5, 255),
        false => Color::srgba_u8(0x26, 0x26, 0x26, 255),
    };
    let look = PillStyle::new().bg(Color::TRANSPARENT).fg(tinta);
    let look = look.pad_x(0.0).margin_x(0.0);
    match crate::fotos::de_contexto(url) {
        Some(("image", _)) => return Some(look.fg(liso).icon(&crate::iconos::IMAGEN)),
        Some(("file", _)) => return Some(look.icon(&crate::iconos::ARCHIVO)),
        Some(("thread", _)) => return Some(look.icon(&crate::iconos::HILOS)),
        _ => {}
    }
    let (archivo, _) = de_enlace(url).filter(|(_, ficha)| *ficha)?;
    let dibujo = match archivo.ruta.ends_with('/') {
        true => &crate::iconos::CARPETA,
        false => rune_theme_opencode::file_icons::file(archivo.nombre()),
    };
    Some(look.icon(dibujo))
}

/// El archivo al que lleva uno de los enlaces de [`enlazar`], y si se muestra con ícono.
pub fn de_enlace(url: &str) -> Option<(Archivo, bool)> {
    let (resto, ficha) = match url.strip_prefix(FICHA) {
        Some(r) => (r, true),
        None => (url.strip_prefix(TEXTO)?, false),
    };
    Some((Archivo::leer(&descifrar(resto)), ficha))
}

/// La respuesta con sus archivos como enlaces y un botón debajo de cada tabla. `None`: no hay nada
/// que cambiar.
pub fn enlazar(texto: &str) -> Option<String> {
    // Casi todas las respuestas largas se vuelven a dibujar con cada palabra que llega.
    if !["`", "](", "|"].iter().any(|s| texto.contains(s)) {
        return None;
    }
    let (hallados, tablas) = buscar(texto);
    if hallados.is_empty() && tablas.is_empty() {
        return None;
    }
    let carpetas = carpetas(hallados.iter().filter(|h| h.2.is_none()).map(|h| &h.1));
    let (mut sale, mut desde) = (String::with_capacity(texto.len() + 64), 0);
    let mut tablas = tablas.into_iter().peekable();
    for (r, archivo, propio) in hallados {
        while let Some(t) = tablas.next_if(|t| t.end <= r.start) {
            sale.push_str(&texto[desde..t.end]);
            desde = t.end;
            sale.push_str(&tabla::bloque(&texto[t]));
        }
        sale.push_str(&texto[desde..r.start]);
        desde = r.end;
        let destino = cifrar(&archivo.to_string());
        match propio {
            Some(suyo) => sale.push_str(&format!("[{suyo}]({TEXTO}{destino})")),
            None => {
                let dice = archivo.se_lee(carpetas.get(&archivo.ruta).map(String::as_str));
                sale.push('[');
                for c in dice.chars() {
                    if c.is_ascii_punctuation() && !matches!(c, '.' | '/' | '-' | ':' | '(' | ')') {
                        sale.push('\\');
                    }
                    sale.push(c);
                }
                sale.push_str(&format!("]({FICHA}{destino})"));
            }
        }
    }
    for t in tablas {
        sale.push_str(&texto[desde..t.end]);
        desde = t.end;
        sale.push_str(&tabla::bloque(&texto[t]));
    }
    sale.push_str(&texto[desde..]);
    Some(sale)
}

/// Dónde está un archivo y, si es un enlace con un texto distinto del archivo, ese texto.
type Hallado = (Range<usize>, Archivo, Option<String>);

/// Los archivos y las tablas que no están adentro de una lista o una cita.
fn buscar(texto: &str) -> (Vec<Hallado>, Vec<Range<usize>>) {
    let (mut hallados, mut tablas) = (Vec::new(), Vec::new());
    let mut adentro = 0;
    let mut enlace: Option<(Range<usize>, String)> = None;
    let mut imagen = 0;
    for (evento, r) in Parser::new_ext(texto, rune_markdown::Options::all()).into_offset_iter() {
        match evento {
            Event::Start(Tag::List(_) | Tag::BlockQuote(_)) => adentro += 1,
            Event::End(TagEnd::List(_) | TagEnd::BlockQuote(_)) => adentro -= 1,
            Event::Start(Tag::Table(_)) if adentro == 0 => tablas.push(r),
            Event::Start(Tag::Image { .. }) => imagen += 1,
            Event::End(TagEnd::Image) => imagen -= 1,
            Event::Start(Tag::Link { dest_url, .. }) if texto[r.clone()].starts_with('[') => {
                enlace = Some((r, dest_url.into_owned()));
            }
            Event::Start(Tag::Link { dest_url, .. }) => enlace = Some((0..0, dest_url.into())),
            Event::End(TagEnd::Link) => {
                let Some((r, destino)) = enlace.take().filter(|e| !e.0.is_empty()) else {
                    continue;
                };
                // Solo `[texto](destino)`: los demás no traen el destino al lado.
                let todo = &texto[r.clone()];
                let Some(fin) = todo.rfind("](").filter(|_| todo.ends_with(')')) else {
                    continue;
                };
                let suyo = &todo[1..fin];
                if let Some(a) = destino_local(&destino) {
                    let igual = nombra(suyo, &a);
                    hallados.push((r, a, (!igual).then(|| suyo.to_owned())));
                }
            }
            Event::Code(c) if enlace.is_none() && imagen == 0 => {
                if let Some(ruta) = candidato(&c) {
                    hallados.push((r, Archivo::leer(&ruta), None));
                }
            }
            _ => {}
        }
    }
    (hallados, tablas)
}

/// Si el texto de un enlace es el nombre o el final de la ruta del archivo.
fn nombra(suyo: &str, a: &Archivo) -> bool {
    let limpio = suyo.trim().trim_matches('`').replace('\\', "");
    let visto = Archivo::leer(&limpio);
    let ruta = visto.ruta.trim_start_matches("./").trim_end_matches('/');
    let entera = a.ruta.trim_start_matches("./").trim_end_matches('/');
    (visto.linea.is_none() || visto.linea == a.linea)
        && !ruta.is_empty()
        && (entera == ruta || entera.ends_with(&format!("/{ruta}")))
}

/// El destino de un enlace cuando es un archivo y no una dirección.
fn destino_local(destino: &str) -> Option<Archivo> {
    let d = descifrar(destino.strip_prefix("file://").unwrap_or(destino));
    if d.is_empty() || d.starts_with(['#', '?']) || d.starts_with("//") {
        return None;
    }
    let (ruta, posicion) = partir(&d);
    let esquema = ruta.split('/').next().unwrap_or_default().contains(':');
    if esquema || ruta.contains(['#', '?', '\n']) || raiz_sola(ruta) {
        return None;
    }
    let bien = match ruta.strip_prefix('/') {
        Some(_) => {
            RAICES.iter().any(|r| ruta.starts_with(r))
                || !posicion.is_empty()
                || es_nombre(base(ruta))
        }
        None => ruta.contains('/') || es_nombre(ruta),
    };
    (bien && !(posicion.is_empty() && !ruta.contains('/') && es_pagina(ruta, false)))
        .then(|| Archivo::leer(&d))
}

/// `inlineCodeFilePathCandidate`, sin las rutas de Windows.
fn candidato(codigo: &str) -> Option<String> {
    let c = codigo.trim();
    if c.is_empty() || c.contains(['`', '<', '>', '\\']) || c.contains("://") {
        return None;
    }
    if c.contains(char::is_whitespace) && !con_espacios(c) {
        return None;
    }
    let (ruta, posicion) = partir(c);
    let con_linea = !posicion.is_empty();
    if ruta.contains(['#', '?']) || variable(ruta) || (!con_linea && !ruta.contains('/')) {
        return None;
    }
    let cortada = |p: &str| p == "…" || (p.len() > 2 && p.bytes().all(|b| b == b'.'));
    if raiz_sola(ruta) || ruta.split('/').any(cortada) {
        return None;
    }
    if ruta.starts_with('/') {
        let bien = RAICES.iter().any(|r| ruta.starts_with(r)) || con_linea || es_nombre(base(ruta));
        return bien.then(|| c.to_owned());
    }
    if ["~/", "./", "../"].iter().any(|p| ruta.starts_with(p)) {
        return Some(c.to_owned());
    }
    let nombre = base(ruta);
    if nombre.is_empty() || ruta.contains(['&', '\'', ',', '!', '%', '*', '"', '|', '=', ';', ':'])
    {
        return None;
    }
    let primero = ruta.split('/').next().unwrap_or_default();
    if es_pagina(primero, con_linea) || version(nombre) {
        return None;
    }
    let conocido = SIN_EXTENSION.contains(&nombre);
    let bien = match con_linea {
        false => es_nombre(nombre),
        true => es_nombre(nombre) || !ruta.contains('/'),
    };
    (bien || conocido).then(|| c.to_owned())
}

/// Una ruta con espacios es un archivo solo si es absoluta y no parece un comando.
fn con_espacios(c: &str) -> bool {
    let (ruta, _) = partir(c);
    let personal = ["/Users/", "/home/", "~/"]
        .iter()
        .any(|r| ruta.starts_with(r));
    let antes = &ruta[..ruta.find(' ').unwrap_or(0)];
    let programa = antes.split('/').any(|p| p == "bin" || p == "sbin");
    let opcion = ruta.split(' ').skip(1).any(|p| {
        let sin = p.trim_start_matches('-');
        sin.len() < p.len() && sin.starts_with(char::is_alphabetic)
    });
    let raro = |ch: char| !(ch.is_alphanumeric() || " ._$+@()[]-/~".contains(ch));
    personal && !programa && !opcion && !ruta.contains(raro) && es_nombre(base(ruta))
}

/// La ruta y su `:línea` o `#Llínea`.
fn partir(texto: &str) -> (&str, &str) {
    let cifras = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if let Some(at) = texto.rfind("#L").or_else(|| texto.rfind("#l")) {
        let resto = &texto[at + 2..];
        let (a, b) = resto.split_once('-').unwrap_or((resto, "1"));
        if cifras(a) && cifras(b.trim_start_matches(['L', 'l'])) {
            return texto.split_at(at);
        }
    }
    let Some((antes, fin)) = texto.rsplit_once(':') else {
        return (texto, "");
    };
    let rango = fin
        .split_once('-')
        .is_some_and(|(a, b)| cifras(a) && cifras(b));
    if !cifras(fin) && !rango {
        return (texto, "");
    }
    match antes.rsplit_once(':') {
        Some((mas, linea)) if cifras(linea) && !rango => texto.split_at(mas.len()),
        _ => texto.split_at(antes.len()),
    }
}

fn base(ruta: &str) -> &str {
    ruta.rsplit('/').next().unwrap_or(ruta)
}

fn raiz_sola(ruta: &str) -> bool {
    matches!(ruta, "/" | "~/" | "./" | "../" | "~" | "." | "..")
}

/// `$HOME/.zshrc`: nadie más que la terminal sabe qué es.
fn variable(ruta: &str) -> bool {
    let Some((v, _)) = ruta.strip_prefix('$').and_then(|r| r.split_once('/')) else {
        return false;
    };
    let mayuscula = |c: char| c.is_ascii_uppercase() || c == '_';
    v.starts_with(mayuscula) && v.chars().all(|c| mayuscula(c) || c.is_ascii_digit())
}

fn es_nombre(nombre: &str) -> bool {
    let extension = nombre.rsplit_once('.').is_some_and(|(_, e)| {
        !e.is_empty()
            && e.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    });
    extension || SIN_EXTENSION.contains(&nombre)
}

/// `v1.2` o `react@18.2`, y no un archivo.
fn version(nombre: &str) -> bool {
    nombre.rsplit_once('.').is_some_and(|(antes, e)| {
        antes.ends_with(|c: char| c.is_ascii_digit()) && e.starts_with(|c: char| c.is_ascii_digit())
    })
}

fn es_pagina(primero: &str, con_linea: bool) -> bool {
    let p = primero.to_ascii_lowercase();
    if p.starts_with('.') {
        return false;
    }
    let numeros = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let Some((_, ultimo)) = p.rsplit_once('.') else {
        return p == "localhost";
    };
    p.split('.').all(numeros)
        || DOMINIOS.contains(&ultimo)
        || (!con_linea && PAISES.contains(&ultimo))
}

/// Con dos archivos del mismo nombre se agrega la carpeta que los distingue.
fn carpetas<'a>(todos: impl Iterator<Item = &'a Archivo>) -> BTreeMap<String, String> {
    let mut grupos: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for a in todos {
        let g = grupos.entry(a.nombre()).or_default();
        if !g.contains(&&*a.ruta) {
            g.push(&a.ruta);
        }
    }
    let mut sale = BTreeMap::new();
    for g in grupos.values().filter(|g| g.len() > 1) {
        let partes = |ruta: &str| -> Vec<String> {
            let p = ruta.split('/').filter(|p| !p.is_empty() && *p != ".");
            let mut p: Vec<String> = p.map(str::to_owned).collect();
            p.pop();
            p
        };
        let ultimas = |p: &[String], n: usize| p[p.len().saturating_sub(n)..].join("/");
        for ruta in g {
            let mia = partes(ruta);
            if mia.is_empty() {
                continue;
            }
            let sola = |n: &usize| {
                let otras = g.iter().filter(|r| r != &ruta).map(|r| partes(r));
                otras
                    .into_iter()
                    .all(|o| o.len() < *n || ultimas(&o, *n) != ultimas(&mia, *n))
            };
            let n = (1..=mia.len()).find(sola).unwrap_or(mia.len()).max(2);
            sale.insert((*ruta).to_owned(), ultimas(&mia, n));
        }
    }
    sale
}

fn cifrar(ruta: &str) -> String {
    let mut sale = String::with_capacity(ruta.len());
    for b in ruta.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'.' | b'-' | b'_' | b'~' | b':' => {
                sale.push(b as char);
            }
            _ => sale.push_str(&format!("%{b:02X}")),
        }
    }
    sale
}

fn descifrar(texto: &str) -> String {
    let b = texto.as_bytes();
    let (mut sale, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        let par = b.get(i + 1..i + 3).filter(|_| b[i] == b'%');
        let valor = par.and_then(|p| u8::from_str_radix(std::str::from_utf8(p).ok()?, 16).ok());
        sale.push(valor.unwrap_or(b[i]));
        i += if valor.is_some() { 3 } else { 1 };
    }
    String::from_utf8(sale).unwrap_or_else(|_| texto.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconoce_lo_mismo_que_t3() {
        let si = [
            "src/math.ts",
            "src/math.ts:12",
            "math.ts:12:3",
            "./run.sh",
            "../a",
            "~/notas.md",
            "/Users/yo/a.md",
            "/Users/yo/Mis cosas/a.md",
            "docker/Dockerfile",
            "app/(g)/[id]/page.tsx",
            "a/b.ts#L4-L9",
            ".github/workflows/ci.yml",
            "@scope/pkg/index.js",
            "allocator.cc:217",
        ];
        for c in si {
            assert!(candidato(c).is_some(), "{c}");
        }
        let no = [
            "math.ts",
            "npm test",
            "a && b/c.ts",
            "https://x.com/a.js",
            "example.com/a.html",
            "localhost:3000",
            "127.0.0.1:4176",
            "feature/algo",
            "src/",
            "$HOME/.zshrc",
            "/",
            "./",
            "src/.../a.ts",
            "react/18.2",
            "a.ts,b/c.ts",
            "/usr/bin/python3 -m venv",
            "Vec<T>/a.rs",
            "and/or",
            "origin/main",
            "a=b/c.ts",
        ];
        for c in no {
            assert_eq!(candidato(c), None, "{c}");
        }
    }

    #[test]
    fn se_lee_el_nombre_y_no_se_toca_lo_demas() {
        let con = |t: &str| enlazar(t).unwrap_or_else(|| t.to_owned());
        assert_eq!(
            con("Cambié `src/math.ts` y [la prueba](https://a.b/c.ts)."),
            "Cambié [math.ts](t4-file:src/math.ts) y [la prueba](https://a.b/c.ts)."
        );
        assert_eq!(
            con("`a/b_c.rs:4-9`"),
            "[b\\_c.rs · L4–9](t4-file:a/b_c.rs:4-9)"
        );
        assert_eq!(con("[b.rs](a/b.rs)"), "[b.rs](t4-file:a/b.rs)");
        assert_eq!(con("[acá](a/b.rs#L3)"), "[acá](t4-path:a/b.rs:3)");
        assert_eq!(
            con("`x/a/m.rs` y `x/b/m.rs`"),
            "[m.rs · x/a](t4-file:x/a/m.rs) y [m.rs · x/b](t4-file:x/b/m.rs)"
        );
        for igual in [
            "```sh\n`src/a.ts`\n```",
            "    `src/a.ts`",
            "![x](a/b.png)",
            "[`src/a.ts`](https://a.b)",
            "[x]: a/b.rs",
            "- | a |\n  | - |",
            "nada",
        ] {
            assert_eq!(enlazar(igual), None, "{igual}");
        }
    }

    #[test]
    fn cada_tabla_lleva_su_boton_debajo() {
        let t = "Va:\n\n| a | b |\n| - | - |\n| `x/y.rs` | 1 |\n\nY `z/w.rs`.";
        let dice = enlazar(t).unwrap();
        let fuente = "| a | b |\n| - | - |\n| `x/y.rs` | 1 |\n";
        assert!(
            dice.contains(&format!("{}\n{fuente}", tabla::ABRE)),
            "{dice}"
        );
        assert!(dice.contains("| [y.rs](t4-file:x/y.rs) | 1 |"), "{dice}");
        assert!(dice.ends_with("Y [w.rs](t4-file:z/w.rs)."), "{dice}");
    }

    #[test]
    fn el_enlace_vuelve_a_ser_el_archivo() {
        let t = enlazar("`/Users/yo/Mis cosas (1)/ñ.md:7:2`").unwrap();
        let url = t.split_once("](").unwrap().1.trim_end_matches(')');
        let (a, ficha) = de_enlace(url).unwrap();
        assert_eq!(
            (&*a.ruta, a.linea, ficha),
            ("/Users/yo/Mis cosas (1)/ñ.md", Some(7), true)
        );
        assert_eq!(de_enlace("https://a.b"), None);
    }
}
