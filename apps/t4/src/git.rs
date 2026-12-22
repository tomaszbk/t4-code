//! Lee las ramas y los commits de un proyecto de esta PC y calcula cómo se dibujan. Solo lee: el
//! servidor de T3 no da la historia de todas las ramas.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::{Command, Stdio};

/// Cuántos commits se traen de una vez.
pub const TANDA: usize = 300;
/// A más ramas sin unir que estas no se les cuentan los commits.
const CONTADAS: usize = 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub id: String,
    pub padres: Vec<String>,
    pub autor: String,
    /// En milisegundos desde 1970.
    pub cuando: i64,
    pub asunto: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rama {
    /// `mi-rama`, u `origin/mi-rama` si no está en esta PC.
    pub nombre: String,
    pub remota: bool,
    pub punta: String,
    pub cuando: i64,
    /// Dónde está abierta, si es una copia de trabajo.
    pub carpeta: Option<String>,
    /// La de la carpeta que se está mirando.
    pub actual: bool,
    /// Tiene algo que no está en la principal.
    pub sin_unir: bool,
    /// Cuántos commits tiene de más y cuántos le faltan. Solo de las más nuevas sin unir.
    pub cuenta: Option<(u32, u32)>,
}

/// Un tramo de línea en el alto de un commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tramo {
    pub de: usize,
    pub a: usize,
    pub color: usize,
    pub parte: Parte,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Parte {
    /// De arriba abajo, sin tocar el punto.
    Entera,
    /// De arriba hasta el punto.
    Llega,
    /// Del punto hacia abajo.
    Sale,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Trazo {
    pub columna: usize,
    pub color: usize,
    pub tramos: Vec<Tramo>,
    /// Las líneas que siguen por debajo.
    pub siguen: Vec<(usize, usize)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Repo {
    /// Todo lo que se mira para saber si algo cambió.
    huella: String,
    /// `main`, `master` o la que use el repositorio.
    pub principal: Option<String>,
    pub ramas: Vec<Rama>,
    pub commits: Vec<Commit>,
    pub trazos: Vec<Trazo>,
    pub columnas: usize,
    pub hay_mas: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Falla {
    NoEsRepo,
    Otra(String),
}

/// Un archivo que cambió en un commit. Sin números: es binario.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cambio {
    pub ruta: String,
    pub lineas: Option<(u32, u32)>,
}

fn git(carpeta: &Path, args: &[&str]) -> Result<String, Falla> {
    let mut c = Command::new("git");
    for (k, _) in std::env::vars_os() {
        if k.to_string_lossy().starts_with("GIT_") {
            c.env_remove(k);
        }
    }
    let sale = c
        .args(["--no-pager", "--no-optional-locks", "-C"])
        .arg(carpeta)
        // Nada de lo que diga el repositorio puede correr un programa.
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "log.showSignature=false",
        ])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| Falla::Otra(format!("Could not run git: {e}")))?;
    if sale.status.success() {
        return Ok(String::from_utf8_lossy(&sale.stdout).into_owned());
    }
    let error = String::from_utf8_lossy(&sale.stderr);
    Err(match error.contains("not a git repository") {
        true => Falla::NoEsRepo,
        false => Falla::Otra(error.lines().next().unwrap_or("git failed").to_owned()),
    })
}

struct Ref {
    corta: String,
    remota: bool,
    punta: String,
    cuando: i64,
    sigue_a: String,
    carpeta: String,
    actual: bool,
}

/// Lo que hay ahora. `None`: nada cambió desde `antes`.
pub fn leer(carpeta: &Path, cuantos: usize, antes: Option<&Repo>) -> Result<Option<Repo>, Falla> {
    let formato = "--format=%(refname)%00%(objectname)%00%(committerdate:unix)%00%(upstream)%00\
                   %(worktreepath)%00%(HEAD)%00%(symref)";
    let crudo = git(
        carpeta,
        &["for-each-ref", formato, "refs/heads", "refs/remotes"],
    )?;
    // Sin ningún commit todavía, HEAD no apunta a nada.
    let cabeza = git(carpeta, &["rev-parse", "--verify", "-q", "HEAD"]).unwrap_or_default();
    let huella = format!("{cuantos}\n{cabeza}{crudo}");
    if antes.is_some_and(|a| a.huella == huella) {
        return Ok(None);
    }
    let (mut refs, mut de_fabrica) = (Vec::new(), None);
    for l in crudo.lines() {
        let p: Vec<&str> = l.split('\0').collect();
        let [nombre, punta, cuando, sigue_a, abierta, head, symref] = p[..] else {
            continue;
        };
        if !symref.is_empty() {
            if nombre.ends_with("/HEAD") {
                de_fabrica = symref.strip_prefix("refs/remotes/").map(str::to_owned);
            }
            continue;
        }
        let (corta, remota) = match nombre.strip_prefix("refs/heads/") {
            Some(c) => (c, false),
            None => (nombre.trim_start_matches("refs/remotes/"), true),
        };
        refs.push(Ref {
            corta: corta.to_owned(),
            remota,
            punta: punta.to_owned(),
            cuando: cuando.parse::<i64>().unwrap_or(0) * 1000,
            sigue_a: sigue_a.trim_start_matches("refs/remotes/").to_owned(),
            carpeta: abierta.to_owned(),
            actual: head == "*",
        });
    }
    if cabeza.is_empty() && refs.is_empty() {
        return Ok(Some(Repo {
            huella,
            ..Repo::default()
        }));
    }

    let local = |n: &str| refs.iter().find(|r| !r.remota && r.corta == n);
    let suya = de_fabrica
        .as_deref()
        .and_then(|d| Some(d.split_once('/')?.1));
    let principal = suya
        .into_iter()
        .chain(["main", "master", "trunk", "develop"])
        .find(|n| local(n).is_some())
        .map(str::to_owned)
        .or_else(|| de_fabrica.clone())
        .or_else(|| refs.iter().find(|r| r.actual).map(|r| r.corta.clone()));
    // La principal de acá y la de internet: lo que está en cualquiera de las dos ya se unió.
    let bases: Vec<&Ref> = refs
        .iter()
        .filter(|r| {
            let p = principal.as_deref();
            Some(&*r.corta) == p
                || Some(&r.corta) == de_fabrica.as_ref()
                || local(p.unwrap_or_default()).is_some_and(|m| r.remota && m.sigue_a == r.corta)
        })
        .collect();

    let mut afuera = HashSet::new();
    if !bases.is_empty() {
        let mut args = vec!["for-each-ref".to_owned(), "--format=%(objectname)".into()];
        args.extend(bases.iter().map(|b| format!("--no-merged={}", b.punta)));
        args.extend(["refs/heads".into(), "refs/remotes".into()]);
        let args: Vec<&str> = args.iter().map(|a| &**a).collect();
        afuera.extend(git(carpeta, &args)?.lines().map(str::to_owned));
    }
    let locales: HashMap<&str, &Ref> = refs
        .iter()
        .filter(|l| !l.remota)
        .flat_map(|l| [(&*l.corta, l), (&*l.sigue_a, l)])
        .filter(|(n, _)| !n.is_empty())
        .collect();
    let mut ramas: Vec<Rama> = refs
        .iter()
        .filter_map(|r| {
            // La copia de internet de una rama de acá: por su nombre o porque la sigue.
            let de_aca = r.remota.then(|| {
                let corta = r.corta.split_once('/').map_or("", |c| c.1);
                locales.get(&*r.corta).or_else(|| locales.get(corta))
            });
            let de_aca = de_aca.flatten();
            // Solo aparece si apunta a otro lado, y lo que le falta se cuenta en la de acá.
            (de_aca.is_none_or(|l| l.punta != r.punta)).then(|| Rama {
                nombre: r.corta.clone(),
                remota: r.remota,
                punta: r.punta.clone(),
                cuando: r.cuando,
                carpeta: (!r.carpeta.is_empty()).then(|| r.carpeta.clone()),
                actual: r.actual,
                sin_unir: de_aca.is_none() && afuera.contains(&r.punta),
                cuenta: None,
            })
        })
        .collect();
    ramas.sort_by_key(|r| Reverse(r.cuando));
    let nuevas: Vec<String> = ramas
        .iter()
        .filter(|r| r.sin_unir)
        .take(CONTADAS)
        .map(|r| {
            format!(
                "refs/{}/{}",
                if r.remota { "remotes" } else { "heads" },
                r.nombre
            )
        })
        .collect();
    if !nuevas.is_empty() {
        let mut formato = "--format=%(objectname)".to_owned();
        for b in &bases {
            formato += &format!(" %(ahead-behind:{})", b.punta);
        }
        let mut args = vec!["for-each-ref", &*formato];
        args.extend(nuevas.iter().map(|n| &**n));
        // Un git de antes de 2023 no sabe contar así: se ven las ramas, sin los números.
        let crudo = git(carpeta, &args).unwrap_or_default();
        let cuentas: HashMap<&str, (u32, u32)> = crudo
            .lines()
            .filter_map(|l| {
                let (id, numeros) = l.split_once(' ')?;
                let n: Vec<u32> = numeros.split(' ').filter_map(|n| n.parse().ok()).collect();
                // Contra la principal que ya tiene más de esta rama.
                Some((id, n.as_chunks().0.iter().map(|[a, b]| (*a, *b)).min()?))
            })
            .collect();
        for r in ramas.iter_mut().filter(|r| r.sin_unir).take(CONTADAS) {
            r.cuenta = cuentas.get(&*r.punta).copied();
        }
    }

    let tope = format!("-n{}", cuantos + 1);
    let mut args = vec![
        "log",
        "--date-order",
        "--no-color",
        "--no-decorate",
        "--no-show-signature",
        &tope,
        "--format=%H%x1f%P%x1f%an%x1f%ct%x1f%s",
        "--branches",
        "--remotes",
    ];
    if !cabeza.is_empty() {
        args.push("HEAD");
    }
    args.push("--");
    let crudo = git(carpeta, &args)?;
    let mut commits: Vec<Commit> = crudo.lines().filter_map(un_commit).collect();
    let hay_mas = commits.len() > cuantos;
    commits.truncate(cuantos);
    let primera = bases.first().map(|b| &*b.punta);
    let (trazos, columnas) = trazar(&commits, primera);
    Ok(Some(Repo {
        huella,
        principal,
        ramas,
        commits,
        trazos,
        columnas,
        hay_mas,
    }))
}

fn un_commit(l: &str) -> Option<Commit> {
    let mut p = l.splitn(5, '\x1f');
    let (id, padres, autor) = (p.next()?, p.next()?, p.next()?);
    Some(Commit {
        id: id.to_owned(),
        padres: padres.split_whitespace().map(str::to_owned).collect(),
        autor: autor.to_owned(),
        cuando: p.next()?.parse::<i64>().ok()? * 1000,
        asunto: p.next()?.to_owned(),
    })
}

/// Una columna por línea de trabajo. La principal va siempre en la primera.
fn trazar(commits: &[Commit], principal: Option<&str>) -> (Vec<Trazo>, usize) {
    struct Linea<'a> {
        espera: &'a str,
        color: usize,
        /// La principal tiene su lugar guardado desde antes de aparecer.
        empezo: bool,
    }
    let mut lineas: Vec<Option<Linea>> = Vec::new();
    if let Some(p) = principal.filter(|p| commits.iter().any(|c| c.id == *p)) {
        lineas.push(Some(Linea {
            espera: p,
            color: 0,
            empezo: false,
        }));
    }
    let (mut color, mut columnas) = (0, 1);
    let mut libre = |lineas: &mut Vec<Option<Linea>>| {
        color += 1;
        let n = lineas.iter().position(Option::is_none).unwrap_or_else(|| {
            lineas.push(None);
            lineas.len() - 1
        });
        (n, color)
    };
    let mut trazos = Vec::with_capacity(commits.len());
    for c in commits {
        let suyas: Vec<usize> = (0..lineas.len())
            .filter(|n| lineas[*n].as_ref().is_some_and(|l| l.espera == c.id))
            .collect();
        let (columna, color) = match suyas.first() {
            Some(n) => (*n, lineas[*n].as_ref().map_or(0, |l| l.color)),
            None => libre(&mut lineas),
        };
        let mut tramos = Vec::new();
        for (n, l) in lineas.iter().enumerate() {
            let Some(l) = l.as_ref().filter(|l| l.empezo) else {
                continue;
            };
            let (a, parte) = match l.espera == c.id {
                true => (columna, Parte::Llega),
                false => (n, Parte::Entera),
            };
            tramos.push(Tramo {
                de: n,
                a,
                color: l.color,
                parte,
            });
        }
        for n in suyas {
            lineas[n] = None;
        }
        for (i, padre) in c.padres.iter().enumerate() {
            // El primer padre sigue por la misma columna; los otros van a buscar la suya.
            let ya = |l: &Option<Linea>| l.as_ref().is_some_and(|l| l.espera == padre && l.empezo);
            let (n, color) = match i {
                0 => (columna, color),
                _ => match lineas.iter().position(ya) {
                    Some(n) => (n, lineas[n].as_ref().map_or(0, |l| l.color)),
                    None => {
                        let guardada = lineas
                            .iter()
                            .position(|l| l.as_ref().is_some_and(|l| l.espera == padre));
                        guardada.map_or_else(|| libre(&mut lineas), |n| (n, 0))
                    }
                },
            };
            lineas[n] = Some(Linea {
                espera: padre,
                color,
                empezo: true,
            });
            tramos.push(Tramo {
                de: columna,
                a: n,
                color,
                parte: Parte::Sale,
            });
        }
        while lineas.last().is_some_and(Option::is_none) {
            lineas.pop();
        }
        columnas = columnas.max(lineas.len()).max(columna + 1);
        let siguen = lineas.iter().enumerate();
        let siguen = siguen.filter_map(|(n, l)| Some((n, l.as_ref().filter(|l| l.empezo)?.color)));
        trazos.push(Trazo {
            columna,
            color,
            tramos,
            siguen: siguen.collect(),
        });
    }
    (trazos, columnas)
}

/// Los archivos de un commit, comparado con su primer padre.
pub fn cambios(carpeta: &Path, c: &Commit) -> Result<Vec<Cambio>, Falla> {
    let mut args = vec![
        "diff-tree",
        "-r",
        "-z",
        "--numstat",
        "--no-ext-diff",
        "--no-textconv",
    ];
    match c.padres.first() {
        Some(p) => args.extend([&**p, &*c.id]),
        None => args.extend(["--root", "--no-commit-id", &*c.id]),
    }
    let crudo = git(carpeta, &args)?;
    let uno = |l: &str| {
        let mut p = l.splitn(3, '\t');
        let (mas, menos, ruta) = (p.next()?, p.next()?, p.next()?);
        Some(Cambio {
            ruta: ruta.to_owned(),
            lineas: mas.parse().ok().zip(menos.parse().ok()),
        })
    };
    Ok(crudo.split('\0').filter_map(uno).collect())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::path::PathBuf;

    /// Un repositorio de verdad, que se borra al terminar.
    pub struct Inventado(pub PathBuf);

    impl Drop for Inventado {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    impl Inventado {
        pub fn nuevo() -> Self {
            let r = std::env::temp_dir().join(format!("t4-git-{}", t3_wire::new_id()));
            std::fs::create_dir_all(&r).unwrap();
            let r = Self(r);
            r.git(&["init", "-q", "-b", "main"]);
            r
        }

        pub fn git(&self, args: &[&str]) {
            let fijo = [
                "-c",
                "user.name=Ana",
                "-c",
                "user.email=a@b.c",
                "-c",
                "commit.gpgsign=false",
            ];
            let mut c = Command::new("git");
            c.current_dir(&self.0).args(fijo).args(args);
            c.env("GIT_CONFIG_GLOBAL", "/dev/null");
            let s = c.output().unwrap();
            assert!(
                s.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&s.stderr)
            );
        }

        /// Un commit con un archivo nuevo, a la hora `n`.
        pub fn commit(&self, n: u32, dice: &str) {
            std::fs::write(self.0.join(format!("{n}.txt")), format!("{dice}\n")).unwrap();
            self.git(&["add", "."]);
            self.git(&["commit", "-q", "-m", dice]);
            let cuando = format!("{} +0000", 1_700_000_000 + n * 3600);
            let mut c = Command::new("git");
            c.current_dir(&self.0)
                .args(["-c", "user.name=Ana", "-c", "user.email=a@b.c"]);
            c.args(["commit", "-q", "--amend", "--no-edit", "--date", &cuando]);
            c.env("GIT_COMMITTER_DATE", &cuando);
            assert!(c.output().unwrap().status.success());
        }

        /// `main` con una rama unida, una sin unir y otra que sale de ella.
        pub fn con_ramas() -> Self {
            let r = Self::nuevo();
            r.commit(1, "uno");
            r.git(&["checkout", "-q", "-b", "unida"]);
            r.commit(2, "de la unida");
            r.git(&["checkout", "-q", "main"]);
            r.commit(3, "tres");
            r.git(&["merge", "-q", "--no-ff", "-m", "une", "unida"]);
            r.git(&["checkout", "-q", "-b", "abierta", "HEAD~1"]);
            r.commit(4, "abierta 1");
            r.commit(5, "abierta 2");
            r.git(&["checkout", "-q", "main"]);
            r
        }
    }

    #[test]
    fn dice_que_ramas_faltan_unir() {
        let r = Inventado::con_ramas();
        let repo = leer(&r.0, TANDA, None).unwrap().unwrap();
        assert_eq!(repo.principal.as_deref(), Some("main"));
        let rama = |n: &str| repo.ramas.iter().find(|r| r.nombre == n).unwrap();
        // A `abierta` le faltan el commit de `unida` y la unión.
        assert!(rama("abierta").sin_unir);
        assert_eq!(rama("abierta").cuenta, Some((2, 2)));
        assert!(!rama("unida").sin_unir);
        assert!(rama("main").actual && !rama("main").sin_unir);
        assert_eq!(repo.commits.len(), 6);
        assert!(!repo.hay_mas);
        assert_eq!(leer(&r.0, TANDA, Some(&repo)), Ok(None), "no cambió nada");
        assert!(leer(&r.0, 2, None).unwrap().unwrap().hay_mas);
    }

    #[test]
    fn lo_unido_en_internet_no_falta() {
        let r = Inventado::con_ramas();
        // Como si alguien la hubiera unido en internet y acá `main` hubiera quedado viejo.
        r.git(&["update-ref", "refs/remotes/origin/main", "abierta"]);
        r.git(&["update-ref", "refs/remotes/origin/otra", "abierta~1"]);
        r.git(&[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ]);
        let repo = leer(&r.0, TANDA, None).unwrap().unwrap();
        assert!(repo.ramas.iter().all(|r| !r.sin_unir), "{:?}", repo.ramas);
        assert!(
            repo.ramas
                .iter()
                .any(|r| r.nombre == "origin/otra" && r.remota)
        );
    }

    #[test]
    fn con_muchas_ninguna_pasa_por_unida() {
        let r = Inventado::con_ramas();
        for n in 0..CONTADAS as u32 + 5 {
            r.git(&["branch", &format!("copia-{n}"), "abierta"]);
        }
        r.git(&["checkout", "-q", "-b", "zeta", "main"]);
        r.commit(90, "la más nueva");
        let repo = leer(&r.0, TANDA, None).unwrap().unwrap();
        let faltan = || repo.ramas.iter().filter(|r| r.sin_unir);
        assert_eq!(faltan().count(), CONTADAS + 7);
        let primera = faltan().next().unwrap();
        assert_eq!((&*primera.nombre, primera.cuenta), ("zeta", Some((1, 0))));
        assert_eq!(faltan().filter(|r| r.cuenta.is_none()).count(), 7);
    }

    #[test]
    fn la_copia_de_internet_no_se_repite() {
        let r = Inventado::con_ramas();
        r.git(&["update-ref", "refs/remotes/origin/abierta", "abierta"]);
        r.git(&["update-ref", "refs/remotes/origin/ajena", "abierta"]);
        let hay = |repo: &Repo, n: &str| repo.ramas.iter().find(|r| r.nombre == n).cloned();
        let repo = leer(&r.0, TANDA, None).unwrap().unwrap();
        assert_eq!(hay(&repo, "origin/abierta"), None);
        assert!(hay(&repo, "origin/ajena").unwrap().sin_unir);
        // Si quedó atrás se ve en el dibujo, pero no se cuenta dos veces.
        r.git(&["update-ref", "refs/remotes/origin/abierta", "abierta~1"]);
        let repo = leer(&r.0, TANDA, Some(&repo)).unwrap().unwrap();
        assert!(!hay(&repo, "origin/abierta").unwrap().sin_unir);
    }

    #[test]
    fn las_lineas_no_se_cortan() {
        let r = Inventado::con_ramas();
        let repo = leer(&r.0, TANDA, None).unwrap().unwrap();
        let de_main = repo.commits.iter().position(|c| c.asunto == "une").unwrap();
        assert_eq!(repo.trazos[de_main].columna, 0, "la principal va primera");
        for n in 1..repo.trazos.len() {
            let mut llegan: Vec<_> = repo.trazos[n]
                .tramos
                .iter()
                .filter(|t| t.parte != Parte::Sale)
                .map(|t| (t.de, t.color))
                .collect();
            llegan.sort_unstable();
            assert_eq!(llegan, repo.trazos[n - 1].siguen, "fila {n}");
        }
        assert!(repo.trazos.last().unwrap().siguen.is_empty());
    }

    #[test]
    fn dice_los_archivos_de_un_commit() {
        let r = Inventado::con_ramas();
        let repo = leer(&r.0, TANDA, None).unwrap().unwrap();
        let de = |n: &str| repo.commits.iter().find(|c| c.asunto == n).unwrap();
        let esperado = |n: &str| Cambio {
            ruta: n.into(),
            lineas: Some((1, 0)),
        };
        assert_eq!(cambios(&r.0, de("uno")).unwrap(), [esperado("1.txt")]);
        assert_eq!(cambios(&r.0, de("une")).unwrap(), [esperado("2.txt")]);
    }

    #[test]
    fn vacio_o_sin_git_no_rompe() {
        let r = Inventado::nuevo();
        let repo = leer(&r.0, TANDA, None).unwrap().unwrap();
        assert!(repo.commits.is_empty() && repo.ramas.is_empty());
        std::fs::remove_dir_all(r.0.join(".git")).unwrap();
        assert_eq!(leer(&r.0, TANDA, None), Err(Falla::NoEsRepo));
    }
}
