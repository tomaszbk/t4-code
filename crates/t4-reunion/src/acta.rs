//! Lo que dijo cada uno, en orden, y dónde se guarda.

use std::fs;
use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Quien {
    /// El micrófono de esta computadora.
    Yo,
    /// Lo que suena: los demás.
    Ellos,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Dicho {
    /// Milisegundos desde que empezó.
    pub en: u64,
    pub quien: Quien,
    pub texto: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Acta {
    pub id: String,
    pub titulo: String,
    /// Milisegundos desde 1970.
    pub empezo: u64,
    /// `None` si está en curso, o si T4 se cerró en el medio.
    pub duro: Option<u64>,
    pub dichos: Vec<Dicho>,
}

/// Un turno más largo se parte, para que se sepa a qué altura se dijo cada cosa.
const TURNO: usize = 600;

/// Sin auriculares el micrófono también oye a los demás: a esta distancia es lo mismo dicho dos veces.
const ECO: u64 = 30_000;

fn palabras(texto: &str) -> Vec<String> {
    let limpia = |p: &str| -> String {
        let letras = p.chars().filter(|c| c.is_alphanumeric());
        letras.flat_map(char::to_lowercase).collect()
    };
    texto.split_whitespace().map(limpia).collect()
}

/// Cuáles de `mio` están, en el mismo orden, en `ellos`: la subsecuencia común más larga.
fn repetidas(mio: &[String], ellos: &[String]) -> Vec<bool> {
    let ancho = ellos.len() + 1;
    // Cuánto coincide desde cada par de palabras hasta el final.
    let mut largo = vec![0usize; (mio.len() + 1) * ancho];
    for i in (0..mio.len()).rev() {
        for j in (0..ellos.len()).rev() {
            largo[i * ancho + j] = match mio[i] == ellos[j] {
                true => 1 + largo[(i + 1) * ancho + j + 1],
                false => largo[(i + 1) * ancho + j].max(largo[i * ancho + j + 1]),
            };
        }
    }
    let mut estan = vec![false; mio.len()];
    let (mut i, mut j) = (0, 0);
    while i < mio.len() && j < ellos.len() {
        if mio[i] == ellos[j] {
            estan[i] = true;
            (i, j) = (i + 1, j + 1);
        } else if largo[(i + 1) * ancho + j] >= largo[i * ancho + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    estan
}

/// Lo que queda de `texto` sin lo que también dijeron `ellos`. `None` si no se repite nada.
fn sin_eco(texto: &str, ellos: &[String]) -> Option<String> {
    /// Menos palabras que esto las dice cualquiera: "sí, dale".
    const POCAS: i32 = 4;
    /// En el medio de lo de uno hace falta más, para no sacarle una frase que los demás usaron.
    const VARIAS: i32 = 6;
    let mut quedan: Vec<&str> = texto.split_whitespace().collect();
    let mut cambio = false;
    loop {
        let mio = palabras(&quedan.join(" "));
        let estan = repetidas(&mio, ellos);
        let total = estan.iter().filter(|e| **e).count() as i32;
        if total >= POCAS && total * 10 >= mio.len() as i32 * 7 {
            return Some(String::new());
        }
        // El tramo donde casi todas se repiten: cada una que no, descuenta dos.
        let (mut mejor, mut tramo) = (0, 0..0);
        let (mut suma, mut desde) = (0, 0);
        for (n, esta) in estan.iter().enumerate() {
            if suma <= 0 {
                (suma, desde) = (0, n);
            }
            suma += if *esta { 1 } else { -2 };
            if suma > mejor {
                (mejor, tramo) = (suma, desde..n + 1);
            }
        }
        if mejor < VARIAS {
            return cambio.then(|| quedan.join(" "));
        }
        quedan.drain(tramo);
        cambio = true;
    }
}

impl Acta {
    pub fn agregar(&mut self, d: Dicho) {
        if d.texto.trim().is_empty() {
            return;
        }
        let cuando = d.en;
        let en = self.dichos.partition_point(|x| x.en <= d.en);
        self.dichos.insert(en, d);
        self.sacar_eco(cuando);
    }

    /// Saca de lo de uno lo que el micrófono oyó de los demás, cerca de este momento.
    fn sacar_eco(&mut self, cuando: u64) {
        let cerca = |a: u64, b: u64| a.abs_diff(b) <= ECO;
        let suyos = self.dichos.iter().filter(|d| d.quien == Quien::Ellos);
        let ellos: Vec<_> = suyos
            .filter(|d| d.en.abs_diff(cuando) <= 2 * ECO)
            .map(|d| (d.en, palabras(&d.texto)))
            .collect();
        for d in &mut self.dichos {
            if d.quien != Quien::Yo || !cerca(d.en, cuando) {
                continue;
            }
            let suyo = ellos.iter().filter(|(en, _)| cerca(*en, d.en));
            let dicho: Vec<_> = suyo.flat_map(|(_, p)| p.iter().cloned()).collect();
            if let Some(queda) = sin_eco(&d.texto, &dicho) {
                d.texto = queda;
            }
        }
        self.dichos.retain(|d| !d.texto.is_empty());
    }

    /// Los pedazos seguidos de uno mismo, juntos.
    pub fn turnos(&self) -> Vec<Dicho> {
        let mut todos: Vec<Dicho> = Vec::new();
        for d in &self.dichos {
            match todos.last_mut() {
                Some(u) if u.quien == d.quien && u.texto.len() < TURNO => {
                    u.texto.push(' ');
                    u.texto.push_str(&d.texto);
                }
                _ => todos.push(d.clone()),
            }
        }
        todos
    }

    pub fn markdown(&self) -> String {
        let mut m = format!("# {}\n", self.titulo);
        for d in self.turnos() {
            let quien = match d.quien {
                Quien::Yo => "You",
                Quien::Ellos => "Them",
            };
            m += &format!("\n**{quien}** ({}): {}\n", reloj(d.en), d.texto);
        }
        m
    }
}

/// `4:05`, `1:02:33`.
pub fn reloj(ms: u64) -> String {
    let s = ms / 1000;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

impl Dicho {
    pub fn reloj(&self) -> String {
        reloj(self.en)
    }
}

impl Acta {
    pub fn duracion(&self) -> String {
        let ultimo = self.dichos.last().map_or(0, |d| d.en);
        reloj(self.duro.unwrap_or(ultimo))
    }
}

/// La carpeta con todas las actas, una por archivo.
#[derive(Clone, Debug)]
pub struct Libreta(pub PathBuf);

impl Libreta {
    fn en(&self, id: &str) -> PathBuf {
        self.0.join(format!("{id}.json"))
    }

    pub fn guardar(&self, a: &Acta) -> io::Result<()> {
        fs::create_dir_all(&self.0)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&self.0, fs::Permissions::from_mode(0o700))?;
        }
        // De una: si se corta la luz queda la anterior entera.
        let nueva = self.0.join(format!("{}.nueva", a.id));
        fs::write(&nueva, serde_json::to_vec_pretty(a)?)?;
        fs::rename(nueva, self.en(&a.id))
    }

    /// Las últimas primero.
    pub fn todas(&self) -> Vec<Acta> {
        let Ok(dir) = fs::read_dir(&self.0) else {
            return Vec::new();
        };
        let rutas = dir.flatten().map(|e| e.path());
        let mut todas: Vec<Acta> = rutas
            .filter(|r| r.extension().is_some_and(|e| e == "json"))
            .filter_map(|r| serde_json::from_slice(&fs::read(r).ok()?).ok())
            .collect();
        todas.sort_by_key(|a| std::cmp::Reverse(a.empezo));
        todas
    }

    pub fn borrar(&self, id: &str) -> io::Result<()> {
        fs::remove_file(self.en(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(en: u64, quien: Quien, texto: &str) -> Dicho {
        Dicho {
            en,
            quien,
            texto: texto.into(),
        }
    }

    #[test]
    fn va_en_orden_y_junta_los_turnos() {
        let mut a = Acta {
            titulo: "Prueba".into(),
            ..Acta::default()
        };
        a.agregar(d(9_000, Quien::Ellos, "¿Y el viernes?"));
        a.agregar(d(0, Quien::Ellos, "Hola."));
        a.agregar(d(3_700_000, Quien::Yo, "Dale."));
        a.agregar(d(4_000, Quien::Ellos, "¿Todo bien?"));
        a.agregar(d(5_000, Quien::Yo, " "));
        assert_eq!(
            a.markdown(),
            "# Prueba\n\n**Them** (0:00): Hola. ¿Todo bien? ¿Y el viernes?\n\n**You** (1:01:40): Dale.\n"
        );
    }

    #[test]
    fn lo_que_el_microfono_oyo_de_los_demas_no_se_repite() {
        let ellos = "Entonces el lanzamiento queda para el viernes a la tarde.";
        let eco = "entonces lanzamiento queda para el viernes a la tarde";
        // Llegue primero el que llegue.
        for primero in [true, false] {
            let mut a = Acta::default();
            let (x, y) = (d(1_000, Quien::Ellos, ellos), d(1_300, Quien::Yo, eco));
            let (x, y) = if primero { (x, y) } else { (y, x) };
            a.agregar(x);
            a.agregar(y);
            a.agregar(d(
                9_000,
                Quien::Yo,
                "A mí el viernes no me sirve, lo pasamos al lunes.",
            ));
            a.agregar(d(9_500, Quien::Yo, "El viernes"));
            let quienes: Vec<_> = a.dichos.iter().map(|d| d.quien).collect();
            assert_eq!(quienes, [Quien::Ellos, Quien::Yo, Quien::Yo]);
        }
    }

    #[test]
    fn el_eco_se_saca_del_medio_de_lo_de_uno() {
        let ellos = "Dale, eso lo pruebo yo hoy a la tarde. Y el buscador tardaba tres segundos.";
        let mio = "Falta que alguien la pruebe con una tarjeta. Dale, eso lo pruebo yo hoy a la \
                   tarde y el buscador tardaba tres segundos. Está medido.";
        let mut a = Acta::default();
        a.agregar(d(5_000, Quien::Yo, mio));
        a.agregar(d(11_000, Quien::Ellos, ellos));
        a.agregar(d(
            30_000,
            Quien::Yo,
            "Eso lo pruebo yo mañana, vos hacé el buscador.",
        ));
        let mios: Vec<_> = a.dichos.iter().filter(|d| d.quien == Quien::Yo).collect();
        assert_eq!(
            mios[0].texto,
            "Falta que alguien la pruebe con una tarjeta. Está medido."
        );
        assert_eq!(
            mios[1].texto,
            "Eso lo pruebo yo mañana, vos hacé el buscador."
        );
    }

    #[test]
    fn se_guarda_se_lista_y_se_borra() {
        let casa = std::env::temp_dir().join(format!("t4-actas-{}", std::process::id()));
        let l = Libreta(casa.clone());
        assert!(l.todas().is_empty());
        for (id, empezo) in [("a", 1), ("b", 2)] {
            let (id, titulo) = (id.to_owned(), "x".into());
            let a = Acta {
                id,
                titulo,
                empezo,
                ..Acta::default()
            };
            l.guardar(&a).unwrap();
        }
        let ids: Vec<_> = l.todas().into_iter().map(|a| a.id).collect();
        assert_eq!(ids, ["b", "a"]);
        l.borrar("a").unwrap();
        assert_eq!(l.todas().len(), 1);
        fs::remove_dir_all(casa).unwrap();
    }
}
