use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rune::{AudioInputStream, Key, Mods};
use serde_json::json;
use t3_state::Link;
use t3_wire::Session;

use crate::dictado::{Fase, separado};
use crate::medir::Banco;
use crate::pruebas::{clic, cuadros, proyeccion};
use crate::pruebas_compositor::{abierta, con, escribir};

/// Un servidor que solo sabe de voz. Anota lo que le piden.
pub struct Falso {
    base: String,
    pedidos: Arc<Mutex<Vec<String>>>,
    pub tiene: Arc<AtomicBool>,
    pub anda: Arc<AtomicBool>,
}

impl Falso {
    pub fn nuevo(tiene: bool) -> Falso {
        let oye = TcpListener::bind("127.0.0.1:0").unwrap();
        let f = Falso {
            base: format!("http://{}", oye.local_addr().unwrap()),
            pedidos: Default::default(),
            tiene: Arc::new(AtomicBool::new(tiene)),
            anda: Arc::new(AtomicBool::new(true)),
        };
        let (pedidos, tiene, anda) = (f.pedidos.clone(), f.tiene.clone(), f.anda.clone());
        std::thread::spawn(move || {
            for c in oye.incoming().flatten() {
                let (pedidos, tiene, anda) = (pedidos.clone(), tiene.clone(), anda.clone());
                std::thread::spawn(move || atender(c, &pedidos, &tiene, &anda));
            }
        });
        f
    }

    pub fn pidieron(&self, que: &str) -> usize {
        let p = self.pedidos.lock().unwrap();
        p.iter().filter(|p| p.contains(que)).count()
    }
}

fn atender(
    c: std::net::TcpStream,
    pedidos: &Mutex<Vec<String>>,
    tiene: &AtomicBool,
    anda: &AtomicBool,
) {
    let mut lee = BufReader::new(c.try_clone().unwrap());
    let mut linea = String::new();
    lee.read_line(&mut linea).unwrap();
    let mut largo = 0;
    loop {
        let mut h = String::new();
        if lee.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
            break;
        }
        if let Some(n) = h.to_lowercase().strip_prefix("content-length:") {
            largo = n.trim().parse().unwrap();
        }
    }
    let mut cuerpo = vec![0; largo];
    lee.read_exact(&mut cuerpo).unwrap();
    if !linea.contains("/api/voice") {
        return;
    }
    pedidos.lock().unwrap().push(linea.clone());
    let puesto = tiene.load(Ordering::SeqCst);
    let m = json!({
        "id": crate::dictado::MODELO, "name": "Parakeet Ultra", "size": 740_363_168u64,
        "languages": ["en", "es"], "state": if puesto { "installed" } else { "downloadable" },
    });
    let r = if linea.contains("/status") {
        json!({ "supported": true, "state": if puesto { "ready" } else { "missing-model" } })
    } else if linea.contains("/transcribe") {
        json!({ "text": "hola che" })
    } else {
        if linea.contains("/download") {
            tiene.store(true, Ordering::SeqCst);
        }
        json!({ "models": [m] })
    };
    let bien = anda.load(Ordering::SeqCst) || !linea.contains("/transcribe");
    let estado = if bien { "200 OK" } else { "500 Error" };
    let r = r.to_string();
    let mut c = c;
    let _ = write!(
        c,
        "HTTP/1.1 {estado}\r\nconnection: close\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{r}",
        r.len()
    );
}

/// Un micrófono por el que ya entró medio segundo.
fn con_voz(c: rune::AudioInputConfig) -> Result<AudioInputStream, rune::AudioInputError> {
    let (mic, da) = AudioInputStream::open_synthetic(c)?;
    da.push_sine(220.0, 0.5, 8_000);
    Ok(mic)
}

pub fn banco(f: &Falso) -> Banco {
    let mut rt = abierta(proyeccion("h", json!([])));
    let link = Link::open(Session::new(&f.base, "x".into())).unwrap();
    rt.update(|s, _| {
        let e = s.activo.as_ref().unwrap().environment.clone();
        s.enlaces.insert(e, link);
        s.dictado.abrir = con_voz;
    });
    cuadros(&mut rt, 2);
    rt
}

fn hasta(rt: &mut Banco, que: &str, listo: impl Fn(&Fase) -> bool) {
    let limite = Instant::now() + Duration::from_secs(20);
    while !listo(&rt.state().dictado.fase) {
        assert!(Instant::now() < limite, "no llegó a {que}");
        std::thread::sleep(Duration::from_millis(5));
        rt.update(|_, tx| tx.request_poll());
        cuadros(rt, 1);
    }
}

fn atajo(rt: &mut Banco) {
    let mods = Mods {
        cmd: true,
        shift: true,
        ..Mods::default()
    };
    con(rt, Key::Command('d'), mods);
}

fn texto(rt: &Banco) -> String {
    rt.state().escrito().texto.text.clone()
}

#[test]
fn se_separa_de_lo_que_tiene_al_lado() {
    for (antes, despues, queda) in [
        ("", "", "hola"),
        ("che", "", " hola"),
        ("che ", "", "hola"),
        ("(", ")", "hola"),
        ("che", "vos", " hola "),
        ("che", ", vos", " hola"),
    ] {
        assert_eq!(separado(antes, "hola", despues), queda, "{antes}|{despues}");
    }
}

#[test]
fn lo_dicho_queda_en_el_borrador_y_no_se_manda() {
    let f = Falso::nuevo(true);
    let mut rt = banco(&f);
    escribir(&mut rt, "bueno");
    clic(&mut rt, "dictar");
    hasta(&mut rt, "grabar", |f| matches!(f, Fase::Grabando(_)));
    atajo(&mut rt);
    hasta(&mut rt, "terminar", |f| matches!(f, Fase::Quieto));
    assert_eq!(texto(&rt), "bueno hola che");
    assert!(rt.state().escrito().envios.is_empty());
}

#[test]
fn mandar_mientras_se_dicta_manda_lo_dicho() {
    let f = Falso::nuevo(true);
    let mut rt = banco(&f);
    clic(&mut rt, "dictar");
    hasta(&mut rt, "grabar", |f| matches!(f, Fase::Grabando(_)));
    clic(&mut rt, "enviar");
    hasta(&mut rt, "terminar", |f| matches!(f, Fase::Quieto));
    assert_eq!(texto(&rt), "");
    assert_eq!(rt.state().escrito().envios[0].texto, "hola che");
}

#[test]
fn escape_tira_lo_grabado_sin_transcribirlo() {
    let f = Falso::nuevo(true);
    let mut rt = banco(&f);
    clic(&mut rt, "dictar");
    hasta(&mut rt, "grabar", |f| matches!(f, Fase::Grabando(_)));
    con(&mut rt, Key::Escape, Mods::default());
    assert!(matches!(rt.state().dictado.fase, Fase::Quieto));
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!((texto(&rt).as_str(), f.pidieron("/transcribe")), ("", 0));
}

#[test]
fn si_falla_se_prueba_otra_vez_con_el_mismo_audio() {
    let f = Falso::nuevo(true);
    f.anda.store(false, Ordering::SeqCst);
    let mut rt = banco(&f);
    clic(&mut rt, "dictar");
    hasta(&mut rt, "grabar", |f| matches!(f, Fase::Grabando(_)));
    clic(&mut rt, "dictar");
    let falla = |f: &Fase| matches!(f, Fase::Falla { audio: Some(_), .. });
    hasta(&mut rt, "fallar", falla);
    f.anda.store(true, Ordering::SeqCst);
    clic(&mut rt, "dictado-otra-vez");
    hasta(&mut rt, "terminar", |f| matches!(f, Fase::Quieto));
    assert_eq!(texto(&rt), "hola che");
}

#[test]
fn sin_modelo_lo_ofrece_y_no_baja_nada_hasta_que_se_lo_piden() {
    let f = Falso::nuevo(false);
    let mut rt = banco(&f);
    clic(&mut rt, "dictar");
    hasta(&mut rt, "ofrecer", |f| matches!(f, Fase::Ofrece(_)));
    assert_eq!(f.pidieron("/download"), 0);
    clic(&mut rt, "dictado-bajar");
    hasta(&mut rt, "bajar", |f| matches!(f, Fase::Aviso(..)));
    assert_eq!((f.pidieron("/download"), f.pidieron("/select")), (1, 1));
}

/// Las muestras de un WAV de 16 kHz y un canal.
pub fn wav(ruta: &std::path::Path) -> Vec<f32> {
    let wav = std::fs::read(ruta).unwrap();
    let datos = wav.windows(4).position(|w| w == b"data").unwrap() + 8;
    let entero = |b: &[u8; 2]| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0;
    wav[datos..].as_chunks().0.iter().map(entero).collect()
}

/// Contra un T3 de verdad con su modelo ya bajado: `T4_HOME`, y `T4_VOZ`, un WAV de 16 kHz con lo que
/// se dice en `T4_VOZ_DICE`. El micrófono es ese archivo.
#[test]
#[ignore = "necesita un servidor de prueba con modelo de voz"]
fn se_dicta_con_un_modelo_de_verdad() {
    fn el_archivo(c: rune::AudioInputConfig) -> Result<AudioInputStream, rune::AudioInputError> {
        let (mic, da) = AudioInputStream::open_synthetic(c)?;
        let pcm = wav(std::env::var_os("T4_VOZ").expect("falta T4_VOZ").as_ref());
        pcm.chunks(320)
            .for_each(|c| assert_eq!(da.push_samples(c), c.len()));
        Ok(mic)
    }
    let casa = std::env::var_os("T4_HOME").expect("falta T4_HOME");
    let s = crate::almacen::Almacen::en(casa.into()).unwrap();
    let sesion = s.servidores().unwrap()[0].sesion();
    let mut rt = abierta(proyeccion("h", json!([])));
    rt.update(|s, _| {
        let e = s.activo.as_ref().unwrap().environment.clone();
        s.enlaces.insert(e, Link::open(sesion).unwrap());
        s.dictado.abrir = el_archivo;
    });
    for _ in 0..2 {
        rt.update(|s, _| s.escrito_mut().texto.clear());
        clic(&mut rt, "dictar");
        hasta(&mut rt, "grabar", |f| matches!(f, Fase::Grabando(_)));
        let desde = Instant::now();
        clic(&mut rt, "dictar");
        hasta(&mut rt, "terminar", |f| matches!(f, Fase::Quieto));
        println!("{:?}: {}", desde.elapsed(), texto(&rt));
        assert_eq!(texto(&rt), std::env::var("T4_VOZ_DICE").unwrap());
    }
}

/// `T4_CAPTURAS=carpeta`: el micrófono y lo que flota arriba, en cada paso.
#[test]
#[ignore = "guarda capturas"]
fn capturas_de_dictado() {
    use crate::devices_pruebas::guardar_foto;
    fn hablando(c: rune::AudioInputConfig) -> Result<AudioInputStream, rune::AudioInputError> {
        let (mic, da) = AudioInputStream::open_synthetic(c)?;
        for n in 0..40u32 {
            let fuerza = 0.04 + 0.3 * (n as f32 * 0.9).sin().abs() * (n as f32 * 0.31).cos().abs();
            da.push_sine(200.0, fuerza, 800);
        }
        Ok(mic)
    }
    let f = Falso::nuevo(false);
    let mut rt = banco(&f);
    rt.update(|s, _| {
        s.dictado.abrir = hablando;
        s.servidores = vec![("e".into(), "Laptop".into())];
    });
    guardar_foto(&mut rt, "dictado-quieto");
    clic(&mut rt, "dictar");
    hasta(&mut rt, "ofrecer", |f| matches!(f, Fase::Ofrece(_)));
    guardar_foto(&mut rt, "dictado-ofrece");
    let Fase::Ofrece(o) = &rt.state().dictado.fase else {
        unreachable!()
    };
    let o = o.clone();
    rt.update(move |s, _| s.dictado.fase = Fase::Bajando(o, 0.42));
    guardar_foto(&mut rt, "dictado-baja");
    rt.update(|s, _| s.dictado.fase = Fase::Quieto);
    f.tiene.store(true, Ordering::SeqCst);
    clic(&mut rt, "dictar");
    hasta(&mut rt, "grabar", |f| matches!(f, Fase::Grabando(_)));
    guardar_foto(&mut rt, "dictado-graba");
    rt.update(|s, _| {
        s.dictado.fase = Fase::Falla {
            dice: "T4 can't use the microphone.".into(),
            audio: None,
            permiso: true,
        }
    });
    guardar_foto(&mut rt, "dictado-permiso");
}

/// El micrófono de Rune va detrás de una opción de compilación: sin ella dice siempre que no hay permiso.
#[test]
#[cfg(target_os = "macos")]
fn esta_compilado_el_microfono_de_la_mac() {
    assert!(rune::Recorder::supported());
}
