//! Qué hacer con lo que se escribe en la barra de dirección y con un enlace del chat.
//!
//! Las reglas de la barra son las de `resolveAddressBarInput` y `normalizePreviewUrl`, en
//! `packages/shared/src/preview.ts` de T3 Code (MIT).

use std::net::Ipv4Addr;

use url::{Host, Url};

const BUSCADOR: &str = "https://duckduckgo.com/?q=";
const OTROS_ESQUEMAS: [&str; 14] = [
    "about",
    "blob",
    "chrome",
    "data",
    "file",
    "ftp",
    "javascript",
    "mailto",
    "sms",
    "ssh",
    "tel",
    "view-source",
    "ws",
    "wss",
];

/// Una dirección completa que solo puede ser web.
pub fn web(url: &str) -> Option<Url> {
    Url::parse(url)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https") && u.host().is_some())
}

/// Si apunta a la misma máquina que la abre.
pub fn es_local(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(d)) => {
            let d = d.trim_end_matches('.');
            d == "localhost" || d.ends_with(".localhost")
        }
        Some(Host::Ipv4(ip)) => ip.is_loopback() || ip.is_unspecified(),
        Some(Host::Ipv6(ip)) => ip.is_loopback() || ip.is_unspecified(),
        None => false,
    }
}

/// `host:puerto`, para mostrar.
pub fn sitio(url: &str) -> String {
    match Url::parse(url) {
        Ok(u) => match (u.host_str(), u.port()) {
            (Some(h), Some(p)) => format!("{h}:{p}"),
            (Some(h), None) => h.to_owned(),
            _ => url.to_owned(),
        },
        Err(_) => url.to_owned(),
    }
}

/// A dónde ir con lo que se escribió: una dirección, o una búsqueda si no lo parece.
pub fn resolver(escrito: &str) -> Result<String, &'static str> {
    let texto = escrito.trim();
    if texto.is_empty() {
        return Err("Enter a URL");
    }
    let buscar = || {
        let q: String = url::form_urlencoded::byte_serialize(texto.as_bytes()).collect();
        Ok(format!("{BUSCADOR}{}", q.replace('+', "%20")))
    };
    let esquema = esquema(texto);
    if let Some(e) = &esquema {
        if matches!(e.as_str(), "http" | "https") && !es_host_con_puerto(texto) {
            return web(texto)
                .map(|u| u.to_string())
                .ok_or("This is not a valid URL");
        }
        if OTROS_ESQUEMAS.contains(&e.as_str()) || texto.contains("://") {
            return Err("Only http and https pages can be opened");
        }
        if !es_host_con_puerto(texto) {
            // `std::vector` o `re:invent` son texto.
            return buscar();
        }
    }
    let sin_barras = texto.strip_prefix("//").unwrap_or(texto);
    let autoridad = sin_barras.split(['/', '?', '#']).next().unwrap_or("");
    let host = autoridad.rsplit('@').next().unwrap_or("");
    let (nombre, puerto) = partir_puerto(host);
    let direccion = es_direccion(nombre);
    let vale = if sin_barras.contains(char::is_whitespace) {
        // Con espacios es una búsqueda, salvo que empiece con una dirección local y siga una ruta.
        autoridad.len() < sin_barras.len()
            && !autoridad.contains([' ', '@'])
            && (es_localhost(nombre) || (direccion && puerto))
    } else if autoridad.contains('@') && !puerto && autoridad.len() == sin_barras.len() {
        // Un correo. Con una dirección local detrás es un usuario.
        direccion
    } else {
        puerto || direccion || (nombre.contains('.') && !nombre.split('.').any(str::is_empty))
    };
    if !vale {
        return buscar();
    }
    let probar = |s: &str| web(&format!("{s}://{sin_barras}"));
    match probar("https") {
        Some(u) if es_local(&u) => Ok(probar("http").unwrap_or(u).to_string()),
        Some(u) => Ok(u.to_string()),
        None => buscar(),
    }
}

fn esquema(texto: &str) -> Option<String> {
    let (antes, _) = texto.split_once(':')?;
    let vale = antes.starts_with(|c: char| c.is_ascii_alphabetic())
        && antes
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'));
    vale.then(|| antes.to_ascii_lowercase())
}

/// `algo:123`, seguido de nada o de una ruta.
fn es_host_con_puerto(texto: &str) -> bool {
    let fin = texto.find(['/', '?', '#']).unwrap_or(texto.len());
    let autoridad = &texto[..fin];
    !autoridad.contains('@') && partir_puerto(autoridad).1
}

fn partir_puerto(host: &str) -> (&str, bool) {
    match host.rsplit_once(':') {
        Some((h, p))
            if !h.is_empty()
                && !p.is_empty()
                && p.bytes().all(|b| b.is_ascii_digit())
                && (!h.contains(':') || h.ends_with(']')) =>
        {
            (h, true)
        }
        _ => (host, false),
    }
}

fn es_localhost(nombre: &str) -> bool {
    let n = nombre.trim_end_matches('.').to_ascii_lowercase();
    n == "localhost" || n.ends_with(".localhost")
}

fn es_direccion(nombre: &str) -> bool {
    es_localhost(nombre)
        || nombre.parse::<Ipv4Addr>().is_ok()
        || (nombre.starts_with('[') && nombre.ends_with(']'))
}

/// Un PR, un MR o un issue de los sitios que T3 sabe leer. Van siempre al navegador del sistema.
pub fn es_pr_o_issue(url: &Url) -> bool {
    let partes: Vec<&str> = url.path_segments().map_or_else(Vec::new, |p| p.collect());
    let numero = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let host = url.host_str().unwrap_or("");
    if host == "linear.app" {
        return partes.contains(&"issue");
    }
    if host.ends_with(".atlassian.net") && partes.first() == Some(&"browse") {
        return partes.len() > 1;
    }
    partes.windows(2).any(|p| {
        matches!(
            p[0],
            "pull"
                | "pulls"
                | "issues"
                | "merge_requests"
                | "work_items"
                | "pull-requests"
                | "pullrequest"
        ) && numero(p[1])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_barra_de_direccion() {
        let casos = [
            ("localhost:5173", "http://localhost:5173/"),
            ("127.0.0.1:3000/a?b=1", "http://127.0.0.1:3000/a?b=1"),
            ("0.0.0.0:8080", "http://0.0.0.0:8080/"),
            ("app.localhost", "http://app.localhost/"),
            ("[::1]:8000", "http://[::1]:8000/"),
            ("localhost:3000/a b", "http://localhost:3000/a%20b"),
            ("example.com", "https://example.com/"),
            ("example.com:8443/x", "https://example.com:8443/x"),
            ("//example.com/x", "https://example.com/x"),
            ("http://example.com", "http://example.com/"),
            ("https:3000", "https://https:3000/"),
            ("hola mundo", "https://duckduckgo.com/?q=hola%20mundo"),
            ("rust", "https://duckduckgo.com/?q=rust"),
            ("std::vector", "https://duckduckgo.com/?q=std%3A%3Avector"),
            ("re:invent", "https://duckduckgo.com/?q=re%3Ainvent"),
            (
                "ana@example.com",
                "https://duckduckgo.com/?q=ana%40example.com",
            ),
            (
                "10.0.0.0/8 vs 172.16.0.0/12",
                "https://duckduckgo.com/?q=10.0.0.0%2F8%20vs%20172.16.0.0%2F12",
            ),
        ];
        for (escrito, va) in casos {
            assert_eq!(resolver(escrito).as_deref(), Ok(va), "{escrito}");
        }
        for malo in [
            "",
            "  ",
            "javascript:alert(1)",
            "file:///etc/hosts",
            "mailto:a@b.c",
            "ssh://x",
        ] {
            assert!(resolver(malo).is_err(), "{malo}");
        }
    }

    #[test]
    fn pr_e_issues() {
        let es = |u: &str| es_pr_o_issue(&Url::parse(u).unwrap());
        for si in [
            "https://github.com/a/b/pull/12",
            "https://github.com/a/b/pull/12/files#x",
            "https://github.com/a/b/issues/3",
            "https://gitlab.com/g/s/p/-/merge_requests/4",
            "https://gitlab.com/g/p/-/issues/4",
            "https://bitbucket.org/a/b/pull-requests/9",
            "https://dev.azure.com/o/p/_git/r/pullrequest/7",
            "https://linear.app/equipo/issue/ABC-12/titulo",
            "https://equipo.atlassian.net/browse/ABC-1",
        ] {
            assert!(es(si), "{si}");
        }
        for no in [
            "https://github.com/a/b",
            "https://github.com/a/b/issues",
            "https://github.com/a/b/blob/main/pull/x.rs",
            "http://localhost:3000/issues",
        ] {
            assert!(!es(no), "{no}");
        }
    }
}
