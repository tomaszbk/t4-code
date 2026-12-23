//! Una fila por aparato en Devices, con las conexiones que tiene cada uno.
//!
//! Un mismo aparato entra por varios lados (T3, T4, Eco) y cada uno lo llama distinto. Solo se junta lo
//! que se sabe que es el mismo, o lo que dijo la persona. Las apps que no se sabe de quién son quedan
//! aparte, a la vista: nadie que pueda entrar se esconde.

use std::sync::Arc;

use rune::Tx;
use serde::{Deserialize, Serialize};
use t3_actions::devices::DeviceKind;

use crate::app::App;
use crate::devices::{Devices, Equipo, Estado};

/// Cómo una app se presenta cuando entró por el enlace de otra PC (`PeerClientPairing.ts`).
const VIA: &str = " \u{b7} via ";

/// Lo que dijo la persona, por el id de cada fila de [`Equipo`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Dichos {
    /// Son el mismo aparato.
    pub juntos: Vec<(String, String)>,
    /// No son del aparato en el que se los puso.
    pub aparte: Vec<String>,
}

/// Un aparato, con todo lo que se sabe de él.
#[derive(Clone, Debug, PartialEq)]
pub struct Aparato {
    pub id: Arc<str>,
    pub nombre: String,
    pub clase: DeviceKind,
    pub estado: Estado,
    pub visto: Option<i64>,
    pub vence: Option<i64>,
    /// La primera es la que le da el nombre.
    pub partes: Vec<Equipo>,
}

impl Aparato {
    /// Una app o un agente que puede entrar, y no se sabe desde qué aparato.
    pub fn suelto(&self) -> bool {
        matches!(self.clase, DeviceKind::App | DeviceKind::Agent)
    }

    /// Por dónde está conectado, sin repetir.
    pub fn vias(&self) -> Vec<&'static str> {
        let mut todas = Vec::new();
        for c in self.partes.iter().flat_map(|p| &p.conexiones) {
            if !todas.contains(&c.via) {
                todas.push(c.via);
            }
        }
        todas
    }

    /// El permiso, si es el mismo por todos lados.
    pub fn nivel(&self) -> Option<&'static str> {
        let mut todos = self.partes.iter().flat_map(|p| &p.conexiones);
        let primero = todos.next()?.nivel;
        primero.filter(|_| todos.all(|c| c.nivel == primero))
    }
}

/// El nombre sin espacios, signos ni mayúsculas: `Ana MacBook Air` y `macbookair` se comparan así.
fn pelado(nombre: &str) -> String {
    let letras = nombre.chars().filter(|l| l.is_alphanumeric());
    letras.flat_map(char::to_lowercase).collect()
}

fn es_pc(e: &Equipo) -> bool {
    matches!(e.clase, DeviceKind::ThisComputer | DeviceKind::Computer)
}

fn es_de_eco(e: &Equipo) -> bool {
    e.id.starts_with("eco:")
}

/// El único que cumple. Con dos no se sabe cuál es.
fn unico(equipos: &[Equipo], es: impl Fn(&Equipo) -> bool) -> Option<usize> {
    let mut todos = equipos.iter().enumerate().filter(|(_, e)| es(e));
    let (n, _) = todos.next()?;
    todos.next().is_none().then_some(n)
}

fn es_movil(e: &Equipo) -> bool {
    matches!(e.clase, DeviceKind::Phone | DeviceKind::Tablet)
}

/// De qué aparato se sabe que es, sin preguntar.
fn dueno(equipos: &[Equipo], e: &Equipo) -> Option<usize> {
    if e.app_local {
        return unico(equipos, |o| o.clase == DeviceKind::ThisComputer);
    }
    // Entran desde el mismo lugar.
    let puede = |o: &Equipo| match e.clase {
        DeviceKind::App | DeviceKind::Agent => es_pc(o) || es_movil(o),
        DeviceKind::Phone | DeviceKind::Tablet => es_movil(o),
        _ => es_de_eco(e) && es_pc(o),
    };
    let junto = |o: &Equipo| {
        let comparten = o.direcciones.iter().any(|d| e.direcciones.contains(d));
        comparten && o.id != e.id && !es_de_eco(o) && puede(o)
    };
    if let Some(n) = equipos.iter().position(junto) {
        return Some(n);
    }
    if e.clase == DeviceKind::App
        && let Some((_, pc)) = e.nombre.rsplit_once(VIA)
    {
        return unico(equipos, |o| {
            es_pc(o) && !es_de_eco(o) && pelado(&o.nombre) == pelado(pc)
        });
    }
    if es_de_eco(e) {
        // Eco usa el nombre de la PC en la red, y T3 el que se le puso.
        let suyo = pelado(&e.nombre);
        let entera = |o: &Equipo| {
            let mut palabras = o.nombre.split(|l: char| !l.is_alphanumeric());
            palabras.any(|p| pelado(p) == suyo)
        };
        return unico(equipos, |o| {
            let parecido = suyo.len() >= 6 && pelado(&o.nombre).contains(&suyo);
            es_pc(o) && !es_de_eco(o) && !suyo.is_empty() && (parecido || entera(o))
        });
    }
    None
}

/// Junta las filas de un mismo aparato. El orden es el de `equipos`, con las sueltas al final.
pub fn juntar(equipos: Vec<Equipo>, dichos: &Dichos) -> Vec<Aparato> {
    let mut de: Vec<usize> = (0..equipos.len()).collect();
    fn cabeza(de: &[usize], mut n: usize) -> usize {
        while de[n] != n {
            n = de[n];
        }
        n
    }
    let mut unir = |a: usize, b: usize| {
        let (a, b) = (cabeza(&de, a), cabeza(&de, b));
        de[a.max(b)] = a.min(b);
    };
    for (n, e) in equipos.iter().enumerate() {
        if !dichos.aparte.iter().any(|x| **x == *e.id)
            && let Some(pc) = dueno(&equipos, e)
        {
            unir(n, pc);
        }
    }
    let lugar = |id: &str| equipos.iter().position(|e| *e.id == *id);
    for (a, b) in &dichos.juntos {
        if let (Some(a), Some(b)) = (lugar(a), lugar(b)) {
            unir(a, b);
        }
    }
    let cabezas: Vec<usize> = (0..equipos.len()).map(|n| cabeza(&de, n)).collect();
    let mut aparatos: Vec<(usize, Aparato)> = Vec::new();
    for (e, cual) in equipos.into_iter().zip(cabezas) {
        match aparatos.iter_mut().find(|a| a.0 == cual) {
            Some((_, a)) => a.sumar(e),
            None => aparatos.push((cual, Aparato::de(e))),
        }
    }
    let mut todos: Vec<Aparato> = aparatos.into_iter().map(|a| a.1).collect();
    todos.sort_by_key(Aparato::suelto);
    todos
}

/// Con dos conexiones, lo que se cuenta del aparato es la que mejor anda.
fn orden(e: Estado) -> u8 {
    match e {
        Estado::Conectado => 0,
        Estado::ConProblemas => 1,
        Estado::Conectando => 2,
        Estado::Vencido => 3,
        Estado::SinConexion => 4,
        Estado::Vinculado => 5,
    }
}

impl Aparato {
    fn de(e: Equipo) -> Self {
        Self {
            id: e.id.clone(),
            nombre: e.nombre.clone(),
            clase: e.clase,
            estado: e.estado,
            visto: e.visto,
            vence: e.vence,
            partes: vec![e],
        }
    }

    fn sumar(&mut self, e: Equipo) {
        // Una app que se dijo que es de un teléfono: el aparato es el teléfono.
        if self.suelto() && !matches!(e.clase, DeviceKind::App | DeviceKind::Agent) {
            self.clase = e.clase;
            self.nombre.clone_from(&e.nombre);
        }
        if orden(e.estado) < orden(self.estado) {
            self.estado = e.estado;
        }
        self.visto = self.visto.max(e.visto);
        self.vence = self.vence.into_iter().chain(e.vence).min();
        self.partes.push(e);
    }
}

impl App {
    /// La fila de un aparato: se abre, o se cierra.
    pub fn tocar_aparato(&mut self, id: &Arc<str>, tx: &mut Tx) {
        self.eco.permitiendo = false;
        self.devices.sacando = None;
        self.devices.igualando = None;
        self.eco.abierta = None;
        self.devices.abierto = match self.devices.abierto.as_ref() == Some(id) {
            true => None,
            false => Some(id.clone()),
        };
        self.abrir_su_eco();
        tx.request_poll();
    }

    /// Lo de Eco se pregunta mientras se ve.
    fn abrir_su_eco(&mut self) {
        let abierto = self.devices.abierto.as_ref();
        let aparato = self
            .devices
            .aparatos
            .iter()
            .find(|a| Some(&a.id) == abierto);
        let de_eco = aparato.and_then(|a| a.partes.iter().find(|p| p.eco.is_some()));
        self.eco.abierta = de_eco.map(|p| p.id.clone());
    }

    /// `uno` y `otro` son el mismo aparato.
    pub fn igualar(&mut self, uno: &Arc<str>, otro: &Arc<str>, tx: &mut Tx) {
        let d = &mut self.devices;
        d.igualando = None;
        d.dichos.juntos.push((uno.to_string(), otro.to_string()));
        self.rearmar_aparatos();
        // Sigue abierto el que quedó con los dos.
        let con_los_dos = |a: &&Aparato| a.partes.iter().any(|p| p.id == *uno);
        let aparato = self.devices.aparatos.iter().find(con_los_dos);
        self.devices.abierto = aparato.map(|a| a.id.clone());
        self.abrir_su_eco();
        self.anotar(tx);
        tx.request_poll();
    }

    /// Esa conexión no es de ese aparato.
    pub fn separar(&mut self, id: &Arc<str>, tx: &mut Tx) {
        let d = &mut self.devices.dichos;
        d.juntos.retain(|(a, b)| **a != **id && **b != **id);
        if !d.aparte.iter().any(|x| **x == **id) {
            d.aparte.push(id.to_string());
        }
        self.rearmar_aparatos();
        self.abrir_su_eco();
        self.anotar(tx);
        tx.request_poll();
    }

    pub fn rearmar_aparatos(&mut self) {
        self.devices.rearmar();
    }
}

impl Devices {
    pub fn rearmar(&mut self) {
        self.aparatos = juntar(self.equipos.clone(), &self.dichos);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::Conexion;

    fn uno(id: &str, nombre: &str, clase: DeviceKind) -> Equipo {
        Equipo {
            id: id.into(),
            nombre: nombre.into(),
            clase,
            estado: Estado::SinConexion,
            conexiones: vec![Conexion {
                via: crate::devices::via(nombre),
                estado: Estado::SinConexion,
                nivel: Some("Full access"),
                sentido: "",
            }],
            visto: None,
            vence: None,
            de_la_app: false,
            app_local: false,
            enlazada: false,
            direcciones: vec![],
            eco: None,
        }
    }

    /// Tres computadoras y un teléfono que entran por diez lados.
    fn casa() -> Vec<Equipo> {
        use DeviceKind as C;
        let mut v = vec![
            uno("mac", "Ana's MacBook Pro", C::ThisComputer),
            uno("air", "Ana MacBook Air", C::Computer),
            uno("asus", "ana-asus", C::Computer),
            uno("s1", "T3 Code Desktop", C::App),
            uno("s2", "T3 Code Desktop \u{b7} via Ana MacBook Air", C::App),
            uno("s3", "T3 Code Desktop", C::App),
            uno("tel", "Phone", C::Phone),
            uno("t4", "T4 phone", C::App),
            uno("eco:1", "macbookair", C::Computer),
            uno("eco:2", "linux-box", C::Computer),
        ];
        v[3].app_local = true;
        v[8].estado = Estado::Conectado;
        v
    }

    fn ver(a: &[Aparato]) -> Vec<(&str, Vec<&str>)> {
        a.iter()
            .map(|a| (&*a.id, a.partes.iter().map(|p| &*p.id).collect()))
            .collect()
    }

    #[test]
    fn solo_se_junta_lo_que_se_sabe() {
        let mut dichos = Dichos::default();
        let a = juntar(casa(), &dichos);
        assert_eq!(
            ver(&a),
            [
                ("mac", vec!["mac", "s1"]),
                ("air", vec!["air", "s2", "eco:1"]),
                ("asus", vec!["asus"]),
                ("tel", vec!["tel"]),
                ("eco:2", vec!["eco:2"]),
                // Se llama igual que la de esta PC, y no lo es. Va aparte, a la vista.
                ("s3", vec!["s3"]),
                ("t4", vec!["t4"]),
            ]
        );
        assert_eq!(a[1].estado, Estado::Conectado);
        assert!(a[5].suelto() && a[6].suelto() && !a[4].suelto());

        // Lo que falta lo dice la persona, en cualquier orden.
        dichos.juntos.push(("t4".into(), "tel".into()));
        dichos.juntos.push(("asus".into(), "eco:2".into()));
        dichos.aparte.push("eco:1".into());
        let a = juntar(casa(), &dichos);
        assert_eq!(
            ver(&a),
            [
                ("mac", vec!["mac", "s1"]),
                ("air", vec!["air", "s2"]),
                ("asus", vec!["asus", "eco:2"]),
                ("tel", vec!["tel", "t4"]),
                ("eco:1", vec!["eco:1"]),
                ("s3", vec!["s3"]),
            ]
        );
    }

    #[test]
    fn el_que_entra_desde_el_mismo_lugar_es_el_mismo() {
        let mut v = casa();
        let en = |e: &mut Equipo, d: &[&str]| {
            e.direcciones = d.iter().map(|d| (*d).to_owned()).collect();
        };
        en(&mut v[2], &["100.0.0.3", "192.168.1.40"]);
        en(&mut v[6], &["100.0.0.9"]);
        en(&mut v[7], &["100.0.0.9"]);
        en(&mut v[9], &["192.168.1.40"]);
        // Este nombre es una palabra del de la PC.
        v.push(uno("eco:3", "pro", DeviceKind::Computer));
        let a = juntar(v.clone(), &Dichos::default());
        assert_eq!(
            ver(&a),
            [
                ("mac", vec!["mac", "s1", "eco:3"]),
                ("air", vec!["air", "s2", "eco:1"]),
                ("asus", vec!["asus", "eco:2"]),
                ("tel", vec!["tel", "t4"]),
                ("s3", vec!["s3"]),
            ]
        );
        // Un teléfono que entra con dos apps sigue siendo uno, y no es la PC que está al lado.
        v.push(uno("tel2", "T4", DeviceKind::Phone));
        en(&mut v[11], &["100.0.0.9"]);
        v.push(uno("tel3", "Other", DeviceKind::Phone));
        en(&mut v[12], &["192.168.1.40"]);
        let a = juntar(v, &Dichos::default());
        let partes = |id: &str| a.iter().find(|a| *a.id == *id).unwrap().partes.len();
        assert_eq!([partes("tel"), partes("tel3"), partes("asus")], [3, 1, 2]);
    }

    #[test]
    fn nadie_se_pierde_ni_con_dos_iguales() {
        let mut v = casa();
        v.push(uno("air2", "Otra MacBook Air", DeviceKind::Computer));
        v.push(uno("air3", "Ana MacBook Air", DeviceKind::Computer));
        let total = v.len();
        let dichos = Dichos {
            // Uno que ya no está no molesta, ni una vuelta en círculo.
            juntos: vec![
                ("air".into(), "se-fue".into()),
                ("tel".into(), "t4".into()),
                ("t4".into(), "tel".into()),
            ],
            aparte: vec![],
        };
        let a = juntar(v, &dichos);
        assert_eq!(a.iter().map(|a| a.partes.len()).sum::<usize>(), total);
        // Con dos que podrían ser, no se elige ninguna.
        let solo = |id: &str| a.iter().any(|a| *a.id == *id && a.partes.len() == 1);
        assert!(solo("eco:1") && solo("s2"));
    }
}
