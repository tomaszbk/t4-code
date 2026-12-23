use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use rune::Key;
use t3_state::Link;
use t4_reunion::{Libreta, Quien};

use crate::almacen::Almacen;
use crate::dictado::Fase;
use crate::dictado_pruebas::{Falso, banco, wav};
use crate::medir::Banco;
use crate::pruebas::{clic, cuadros, hay, tecla};
use crate::reunion::{Falla, Fuentes, Paso, Traba};

const SEGUNDO: usize = 16_000;

/// Dos grabaciones que corren más rápido que el reloj: cada lectura son dos segundos.
fn cinta(mio: Vec<f32>, ellos: Vec<f32>) -> Fuentes {
    fn lee(de: Vec<f32>) -> impl FnMut(&mut Vec<f32>) {
        let mut en = 0;
        move |sale| {
            let hasta = en + 2 * SEGUNDO;
            sale.extend((en..hasta).map(|n| de.get(n).copied().unwrap_or(0.0)));
            en = hasta;
        }
    }
    let mut van = 0;
    Fuentes {
        mic: Box::new(lee(mio)),
        sistema: Ok(Box::new(lee(ellos))),
        van: Box::new(move || {
            van += 2_000;
            van
        }),
    }
}

/// Se habla entre estos segundos.
fn tono(desde: usize, hasta: usize) -> Vec<f32> {
    let suena = |n: usize| (desde * SEGUNDO..hasta * SEGUNDO).contains(&n);
    let punto = |n: usize| {
        if suena(n) {
            (n as f32 * 0.1).sin() * 0.2
        } else {
            0.0
        }
    };
    (0..hasta * SEGUNDO).map(punto).collect()
}

fn charla() -> Result<Fuentes, Traba> {
    Ok(cinta(tono(10, 13), tono(2, 6)))
}

fn con_carpeta(f: &Falso, nombre: &str) -> (Banco, PathBuf) {
    let casa = std::env::temp_dir().join(format!("t4-reunion-{nombre}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&casa);
    let mut rt = banco(f);
    let a = Almacen::en(casa.clone()).unwrap();
    rt.update(move |s, _| {
        s.comp.conectar(&a, std::sync::Arc::new(|| {}));
        s.reunion.recordar(&a);
        s.reunion.abrir = charla;
    });
    (rt, casa)
}

fn hasta(rt: &mut Banco, que: &str, listo: impl Fn(&crate::app::App) -> bool) {
    let limite = Instant::now() + Duration::from_secs(20);
    while !listo(rt.state()) {
        assert!(Instant::now() < limite, "no llegó a {que}");
        std::thread::sleep(Duration::from_millis(5));
        rt.update(|_, tx| tx.request_poll());
        cuadros(rt, 1);
    }
}

fn van_dichos(s: &crate::app::App) -> usize {
    s.reunion.a_la_vista().map_or(0, |a| a.dichos.len())
}

fn abrir(rt: &mut Banco) {
    clic(rt, "reuniones");
    clic(rt, "reunion-empezar");
}

#[test]
fn se_anota_quien_dijo_que_queda_guardada_y_va_al_hilo() {
    let f = Falso::nuevo(true);
    let (mut rt, casa) = con_carpeta(&f, "entera");
    abrir(&mut rt);
    hasta(&mut rt, "oír a los dos", |s| van_dichos(s) == 2);
    // Lo que va quedando ya está en el disco.
    let l = Libreta(casa.join("meetings"));
    assert_eq!(l.todas()[0].duro, None);
    clic(&mut rt, "reunion-terminar");
    hasta(&mut rt, "terminar", |s| s.reunion.curso.is_none());
    let guardada = l.todas().remove(0);
    assert!(guardada.duro.is_some());
    let dichos: Vec<_> = guardada
        .dichos
        .iter()
        .map(|d| (d.quien, d.en / 1_000, &*d.texto))
        .collect();
    assert_eq!(
        dichos,
        [(Quien::Ellos, 1, "hola che"), (Quien::Yo, 9, "hola che")]
    );
    clic(&mut rt, "reunion-al-hilo");
    assert!(!rt.state().reunion.abierta);
    let adjuntos = &rt.state().escrito().adjuntos;
    assert_eq!(adjuntos.len(), 1);
    assert!(
        adjuntos[0].nombre.starts_with("meeting-"),
        "{}",
        adjuntos[0].nombre
    );

    clic(&mut rt, "reuniones");
    clic(&mut rt, &format!("acta-{}", guardada.id));
    clic(&mut rt, "reunion-borrar");
    clic(&mut rt, "reunion-borrar-si");
    assert!(l.todas().is_empty() && rt.state().reunion.actas.is_empty());
    std::fs::remove_dir_all(casa).unwrap();
}

#[test]
fn si_el_servidor_se_cae_no_se_pierde_lo_dicho() {
    let f = Falso::nuevo(true);
    f.anda.store(false, Ordering::SeqCst);
    let (mut rt, casa) = con_carpeta(&f, "caido");
    abrir(&mut rt);
    hasta(&mut rt, "atrasarse", |s| {
        s.reunion.curso.as_ref().is_some_and(|c| c.atrasado)
    });
    f.anda.store(true, Ordering::SeqCst);
    hasta(&mut rt, "ponerse al día", |s| van_dichos(s) == 2);
    assert!(rt.state().reunion.falla.is_none());
    std::fs::remove_dir_all(casa).unwrap();
}

#[test]
fn sin_modelo_lo_ofrece_en_la_ventana() {
    let f = Falso::nuevo(false);
    let (mut rt, casa) = con_carpeta(&f, "modelo");
    abrir(&mut rt);
    hasta(&mut rt, "ofrecer", |s| {
        matches!(s.dictado.fase, Fase::Ofrece(_))
    });
    cuadros(&mut rt, 2);
    assert!(rt.state().reunion.curso.is_none() && !hay(&rt, "dictado-oferta"));
    clic(&mut rt, "reunion-bajar");
    hasta(&mut rt, "bajar", |s| {
        matches!(s.dictado.fase, Fase::Aviso(..))
    });
    cuadros(&mut rt, 2);
    clic(&mut rt, "reunion-empezar");
    hasta(&mut rt, "oír", |s| van_dichos(s) == 2);
    std::fs::remove_dir_all(casa).unwrap();
}

#[test]
fn sin_microfono_lo_dice_y_sin_los_demas_sigue() {
    let f = Falso::nuevo(true);
    let (mut rt, casa) = con_carpeta(&f, "sordo");
    rt.update(|s, _| s.reunion.abrir = || Err(Traba::SinMicrofono));
    abrir(&mut rt);
    hasta(&mut rt, "fallar", |s| {
        matches!(s.reunion.falla, Some(Falla::SinMicrofono))
    });
    cuadros(&mut rt, 2);
    assert!(hay(&rt, "reunion-microfono"));
    rt.update(|s, _| {
        s.reunion.abrir = || {
            let sistema = Err("No.".into());
            charla().map(|f| Fuentes { sistema, ..f })
        }
    });
    clic(&mut rt, "reunion-empezar");
    hasta(&mut rt, "oír", |s| van_dichos(s) == 1);
    cuadros(&mut rt, 2);
    assert!(hay(&rt, "reunion-sordo"));
    // Cerrar la ventana no corta la reunión.
    tecla(&mut rt, Key::Escape);
    cuadros(&mut rt, 2);
    let s = rt.state();
    assert!(!s.reunion.abierta);
    assert!(
        s.reunion
            .curso
            .as_ref()
            .is_some_and(|c| c.paso == Paso::Grabando)
    );
    std::fs::remove_dir_all(casa).unwrap();
}

/// Contra un T3 de verdad con su modelo ya bajado: `T4_HOME`, y `T4_CHARLA`, una carpeta con
/// `yo.wav` y `ellos.wav` a 16 kHz. Muestra el acta.
#[test]
#[ignore = "necesita un servidor de prueba con modelo de voz"]
fn se_anota_con_un_modelo_de_verdad() {
    fn de_archivo() -> Result<Fuentes, Traba> {
        let casa = PathBuf::from(std::env::var_os("T4_CHARLA").expect("falta T4_CHARLA"));
        Ok(cinta(
            wav(&casa.join("yo.wav")),
            wav(&casa.join("ellos.wav")),
        ))
    }
    let s = Almacen::en(std::env::var_os("T4_HOME").expect("falta T4_HOME").into()).unwrap();
    let sesion = s.servidores().unwrap()[0].sesion();
    let f = Falso::nuevo(true);
    let (mut rt, casa) = con_carpeta(&f, "verdad");
    rt.update(|s, _| {
        let e = s.activo.as_ref().unwrap().environment.clone();
        s.enlaces.insert(e, Link::open(sesion).unwrap());
        s.reunion.abrir = de_archivo;
    });
    let desde = Instant::now();
    abrir(&mut rt);
    hasta(&mut rt, "grabar", |s| {
        s.reunion
            .curso
            .as_ref()
            .is_some_and(|c| c.paso == Paso::Grabando)
    });
    std::thread::sleep(Duration::from_secs(6));
    clic(&mut rt, "reunion-terminar");
    hasta(&mut rt, "terminar", |s| s.reunion.curso.is_none());
    println!(
        "{:?}\n{}",
        desde.elapsed(),
        rt.state().reunion.actas[0].markdown()
    );
    std::fs::remove_dir_all(casa).unwrap();
}

/// `T4_CAPTURAS=carpeta`: la ventana en cada paso, con una charla inventada.
#[test]
#[ignore = "guarda capturas"]
fn capturas_de_reuniones() {
    use crate::devices_pruebas::guardar_foto;
    use t4_reunion::{Acta, Dicho};
    let charla: [(u64, Quien, &str); 5] = [
        (
            3,
            Quien::Ellos,
            "Buenas, ¿se escucha bien? Arrancamos con la parte de pagos y después vemos el buscador.",
        ),
        (
            11,
            Quien::Yo,
            "Sí, perfecto. Yo terminé la pantalla de pagos ayer, falta que alguien la pruebe con una tarjeta vencida.",
        ),
        (
            24,
            Quien::Ellos,
            "Dale, eso lo pruebo yo hoy a la tarde. ¿Y el buscador? La semana pasada tardaba como tres segundos en contestar con listas largas.",
        ),
        (
            38,
            Quien::Yo,
            "Está medido: ahora son cuarenta milisegundos. El problema era que pedía todo de nuevo con cada letra.",
        ),
        (51, Quien::Ellos, "Buenísimo. Entonces el viernes sale."),
    ];
    let f = Falso::nuevo(false);
    let (mut rt, casa) = con_carpeta(&f, "fotos");
    rt.update(|s, _| s.servidores = vec![("e".into(), "Laptop".into())]);
    clic(&mut rt, "reuniones");
    guardar_foto(&mut rt, "reuniones-vacia");
    clic(&mut rt, "reunion-empezar");
    hasta(&mut rt, "ofrecer", |s| {
        matches!(s.dictado.fase, Fase::Ofrece(_))
    });
    guardar_foto(&mut rt, "reuniones-modelo");
    f.tiene.store(true, Ordering::SeqCst);
    rt.update(|s, _| {
        s.dictado.fase = Fase::Quieto;
        s.reunion.abrir = || Ok(cinta(Vec::new(), Vec::new()));
    });
    clic(&mut rt, "reunion-empezar");
    hasta(&mut rt, "grabar", |s| {
        s.reunion
            .curso
            .as_ref()
            .is_some_and(|c| c.paso == Paso::Grabando)
    });
    guardar_foto(&mut rt, "reuniones-empieza");
    rt.update(move |s, _| {
        let c = s.reunion.curso.as_mut().unwrap();
        c.suenan = true;
        c.desde = s.reloj - 62.0;
        for (en, quien, texto) in charla {
            let (en, texto) = (en * 1_000, texto.into());
            c.acta.agregar(Dicho { en, quien, texto });
        }
    });
    guardar_foto(&mut rt, "reuniones-curso");
    tecla(&mut rt, Key::Escape);
    guardar_foto(&mut rt, "reuniones-barra");
    clic(&mut rt, "reuniones");
    clic(&mut rt, "reunion-terminar");
    hasta(&mut rt, "terminar", |s| s.reunion.curso.is_none());
    guardar_foto(&mut rt, "reuniones-leer");
    rt.update(|s, _| {
        let otra = Acta {
            id: "otra".into(),
            duro: Some(1_935_000),
            empezo: s.reunion.actas[0].empezo - 86_400_000,
            ..s.reunion.actas[0].clone()
        };
        s.reunion.actas.push(otra);
        s.reunion.mirada = None;
    });
    guardar_foto(&mut rt, "reuniones-lista");
    std::fs::remove_dir_all(casa).unwrap();
}
