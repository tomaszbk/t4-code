//! Lo que el panel y el navegador recuerdan entre una vez y otra: `panel.json`, al lado de lo que
//! guarda [`Almacen`]. Tiene direcciones visitadas, así que solo lo lee quien lo escribió.

use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use rune::Waker;
use serde::{Deserialize, Serialize};

use crate::almacen::Almacen;
use crate::app::App;
use crate::cambios::Ajustes;
use crate::navegador::Reciente;
use crate::panel::Panel;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Guardado {
    ancho: Option<f32>,
    /// Los enlaces del chat se abren en el navegador integrado. Como T3, de fábrica no.
    enlaces_adentro: bool,
    /// Los servidores donde ya anduvo el navegador integrado.
    con_chromium: Vec<String>,
    /// Las últimas páginas que se abrieron ahí.
    recientes: Vec<Reciente>,
    cambios: Ajustes,
    archivos: crate::carpeta::Ajustes,
}

fn ruta(a: &Almacen) -> PathBuf {
    a.copias().with_file_name("panel.json")
}

/// Lo que no se entiende vale como si no estuviera.
fn leer(ruta: &Path) -> Guardado {
    let b = fs::read(ruta).unwrap_or_default();
    serde_json::from_slice(&b).unwrap_or_default()
}

/// Entero o nada.
fn escribir(ruta: &Path, g: &Guardado) -> io::Result<()> {
    let nuevo = ruta.with_extension(format!("{}.new", t3_wire::new_id()));
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&nuevo)?;
    f.write_all(&serde_json::to_vec_pretty(g)?)?;
    fs::rename(&nuevo, ruta)
}

impl App {
    pub fn leer_panel(&mut self, a: &Almacen, avisar: Waker) {
        let g = leer(&ruta(a));
        self.panel = Panel::nuevo(g.ancho);
        self.nav.con_avisador(avisar);
        self.nav.enlaces_adentro = g.enlaces_adentro;
        self.nav.con_chromium = g.con_chromium.into_iter().collect();
        self.nav.recientes = g.recientes;
        self.cambios.ajustes = g.cambios;
        self.carpeta.ajustes = g.archivos;
    }

    pub fn guardar_panel(&self, a: &Almacen) {
        let mut con_chromium: Vec<String> = self.nav.con_chromium.iter().cloned().collect();
        con_chromium.sort();
        let g = Guardado {
            ancho: Some(self.panel.ancho),
            enlaces_adentro: self.nav.enlaces_adentro,
            con_chromium,
            recientes: self.nav.recientes.clone(),
            cambios: self.cambios.ajustes.clone(),
            archivos: self.carpeta.ajustes.clone(),
        };
        let ruta = ruta(a);
        // Fuera del hilo de la interfaz: espera al disco.
        std::thread::spawn(move || {
            if let Err(e) = escribir(&ruta, &g) {
                eprintln!("t4: could not save the panel state: {e}");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn va_y_vuelve_y_queda_privado() {
        let raiz = std::env::temp_dir().join(format!("t4-panel-{}", t3_wire::new_id()));
        let r = ruta(&Almacen::en(raiz.clone()).unwrap());
        assert_eq!(leer(&r), Guardado::default());
        let g = Guardado {
            ancho: Some(700.0),
            con_chromium: vec!["e1".into()],
            ..Guardado::default()
        };
        escribir(&r, &g).unwrap();
        assert_eq!(leer(&r), g);
        assert_eq!(
            fs::metadata(&r).unwrap().permissions().mode() & 0o777,
            0o600
        );
        fs::write(&r, "{rota").unwrap();
        assert_eq!(leer(&r), Guardado::default());
        fs::remove_dir_all(raiz).unwrap();
    }
}
