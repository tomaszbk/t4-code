//! Contra el Chromium de un servidor de prueba: `T4_HOME` con uno solo emparejado. Cada prueba usa
//! un hilo inventado propio y cierra sus pestañas al terminar.
//!
//!     T4_HOME=… cargo test -p t4 -- --ignored navegador

use std::path::PathBuf;
use std::time::{Duration, Instant};

use rune::{GesturePhase, Ime, Key, KeyEvent, Mods, PointerButton, WheelEvent};
use t3_wire::preview::{self, Controller, Input, Options, Preview, Tab};
use t3_wire::{Client, Session};

use super::sitio::{Cable, servir};
use crate::almacen::Almacen;
use crate::medir::{Banco, banco};
use crate::navegador::{DIRECCION, Estado, PAGINA, Pestana, Problema};
use crate::spec;
use t3_state::Link;
use t3_state::sidebar::ThreadKey;

const VENTANA: (f32, f32) = (1700.0, 900.0);

pub struct Prueba {
    pub rt: Banco,
    sesion: Session,
    pub hilo: ThreadKey,
}

impl Drop for Prueba {
    fn drop(&mut self) {
        if let Ok(c) = Client::connect(&self.sesion)
            && let Ok(l) = preview::list(&c, &self.hilo.thread)
        {
            for t in l.sessions {
                let _ = preview::close(&c, &self.hilo.thread, &t.tab_id);
            }
        }
    }
}

fn servidor() -> (String, Session) {
    let casa = std::env::var_os("T4_HOME").expect("falta T4_HOME");
    let s = Almacen::en(casa.into()).unwrap().servidores().unwrap();
    assert_eq!(s.len(), 1, "un solo servidor, el de prueba");
    (s[0].id.clone(), s[0].sesion())
}

impl Prueba {
    pub fn nueva() -> Self {
        Self::por(|s| s)
    }

    /// `camino` cambia por dónde se llega al servidor.
    pub fn por(camino: impl FnOnce(Session) -> Session) -> Self {
        let (entorno, sesion) = servidor();
        let hilo = ThreadKey {
            environment: entorno.as_str().into(),
            thread: format!("t4-prueba-{}", t3_wire::new_id()).as_str().into(),
        };
        let mut sp = spec();
        sp.size = VENTANA;
        sp.setup = Some(|s, avisar| {
            s.vista.setup(avisar.clone(), true);
            s.nav.con_avisador(avisar);
        });
        let mut rt = banco(sp, 2.0, 60.0).unwrap();
        let link = Link::open(camino(sesion.clone())).unwrap();
        let s = rt.state_mut();
        s.nav.vigilar(hilo.environment.clone(), link);
        s.nav.con_chromium.insert(entorno);
        s.nav.bajadas = std::env::temp_dir().join(format!("t4-{}", t3_wire::new_id()));
        s.poner_activo(hilo.clone());
        let mut p = Self { rt, sesion, hilo };
        p.correr(0.1);
        p
    }

    pub fn paso(&mut self) {
        self.rt.step_frame().unwrap();
        std::thread::sleep(Duration::from_millis(6));
    }

    pub fn correr(&mut self, segundos: f64) {
        let fin = Instant::now() + Duration::from_secs_f64(segundos);
        while Instant::now() < fin {
            self.paso();
        }
    }

    #[track_caller]
    pub fn hasta(&mut self, que: &str, listo: impl Fn(&Pestana) -> bool) {
        self.hasta_app(que, |rt| {
            let s = rt.state();
            s.navegador_a_la_vista()
                .and_then(|id| s.nav.pestana(id))
                .is_some_and(&listo)
        });
    }

    #[track_caller]
    pub fn hasta_app(&mut self, que: &str, listo: impl Fn(&Banco) -> bool) {
        let inicio = Instant::now();
        while !listo(&self.rt) {
            if inicio.elapsed() > Duration::from_secs(15) {
                let p = self.pestana();
                panic!(
                    "no llegó: {que}. Título {:?}, dirección {:?}, control {:?}, avisos {:?}, zoom {:?}",
                    self.titulo(),
                    p.map(Pestana::url),
                    p.and_then(Pestana::controla),
                    self.avisos(),
                    p.and_then(Pestana::tab).and_then(|t| t.zoom_factor),
                );
            }
            self.paso();
        }
    }

    pub fn pestana(&self) -> Option<&Pestana> {
        let s = self.rt.state();
        s.nav.pestana(s.navegador_a_la_vista()?)
    }

    pub fn id(&self) -> u64 {
        self.rt.state().navegador_a_la_vista().unwrap()
    }

    pub fn tab(&self) -> Tab {
        self.pestana().unwrap().tab().unwrap().clone()
    }

    pub fn titulo(&self) -> String {
        let t = self.pestana().and_then(Pestana::tab);
        t.map_or_else(String::new, |t| t.nav_status.title.clone())
    }

    pub fn avisos(&self) -> Vec<String> {
        let c = self.rt.state().nav.carteles.iter();
        c.map(|c| c.texto.clone()).collect()
    }

    #[track_caller]
    pub fn dice(&mut self, titulo: &str) {
        self.hasta(titulo, |p| {
            p.tab().is_some_and(|t| t.nav_status.title == titulo)
        });
    }

    /// La parte `n` del título que arma la página de 0D.
    #[track_caller]
    pub fn parte(&mut self, n: usize, dice: &str) {
        self.hasta(dice, |p| {
            p.tab()
                .is_some_and(|t| t.nav_status.title.split('|').nth(n).map(str::trim) == Some(dice))
        });
    }

    pub fn hay(&self, key: &str) -> bool {
        self.rt.runtime().find(key).is_some()
    }

    #[track_caller]
    pub fn clic(&mut self, key: &str) {
        assert!(self.hay(key), "no está {key}");
        self.rt.runtime_mut().click(key);
        self.paso();
    }

    pub fn tecla(&mut self, key: Key, mods: Mods) {
        let ev = KeyEvent { key, mods };
        self.rt.runtime_mut().key(ev.clone());
        self.paso();
        self.rt.runtime_mut().key_up(ev);
        self.paso();
    }

    pub fn escribir(&mut self, texto: &str) {
        for c in texto.chars() {
            self.tecla(Key::Text(c.into()), Mods::NONE);
        }
    }

    pub fn cmd(&mut self, c: char, shift: bool) {
        let mut m = Mods::NONE;
        (m.cmd, m.logo, m.shift) = (true, true, shift);
        self.tecla(Key::Command(c), m);
    }

    /// Lo que manda macOS con una tecla muerta: primero la marca, después la letra armada.
    pub fn componer(&mut self, marca: &str, queda: &str) {
        let rt = self.rt.runtime_mut();
        rt.ime(Ime::Preedit(
            marca.into(),
            Some((marca.len(), marca.len())),
            vec![],
        ));
        self.paso();
        assert!(self.hay("navegador-composicion"));
        let rt = self.rt.runtime_mut();
        rt.ime(Ime::Preedit(String::new(), None, vec![]));
        rt.ime(Ime::Commit(queda.into()));
        self.paso();
    }

    /// De un punto de la página a uno de la ventana.
    pub fn punto(&self, x: f32, y: f32) -> (f32, f32) {
        let sala = self.rt.state().nav.sala;
        (VENTANA.0 - sala.0 + x, VENTANA.1 - sala.1 + y)
    }

    pub fn en_pagina(&mut self, x: f32, y: f32) {
        let (x, y) = self.punto(x, y);
        let rt = self.rt.runtime_mut();
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        self.paso();
    }

    /// Abre la dirección como lo haría una persona, y espera la imagen y el control.
    #[track_caller]
    pub fn abrir(&mut self, url: &str) {
        self.rt.update(|s, tx| s.nueva_del_navegador(tx));
        self.correr(0.05);
        self.escribir(url);
        self.tecla(Key::Enter, Mods::NONE);
        self.lista();
    }

    #[track_caller]
    pub fn lista(&mut self) {
        self.hasta("la imagen y el control", |p| {
            p.en_control()
                && p.pintor.as_ref().is_some_and(|x| x.al_dia())
                && p.viva.as_ref().is_some_and(|v| v.pagina.0 > 0.0)
                && !p.cargando()
        });
        let id = self.id();
        self.rt.update(|s, tx| s.enfocar_navegador(id, tx));
        // Que llegue el tamaño del hueco.
        let sala = self.rt.state().nav.sala;
        self.hasta("el tamaño del hueco", |p| {
            p.viva
                .as_ref()
                .is_some_and(|v| v.pagina == (sala.0.floor(), sala.1.floor()))
        });
    }

    pub fn link(&self) -> Client {
        Client::connect(&self.sesion).unwrap()
    }
}

#[test]
#[ignore = "necesita un servidor de prueba"]
fn el_navegador_recibe_todo_el_teclado_y_el_mouse() {
    let mut p = Prueba::nueva();
    // La página de 0D necesita ancho.
    p.rt.update(|s, _| s.panel.ancho = 1000.0);
    p.abrir(&servir());

    p.en_pagina(200.0, 112.0);
    p.escribir("El ping");
    p.componer("¨", "ü");
    p.escribir("ino comi");
    p.componer("´", "ó");
    p.escribir(" ñandú");
    p.parte(1, "El pingüino comió ñandú");
    p.cmd('a', false);
    p.cmd('c', false);
    // Sin ventana, el portapapeles es uno en memoria y no el del sistema.
    p.correr(0.5);
    p.tecla(Key::Right, Mods::NONE);
    p.cmd('v', false);
    p.parte(1, "El pingüino comió ñandúEl pingüino comió ñandú");
    p.cmd('z', false);
    p.parte(1, "El pingüino comió ñandú");

    // Un select: lo dibuja T4.
    p.en_pagina(200.0, 285.0);
    p.hasta("el select", |p| {
        p.viva.as_ref().is_some_and(|v| v.menu.is_some())
    });
    p.correr(0.1);
    p.clic("opcion-1");
    p.parte(3, "Montevideo");

    // Un `confirm`.
    p.en_pagina(312.0, 24.0);
    p.hasta("el diálogo", |p| p.dialogo().is_some());
    p.correr(0.1);
    p.clic("dialogo-si");
    p.hasta("se aceptó", |p| {
        p.tab()
            .is_some_and(|t| t.nav_status.title.starts_with("confirmar: true"))
    });

    // Arrastre.
    let (x, y) = p.punto(90.0, 358.0);
    p.rt.runtime_mut().pointer_move(x, y);
    p.rt.runtime_mut().pointer_down(x, y);
    p.paso();
    for n in 1..=10 {
        p.rt.runtime_mut().pointer_move(x + n as f32 * 12.0, y);
        p.paso();
    }
    p.rt.runtime_mut().pointer_up(x + 120.0, y);
    p.parte(0, "soltado en 120px");

    // Un envión de trackpad: dedos y después inercia que se apaga.
    let (x, y) = p.punto(30.0, 600.0);
    let mut v = 40.0;
    while v > 0.5 {
        let w = WheelEvent::new(0.0, -v)
            .at(x, y)
            .phase(GesturePhase::Moved)
            .precise(true)
            .momentum(v < 30.0);
        p.rt.runtime_mut().wheel_event(w);
        p.paso();
        v *= 0.94;
    }
    p.hasta("se desplazó", |p| {
        let t = p.tab().unwrap().nav_status.title.clone();
        t.rsplit(" | ")
            .next()
            .and_then(|n| n.parse::<f32>().ok())
            .is_some_and(|n| n > 300.0)
    });
}

#[test]
#[ignore = "necesita un servidor de prueba"]
fn el_navegador_sube_baja_y_pide_clave() {
    let mut p = Prueba::nueva();
    let base = servir();
    p.abrir(&format!("{base}/archivos"));
    let carpeta = std::env::temp_dir().join(format!("t4-subir-{}", t3_wire::new_id()));
    std::fs::create_dir_all(&carpeta).unwrap();
    let (a, b) = (carpeta.join("a \"ñ\".txt"), carpeta.join("b.txt"));
    std::fs::write(&a, "uno").unwrap();
    std::fs::write(&b, "dos").unwrap();
    let pide = |p: &Pestana| p.viva.as_ref().is_some_and(|v| v.archivos.is_some());

    // Uno, con el diálogo de archivos. Sin ventana se lo contesta desde la prueba.
    p.en_pagina(60.0, 35.0);
    p.hasta("el pedido de archivo", pide);
    p.correr(0.1);
    p.clic("archivos-si");
    p.correr(0.1);
    p.rt.runtime_mut()
        .resolve_file_dialog(Some(a.clone()))
        .unwrap();
    // Así manda Chromium una comilla en el nombre.
    p.dice("subido: a %22ñ%22.txt=uno");
    // Varios.
    p.en_pagina(60.0, 75.0);
    p.hasta("el pedido de archivos", pide);
    p.correr(0.1);
    p.clic("archivos-si");
    p.correr(0.1);
    p.rt.runtime_mut()
        .resolve_file_dialog_files(Some(vec![a, b]))
        .unwrap();
    p.dice("subido: a %22ñ%22.txt=uno,b.txt=dos");
    // Cancelar deja que se pueda volver a pedir.
    p.en_pagina(60.0, 35.0);
    p.hasta("otro pedido", pide);
    p.correr(0.1);
    p.clic("archivos-no");
    p.correr(0.5);
    p.en_pagina(60.0, 35.0);
    p.hasta("el pedido después de cancelar", pide);
    p.correr(0.1);
    p.clic("archivos-no");
    p.correr(0.3);

    // Una descarga: avisa, y se guarda solo si se pide. La segunda no pisa a la primera.
    let bajadas: PathBuf = p.rt.state().nav.bajadas.clone();
    for espero in ["datos.txt", "datos (1).txt"] {
        p.en_pagina(60.0, 110.0);
        p.hasta_app("el aviso de descarga", |rt| {
            rt.state().nav.carteles.iter().any(|c| c.archivo.is_some())
        });
        assert!(!bajadas.join(espero).exists());
        p.correr(0.1);
        p.clic("cartel-guardar");
        p.hasta_app("se guardó", |_| bajadas.join(espero).exists());
        let texto = std::fs::read_to_string(bajadas.join(espero)).unwrap();
        assert_eq!(texto, "hola desde la página");
        p.hasta_app("lo dice", |rt| {
            let mut c = rt.state().nav.carteles.iter();
            c.any(|c| c.texto.starts_with("Saved "))
        });
    }

    // Usuario y clave.
    p.en_pagina(60.0, 150.0);
    p.hasta("pide la clave", |p| {
        p.dialogo().is_some_and(|d| d.kind == "auth")
    });
    p.correr(0.2);
    p.escribir("ana");
    p.clic("dialogo-clave");
    p.escribir("secreta");
    p.tecla(Key::Enter, Mods::NONE);
    p.dice("entró");
    assert!(p.pestana().unwrap().clave.text.is_empty());
    let _ = std::fs::remove_dir_all(carpeta);
    let _ = std::fs::remove_dir_all(bajadas);
}

#[test]
#[ignore = "necesita un servidor de prueba"]
fn el_navegador_atiende_prompt_popup_medio_y_atajos() {
    let mut p = Prueba::nueva();
    let base = servir();
    p.abrir(&format!("{base}/archivos"));
    // `prompt`: viene con su valor y el teclado va al campo.
    p.en_pagina(60.0, 235.0);
    p.hasta("el prompt", |p| p.dialogo().is_some());
    p.correr(0.2);
    assert_eq!(p.pestana().unwrap().respuesta.text, "Nadie");
    p.cmd('a', false);
    p.escribir("Ana");
    p.tecla(Key::Enter, Mods::NONE);
    p.dice("respuesta: Ana");
    // Y cancelado da null.
    p.en_pagina(60.0, 235.0);
    p.hasta("el prompt otra vez", |p| p.dialogo().is_some());
    p.correr(0.1);
    p.clic("dialogo-no");
    p.dice("respuesta: null");

    // El botón del medio.
    let (x, y) = p.punto(60.0, 275.0);
    p.rt.runtime_mut().button_down(x, y, PointerButton::Middle);
    p.paso();
    p.rt.runtime_mut().button_up(x, y, PointerButton::Middle);
    p.dice("medio: 1");

    // Un atajo que nadie más usa le llega a la página. Los de la app, no.
    p.cmd('s', false);
    p.dice("Cmd+S");
    p.cmd('b', false);
    assert!(p.rt.state().barra.oculta);
    p.cmd('f', false);
    assert!(p.avisos().iter().any(|a| a.contains("Find on page")));

    // Un enlace que abre otra pestaña: se ve sola, y al cerrarla vuelve a la primera.
    let primera = p.id();
    p.en_pagina(60.0, 190.0);
    p.hasta_app("la pestaña nueva", |rt| {
        rt.state()
            .navegador_a_la_vista()
            .is_some_and(|v| v != primera)
    });
    p.lista();
    p.cmd('w', false);
    assert_eq!(p.id(), primera);
    p.lista();

    // Cmd+L, otra dirección, atrás, adelante y recargar.
    p.cmd('l', false);
    p.escribir(&base);
    p.tecla(Key::Enter, Mods::NONE);
    p.hasta("la otra página", |p| {
        p.tab()
            .is_some_and(|t| t.nav_status.title == "Página de prueba de T4")
    });
    let url = format!("{base}/");
    assert_eq!(p.pestana().unwrap().direccion.text, *url);
    p.cmd('[', false);
    p.dice("archivos");
    p.hasta("puede ir adelante", |p| p.tab().unwrap().can_go_forward);
    p.cmd(']', false);
    p.hasta("adelante", |p| {
        p.tab()
            .is_some_and(|t| t.nav_status.title == "Página de prueba de T4")
    });
    p.lista();
    p.en_pagina(200.0, 112.0);
    p.escribir("x");
    p.hasta("escribió", |p| {
        p.tab().unwrap().nav_status.title.contains("| x |")
    });
    p.cmd('r', false);
    p.hasta("recargó", |p| {
        p.tab()
            .is_some_and(|t| t.nav_status.title == "Página de prueba de T4")
    });

    // El zoom, que va por otro camino.
    p.cmd('=', false);
    p.hasta("más grande", |p| p.tab().unwrap().zoom_factor == Some(1.1));
    p.cmd('0', false);
    p.hasta("como antes", |p| {
        p.tab().unwrap().zoom_factor.is_none_or(|z| z == 1.0)
    });
}

#[test]
#[ignore = "necesita un servidor de prueba"]
fn el_navegador_pregunta_antes_de_salir_y_se_puede_parar() {
    let mut p = Prueba::nueva();
    let base = servir();
    p.abrir(&format!("{base}/archivos"));
    p.en_pagina(60.0, 315.0);
    p.hasta("beforeunload", |p| {
        p.dialogo().is_some_and(|d| d.kind == "beforeunload")
    });
    p.correr(0.1);
    p.clic("dialogo-no");
    p.correr(0.5);
    assert!(p.pestana().unwrap().dialogo().is_none());
    assert!(p.pestana().unwrap().url().ends_with("/archivos"));

    // Una página que tarda: se ve que carga y Stop la corta.
    p.cmd('l', false);
    p.escribir(&format!("{base}/lenta"));
    p.tecla(Key::Enter, Mods::NONE);
    // La página vuelve a preguntar, y esta vez se acepta.
    p.hasta("beforeunload otra vez", |p| p.dialogo().is_some());
    p.correr(0.1);
    p.clic("dialogo-si");
    p.hasta("está cargando", |p| {
        p.tab().is_some() && p.cargando() && p.en_control()
    });
    assert!(p.hay("navegador-cargando"));
    // Que el pedido haya salido: antes de eso no hay nada que parar.
    p.correr(0.5);
    p.clic("navegador-parar");
    let inicio = Instant::now();
    p.hasta("paró", |p| !p.cargando());
    assert!(inicio.elapsed() < Duration::from_secs(3), "no la cortó");

    // Un puerto donde no hay nada.
    p.rt.update(|s, tx| s.nueva_del_navegador(tx));
    p.escribir("127.0.0.1:9");
    p.tecla(Key::Enter, Mods::NONE);
    p.hasta("la falla", |p| {
        p.tab().is_some_and(|t| t.nav_status.tag == "LoadFailed")
    });
    p.correr(0.1);
    assert!(p.hay("navegador-fallo") && p.hay("navegador-motivo"));
}

/// Otro cliente mirando la misma pestaña.
pub fn otro(p: &Prueba) -> Preview {
    let o = Options {
        max_width: 800,
        max_height: 600,
        quality: None,
        interactive: true,
    };
    Preview::connect(&p.sesion, &p.tab(), &o, |_| {}).unwrap()
}

#[test]
#[ignore = "necesita un servidor de prueba"]
fn el_control_se_toma_y_se_devuelve() {
    let mut p = Prueba::nueva();
    p.abrir(&format!("{}/archivos", servir()));
    let ajeno = otro(&p);
    p.correr(0.5);
    // Con el control de este lado, el otro no lo puede sacar.
    ajeno.send(&Input::TakeControl);
    p.correr(0.5);
    assert!(p.pestana().unwrap().en_control() && !ajeno.in_control());
    // Se devuelve y el otro lo toma: T4 lo dice y no deja sacárselo.
    p.clic("navegador-control");
    p.hasta("lo soltó", |p| !p.en_control());
    ajeno.send(&Input::TakeControl);
    p.hasta("lo tiene el otro", |p| {
        p.controla() == Some(Controller::AnotherViewer)
    });
    p.correr(0.1);
    p.rt.runtime_mut().click("navegador-control");
    p.correr(0.5);
    assert_eq!(
        p.pestana().unwrap().controla(),
        Some(Controller::AnotherViewer)
    );
    p.clic("navegador-recargar");
    assert!(p.avisos().iter().any(|a| a.contains("Another viewer")));
    // Lo suelta y ahora sí.
    ajeno.send(&Input::ReleaseControl);
    p.hasta("quedó libre", |p| {
        p.controla() == Some(Controller::Unclaimed)
    });
    p.correr(0.1);
    p.clic("navegador-control");
    p.hasta("lo tomó", Pestana::en_control);
}

#[test]
#[ignore = "necesita un servidor de prueba"]
fn el_navegador_vuelve_solo_despues_de_un_corte() {
    let mut cable = None;
    let mut p = Prueba::por(|s| {
        let destino = s.base().trim_start_matches("http://").to_owned();
        let (c, base) = Cable::tender(destino, Duration::ZERO);
        cable = Some(c);
        Session::new(&base, s.token().to_owned())
    });
    let cable = cable.unwrap();
    p.abrir(&format!("{}/archivos", servir()));
    let cuadros = p.pestana().unwrap().pintor.as_ref().unwrap().cuadros();
    cable.cortar();
    p.hasta("se dio cuenta", |p| p.viva.as_ref().unwrap().cortada);
    p.correr(0.05);
    // Mientras tanto queda a la vista lo último que se vio.
    assert!(p.hay(PAGINA) && !p.hay("navegador-estado"));
    let inicio = Instant::now();
    p.lista();
    assert!(
        inicio.elapsed() < Duration::from_secs(4),
        "tardó {:?}",
        inicio.elapsed()
    );
    p.hasta("un cuadro nuevo", |p| {
        p.pintor.as_ref().unwrap().cuadros() > cuadros
    });
    // Y sigue funcionando: también lo que llega por el otro canal.
    p.en_pagina(60.0, 235.0);
    p.hasta("el prompt", |p| p.dialogo().is_some());
    p.correr(0.1);
    p.clic("dialogo-si");
    p.dice("respuesta: Nadie");
}

#[test]
#[ignore = "necesita un servidor de prueba"]
fn la_calidad_sigue_al_enlace() {
    let mut cable = None;
    let mut p = Prueba::por(|s| {
        let destino = s.base().trim_start_matches("http://").to_owned();
        let (c, base) = Cable::tender(destino, Duration::from_millis(10));
        cable = Some(c);
        Session::new(&base, s.token().to_owned())
    });
    let cable = cable.unwrap();
    p.rt.update(|s, _| s.panel.ancho = 1000.0);
    p.abrir(&servir());
    let entorno = p.hilo.environment.clone();
    let nivel = |rt: &Banco| rt.state().nav.enlace(&entorno).unwrap().nivel();
    let usar = |p: &mut Prueba, segundos: f64| {
        let fin = Instant::now() + Duration::from_secs_f64(segundos);
        p.en_pagina(200.0, 112.0);
        while Instant::now() < fin {
            p.escribir("a");
            p.correr(0.25);
        }
        // Un respiro: cambiar la calidad es reconectar, y eso espera a que nadie esté escribiendo.
        p.correr(1.5);
    };
    usar(&mut p, 3.0);
    assert_eq!(nivel(&p.rt), 0, "en una línea rápida no baja");
    cable.velocidad(12);
    usar(&mut p, 5.0);
    assert!(
        nivel(&p.rt) > 0,
        "no bajó: {:?}",
        p.rt.state().nav.enlace(&entorno).as_deref()
    );
    p.lista();
    let bajo = nivel(&p.rt);
    cable.velocidad(0);
    for _ in 0..4 {
        if nivel(&p.rt) == bajo {
            usar(&mut p, 5.0);
        }
    }
    assert!(nivel(&p.rt) < bajo, "no volvió a subir");
    p.lista();
}

#[test]
#[ignore = "necesita un servidor de prueba"]
fn sin_el_panel_no_queda_nada_conectado() {
    let mut p = Prueba::nueva();
    p.abrir(&servir());
    let id = p.id();
    p.rt.update(|s, tx| s.abrir_panel(false, tx));
    p.correr(0.3);
    let s = p.rt.state();
    assert!(s.nav.pestana(id).unwrap().viva.is_none());
    // La página sigue en el servidor, sin que nadie la controle: el agente la puede usar.
    let c = p.link();
    assert_eq!(preview::list(&c, &p.hilo.thread).unwrap().sessions.len(), 1);
    // Al volver se ve lo último enseguida, y después lo nuevo.
    p.rt.update(|s, tx| s.abrir_panel(true, tx));
    p.correr(0.03);
    assert!(!p.hay("navegador-estado"));
    p.lista();
}

#[test]
#[ignore = "necesita un servidor de prueba"]
fn las_pestanas_de_afuera_aparecen_y_se_van() {
    let mut p = Prueba::nueva();
    let base = servir();
    let c = p.link();
    p.correr(0.5);
    let t = preview::open(&c, &p.hilo.thread, Some(&base)).unwrap();
    // Llegan también las de los otros hilos del servidor.
    let hilo = p.hilo.clone();
    let hay = move |rt: &Banco| rt.state().nav.pestanas.iter().any(|p| p.hilo == hilo);
    p.hasta_app("apareció", &hay);
    preview::close(&c, &p.hilo.thread, &t.tab_id).unwrap();
    p.hasta_app("se fue", |rt| !hay(rt));
}

#[test]
#[ignore = "necesita un servidor de prueba"]
fn los_servidores_locales_se_ofrecen() {
    let mut p = Prueba::nueva();
    let base = servir();
    let puerto: u16 = base.rsplit(':').next().unwrap().parse().unwrap();
    p.rt.update(|s, tx| s.nueva_del_navegador(tx));
    let e = p.hilo.environment.clone();
    p.hasta_app("el servidor local", |rt| {
        rt.state()
            .nav
            .servidores(&e)
            .iter()
            .any(|s| s.port == puerto)
    });
    // El de T3 no se ofrece.
    let propio: u16 = p.sesion.base().rsplit(':').next().unwrap().parse().unwrap();
    let hay = p.rt.state().nav.servidores(&e);
    assert!(hay.iter().all(|s| s.port != propio));
    let fila = format!("local-{puerto}");
    // Las otras pruebas abren y cierran servidores: la lista se mueve hasta que la fila entra.
    let inicio = Instant::now();
    while !p
        .rt
        .runtime()
        .find(&fila)
        .is_some_and(|c| c.1 < VENTANA.1 - 40.0)
    {
        assert!(
            inicio.elapsed() < Duration::from_secs(15),
            "no entra {fila}"
        );
        p.rt.update(|_, tx| tx.scroll_into_view(fila.as_str()));
        p.correr(0.1);
    }
    p.clic(&fila);
    p.lista();
}

#[test]
#[ignore = "necesita un servidor de prueba"]
fn sin_permiso_no_se_le_pide_nada_al_servidor() {
    let mut p = Prueba::nueva();
    p.rt.state_mut().nav.con_chromium.clear();
    p.rt.update(|s, tx| s.nueva_del_navegador(tx));
    p.correr(0.1);
    let mut foco = None;
    p.rt.update(|_, tx| foco = tx.focused().map(str::to_owned));
    assert_eq!(foco.as_deref(), Some(DIRECCION));
    p.escribir(&servir());
    p.tecla(Key::Enter, Mods::NONE);
    p.correr(1.0);
    assert!(matches!(p.pestana().unwrap().estado, Estado::Permiso(_)));
    let c = p.link();
    let hay = preview::list(&c, &p.hilo.thread).unwrap().sessions;
    assert!(hay.is_empty(), "se abrió sin permiso");
    p.clic("permiso-si");
    p.lista();
    // Que lo tiene se aprende al ver un cuadro.
    let e = p.hilo.environment.to_string();
    assert!(p.rt.state().nav.con_chromium.contains(&e));
    assert!(!matches!(
        p.pestana().unwrap().viva.as_ref().unwrap().problema,
        Some(Problema::Espera(_))
    ));
}
