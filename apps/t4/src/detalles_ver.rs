//! El panel de detalles del hilo y su botón. El estado está en `detalles.rs`.
//!
//! Diseño de T3 Code (MIT): `components/chat/{ThreadDetailsPanel,ThreadDetailsSection,OpenInPicker}.tsx`,
//! `threadDetailsPanelStyles.ts` y `components/GitActionsControl.tsx`.

use rune::{Align, Color, Cursor, El, Side, Tx, col, el, icon, row, spacer, text};
use t3_actions::Changes;

use crate::app::App;
use crate::barra::boton_de_arriba;
use crate::barra_acciones_ver::{sombra_de_menu, superficie, tapa};
use crate::detalles::{FICHA, ORILLA, Trabaja, Visto};
use crate::formato::total;
use crate::iconos as i;
use crate::tema::{Tema, letra, sm};

/// El de la esquina: muestra el panel al costado, o encima si no entra.
pub fn boton_detalles(s: &App, t: &Tema) -> El {
    let abierto = s.ficha_al_costado() || s.ficha_encima();
    let fondo = t.c.accent.alpha(if abierto { t.c.accent.a } else { 0.0 });
    boton_de_arriba("detalles", &i::DETALLES, "Toggle thread details panel", t)
        .help("Toggle thread details")
        .expanded(abierto)
        .fill(fondo)
        .on_press(|s: &mut App, tx: &mut Tx| s.alternar_detalles(tx))
}

/// El fondo de un renglón con el puntero encima.
fn encima(t: &Tema) -> Color {
    match t.oscuro {
        true => Color::WHITE.alpha(0.08),
        false => Color::BLACK.alpha(0.035),
    }
}

fn dice(que: impl Into<String>, color: Color) -> El {
    text(que.into())
        .font(letra(13.0, 20.0, 500.0))
        .color(color)
        .truncate()
        .shrink()
        .min_w(0.0)
}

/// Un renglón que solo informa.
fn dato(clave: &'static str, dibujo: El, que: El) -> El {
    row()
        .key(clave)
        .w_full()
        .h(32.0)
        .px(11.0)
        .gap(10.0)
        .center_y()
        .child(dibujo.shrink_by(0.0))
        .child(que)
}

/// "Open in Finder" y con qué más.
fn abrir_en(s: &App, trabaja: &Trabaja, t: &Tema) -> Option<El> {
    let c = &t.c;
    s.programas()?;
    if trabaja.carpeta.is_empty() {
        return None;
    }
    let preferido = s.programa_preferido();
    let con_menu = |e: El| {
        if s.detalles.menu {
            e.fill(encima(t))
        } else {
            e
        }
    };
    let elegir = el()
        .key("elegir-programa")
        .role("button")
        .label("Choose editor")
        .help("Choose editor")
        .expanded(s.detalles.menu)
        .w(32.0)
        .h(32.0)
        .center()
        .corners([0.0, 8.0, 8.0, 0.0])
        .cursor(Cursor::Pointer)
        .hover_fill(encima(t))
        .on_press(|s: &mut App, _: &mut Tx| s.detalles.menu = !s.detalles.menu)
        .child(icon(&i::ABAJO, 16.0).color(c.muted_foreground));
    let elegir = con_menu(elegir);
    let renglon = row()
        .key("abrir-en")
        .role("group")
        .label("Open in editor")
        .w_full()
        .h(32.0)
        .center_y()
        .radius(8.0)
        .hover_group()
        .hover_fill(encima(t));
    let renglon = con_menu(renglon);
    let raya = el()
        .w(1.0)
        .h(16.0)
        .shrink_by(0.0)
        .fill(c.border.alpha(c.border.a * 0.65))
        .group_opacity(0.0, 1.0);
    let (nombre, dibujo) = match preferido {
        Some((id, nombre)) => (format!("Open in {nombre}"), dibujo_de(id, t)),
        None => (
            "Open in editor".into(),
            icon(&i::ABRIR_EN, 16.0).color(c.muted_foreground),
        ),
    };
    let abrir = row()
        .key("abrir-carpeta")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h(32.0)
        .px(11.0)
        .gap(10.0)
        .center_y()
        .corners([8.0, 0.0, 0.0, 8.0])
        .child(dibujo.shrink_by(0.0))
        .child(dice(nombre.clone(), c.foreground.alpha(0.8)));
    let abrir = match preferido {
        None => abrir,
        Some(_) => abrir
            .role("button")
            .label(nombre.clone())
            .help(nombre)
            .cursor(Cursor::Pointer)
            .hover_fill(encima(t))
            .on_press(|s: &mut App, _: &mut Tx| s.abrir_carpeta()),
    };
    Some(renglon.child(abrir).child(raya).child(elegir))
}

pub fn dibujo_de(id: &str, t: &Tema) -> El {
    match i::programa(id) {
        Some(d) => icon(d, 16.0).color(t.c.foreground),
        None => icon(&i::ABRIR_EN, 16.0).color(t.c.muted_foreground),
    }
}

/// `+3 −1`, o dos manchas mientras se cuenta.
fn cuenta(cambios: Option<&Changes>, t: &Tema) -> El {
    let c = &t.c;
    let Some(x) = cambios else {
        let mancha = || el().w(20.0).h(12.0).radius(6.0).fill(c.accent);
        return row()
            .key("contando")
            .role("status")
            .label("Loading totals")
            .gap(8.0)
            .center_y()
            .child(mancha())
            .child(mancha());
    };
    let numero = |signo: &str, n: u64, color: Color| {
        text(format!("{signo}{}", total(n)))
            .font(letra(13.0, 20.0, 500.0).mono())
            .color(if n > 0 { color } else { c.muted_foreground })
    };
    row()
        .key("contados")
        .role("group")
        .label(format!("{} additions, {} deletions", x.added, x.removed))
        .gap(8.0)
        .child(numero("+", x.added, c.success_foreground))
        .child(numero("-", x.removed, c.error_foreground))
}

fn cambios(s: &App, v: &Visto, t: &Tema) -> Option<El> {
    let c = &t.c;
    let nada = v.cambios.as_ref().is_some_and(|x| x.added + x.removed == 0);
    let sin_empezar = s.borrador().is_some()
        || s.abierto()
            .and_then(|a| a.proyeccion.as_ref())
            .is_some_and(|p| p.runs.is_empty());
    // Un hilo que no empezó no muestra ceros.
    if sin_empezar && (nada || v.cambios.is_none()) {
        return None;
    }
    let contra = v.cambios.as_ref().map(|x| match &x.base {
        Some(b) => format!("vs {b}"),
        None => "Uncommitted".to_owned(),
    });
    let titulo = row()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(6.0)
        .child(dice("Changes", c.foreground.alpha(0.8)).shrink_by(0.0))
        .children(contra.map(|x| {
            text(x.clone())
                .font(letra(13.0, 20.0, 400.0))
                .color(c.muted_foreground)
                .help(x)
                .truncate()
                .shrink()
                .min_w(0.0)
        }));
    let dibujo = icon(&i::CAMBIOS, 16.0).color(c.muted_foreground);
    let fila = dato("cambios", dibujo, titulo)
        .role("button")
        .label("Changes")
        .radius(8.0)
        .cursor(Cursor::Pointer)
        .hover_fill(encima(t))
        .on_press(|s: &mut App, tx: &mut Tx| s.abrir_cambios(tx))
        .child(cuenta(v.cambios.as_ref(), t));
    Some(fila)
}

/// El panel.
fn ficha(s: &App, t: &Tema) -> El {
    let c = &t.c;
    let trabaja = s.trabaja_en();
    let gris = |d| icon(d, 16.0).color(c.muted_foreground);
    // Lo que no se puede cambiar va más apagado en oscuro.
    let fijo = match t.oscuro {
        true => c.muted_foreground,
        false => c.foreground.alpha(0.8),
    };
    let entorno = s.activo.as_ref().map(|k| k.environment.clone());
    let entorno = entorno.unwrap_or_else(|| "".into());
    let equipo = match s.nombre_de_equipo(&entorno) {
        "" => {
            let mut todos = s.barra.lado.environments.iter();
            todos.find(|e| e.id == entorno).map_or("", |e| &e.name)
        }
        n => n,
    };
    let copia_nueva = s
        .borrador()
        .is_some_and(|n| matches!(n.carpeta, Some(t3_actions::Workspace::Worktree { .. })));
    let (lugar, donde) = match (s.borrador(), trabaja.copia) {
        (Some(_), _) if copia_nueva => (&i::COPIA_DE_TRABAJO, "New worktree".to_owned()),
        (Some(_), _) => (&i::CARPETA, "Current checkout".to_owned()),
        (_, true) => (&i::COPIA_EN_USO, ultima(&trabaja.carpeta).to_owned()),
        _ => (&i::CARPETA, "Local checkout".to_owned()),
    };
    let ruta = match copia_nueva || trabaja.carpeta.is_empty() {
        true => donde.clone(),
        false => trabaja.carpeta.clone(),
    };
    let seccion = || col().w_full().px(8.0).pt(8.0).pb(10.0);
    let arriba = seccion()
        .child(dato(
            "detalle-equipo",
            icon(&i::EQUIPO, 18.0).color(c.muted_foreground).mx(-1.0),
            dice(equipo, fijo),
        ))
        .child(dato(
            "detalle-carpeta",
            el().key("detalle-ruta").help(ruta).child(gris(lugar)),
            // El de un hilo nuevo todavía se elige, al pie del compositor.
            dice(
                donde,
                match s.borrador() {
                    Some(_) => c.foreground.alpha(0.8),
                    None => fijo,
                },
            ),
        ))
        .children(abrir_en(s, &trabaja, t));
    let visto = s.detalles.visto.as_ref();
    // Hasta que conteste el servidor vale lo que dice el hilo.
    let rama = match visto {
        Some(v) if !v.es_repo => None,
        Some(v) => v.rama.clone().or(trabaja.rama),
        None => trabaja.rama,
    };
    let rama = rama.filter(|_| !copia_nueva).map(|r| {
        let que = dice(r.clone(), c.foreground.alpha(0.8)).help(r);
        dato("detalle-rama", gris(&i::RAMA), que)
    });
    let cambios = visto.filter(|v| v.es_repo).and_then(|v| cambios(s, v, t));
    let abajo: Vec<El> = rama.into_iter().chain(cambios).collect();
    let hoja = col()
        .key("detalles-hilo")
        .role("complementary")
        .label("Thread details")
        .w(FICHA)
        .padding(1.0)
        .radius(16.0)
        .fill(c.card)
        .border(1.0, c.foreground.alpha(0.1))
        .child(arriba);
    // Los comandos que corren van al final, para frenarlos.
    let partes = [abajo, crate::correr_ver::en_los_detalles(s, t)];
    let partes = partes.into_iter().filter(|p| !p.is_empty());
    partes.fold(hoja, |hoja, parte| {
        hoja.child(el().w_full().h(1.0).fill(c.border.alpha(c.border.a * 0.65)))
            .child(seccion().children(parte))
    })
}

fn ultima(ruta: &str) -> &str {
    let mut partes = ruta.rsplit(['/', '\\']);
    partes.find(|p| !p.is_empty()).unwrap_or("Worktree")
}

/// El panel en su lugar, debajo del encabezado.
pub fn al_costado(s: &App, t: &Tema) -> El {
    // La barrita de buscar va en su lugar y lo corre para abajo.
    let buscar = match s.buscar.abierta {
        Some(_) => crate::buscar::ALTO,
        None => 0.0,
    };
    ficha(s, t).pin(None, Some(52.0 + ORILLA + buscar), Some(ORILLA), None)
}

/// El panel cuando no entra al costado, y el menú para elegir con qué abrir.
pub fn flotantes(s: &App) -> Vec<El> {
    let t = s.tema();
    let mut v = Vec::new();
    if s.devices.abierta {
        return v;
    }
    let tapa = |clave: &'static str| tapa(clave).modal_trap();
    if s.ficha_encima() {
        let barra = s.ancho_barra();
        let derecha = s.ancho.get() - barra - s.ancho_chat() + ORILLA;
        v.push(
            tapa("detalles-fondo")
                .on_press(|s: &mut App, _: &mut Tx| s.detalles.encima = false)
                .on_escape(|s: &mut App, _: &mut Tx| s.detalles.encima = false)
                .child(
                    ficha(s, t)
                        // Tocar el panel no lo cierra.
                        .on_press(|_: &mut App, _: &mut Tx| {})
                        .pin(None, Some(60.0), Some(derecha), None),
                ),
        );
    }
    let hay = s.ficha_encima() || s.ficha_al_costado();
    if let Some(programas) = s.programas().filter(|_| s.detalles.menu && hay) {
        v.push(
            tapa("programas-fondo")
                .on_press(|s: &mut App, _: &mut Tx| s.detalles.menu = false)
                .on_escape(|s: &mut App, _: &mut Tx| s.detalles.menu = false)
                .child(menu(&programas, t)),
        );
    }
    v
}

fn menu(programas: &[(&'static str, &'static str)], t: &Tema) -> El {
    let c = &t.c;
    let renglon = |clave: String| {
        row()
            .key(clave)
            .role("menuitem")
            .h(28.0)
            .px(8.0)
            .gap(6.0)
            .radius(4.0)
            .center_y()
    };
    let hoja = superficie("menu-programas", "Choose editor", t)
        .w(FICHA - 18.0)
        .box_shadow(sombra_de_menu(t))
        .anchored("abrir-en", Side::Bottom, Align::End, 4.0);
    if programas.is_empty() {
        let dice = "No installed editors found";
        return hoja.child(
            renglon("sin-programas".into())
                .disabled(true)
                .dim(0.64)
                .child(text(dice).font(sm(400.0)).color(c.foreground)),
        );
    }
    hoja.children(programas.iter().map(|&(id, nombre)| {
        renglon(format!("programa-{id}"))
            .label(nombre)
            .cursor(Cursor::Pointer)
            .hover_fill(c.accent)
            .on_press(move |s: &mut App, tx: &mut Tx| s.elegir_programa(id, tx))
            .child(dibujo_de(id, t))
            .child(text(nombre).font(sm(400.0)).color(c.foreground))
            .child(spacer())
    }))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use t3_actions::folder::FILE_MANAGER;

    use crate::barra_acciones::NO_ABRIO;
    use std::sync::Arc;

    use serde_json::json;
    use t3_state::sidebar::ThreadKey;

    use super::*;
    use crate::barra_acciones::Accion;
    use crate::hilo::Abierto;
    use crate::inventada;
    use crate::medir::Banco;
    use crate::pruebas::{clic, cuadros, hay, nueva};

    /// Un hilo de la lista inventada, abierto, con la carpeta ya leída.
    fn con_hilo(barra: f32) -> Banco {
        nueva(|s| {
            s.barra.ancho = barra;
            s.congelar(Arc::new(inventada::variada(s.ahora_ms())));
            s.acciones.a_mano = true;
            let key: ThreadKey = s.barra.lado.shelves[1].rows[0].key.clone();
            let proyecto = json!({ "id": "p", "title": "atlas", "workspaceRoot": "/tmp/atlas" });
            let suyos = &mut s.nuevos.recuerdo.proyectos;
            suyos.insert(key.environment.to_string(), vec![Arc::new(proyecto)]);
            let mut config = crate::pruebas_compositor::config();
            config.editors = vec!["file-manager".into(), "zed".into()];
            s.comp.de_prueba(&key.environment, Some(config));
            s.hilos.insert(0, Abierto::vacio(key.clone()));
            s.activo = Some(key);
            s.detalles.visto = Some(Visto {
                es_repo: true,
                rama: Some("riego".into()),
                cambios: Some(Changes {
                    added: 1234,
                    removed: 0,
                    base: None,
                }),
            });
        })
    }

    #[test]
    fn se_cierra_y_queda_cerrado_solo_en_ese_hilo() {
        let mut rt = con_hilo(256.0);
        for clave in ["detalles-hilo", "detalle-rama", "cambios", "contados"] {
            assert!(hay(&rt, clave), "falta {clave}");
        }
        assert!(!hay(&rt, "rama"), "la rama ya no va en el encabezado");
        let corrida = rt.state().columna();
        clic(&mut rt, "detalles");
        assert!(!hay(&rt, "detalles-hilo"));
        assert!(rt.state().columna().ancho >= corrida.ancho);
        assert_eq!(rt.state().detalles.cerrados.len(), 1);
        clic(&mut rt, "detalles");
        assert!(hay(&rt, "detalles-hilo") && rt.state().detalles.cerrados.is_empty());
    }

    #[test]
    fn si_no_entra_se_abre_encima() {
        let mut rt = con_hilo(380.0);
        assert!(!hay(&rt, "detalles-hilo"));
        clic(&mut rt, "detalles");
        assert!(hay(&rt, "detalles-hilo"));
        // Tocar un renglón que solo informa no lo cierra; afuera, sí.
        clic(&mut rt, "detalle-equipo");
        assert!(hay(&rt, "detalles-hilo"));
        rt.runtime_mut().pointer_move(400.0, 500.0);
        rt.runtime_mut().pointer_down(400.0, 500.0);
        rt.runtime_mut().pointer_up(400.0, 500.0);
        cuadros(&mut rt, 3);
        assert!(!hay(&rt, "detalles-hilo"));
        // Un hilo al que no le entra no queda anotado como cerrado.
        assert!(rt.state().detalles.cerrados.is_empty());
    }

    #[test]
    fn abre_la_carpeta_con_el_programa_elegido() {
        let mut rt = con_hilo(256.0);
        let pide = |rt: &Banco| match &rt.state().acciones.pedidas()[..] {
            [Accion::AbrirCarpeta { carpeta, programa }] => (carpeta.clone(), *programa),
            otras => panic!("{otras:?}"),
        };
        clic(&mut rt, "elegir-programa");
        // Si lo de atrás apareciera de a poco, el vidrio del menú no desenfocaría.
        let todos = rt.runtime().elements();
        let fondo = todos
            .iter()
            .find(|e| e.key.as_deref() == Some("programas-fondo"));
        assert_eq!(fondo.map(|e| e.opacity), Some(1.0));
        // Elegir no abre nada todavía.
        clic(&mut rt, "programa-file-manager");
        assert!(!hay(&rt, "menu-programas") && rt.state().acciones.pedidas().is_empty());
        clic(&mut rt, "abrir-carpeta");
        assert_eq!(pide(&rt), ("/tmp/atlas".to_owned(), "file-manager"));
    }

    #[test]
    fn tocar_un_archivo_lo_abre_en_su_linea_o_lo_senala_en_finder() {
        let raiz = std::env::temp_dir().join(format!("t4-archivo-{}", std::process::id()));
        let ruta = raiz.join("src/riego.sh");
        std::fs::create_dir_all(raiz.join("src")).unwrap();
        std::fs::write(&ruta, "").unwrap();
        let mut rt = con_hilo(256.0);
        rt.update(|s, _| {
            let suyos = s.nuevos.recuerdo.proyectos.values_mut().next().unwrap();
            suyos[0] = Arc::new(json!({ "id": "p", "title": "atlas", "workspaceRoot": raiz }));
        });
        let tocar = |rt: &mut Banco, programa: &str, url: &str| {
            rt.update(|s, tx| {
                s.detalles.programa = Some(programa.into());
                let (a, _) = crate::archivos::de_enlace(url).unwrap();
                s.abrir_archivo(&a, tx);
            });
            cuadros(rt, 2);
        };

        tocar(&mut rt, FILE_MANAGER, "t4-file:src/riego.sh:12:3");
        let senala = rune::PathRequest {
            path: ruta.clone(),
            action: rune::PathAction::Reveal,
        };
        assert_eq!(rt.runtime_mut().take_path_requests(), [senala]);
        assert!(rt.state().acciones.pedidas().is_empty());

        tocar(&mut rt, "zed", "t4-file:src/no-esta.sh");
        let cartel = &rt.state().acciones.carteles[0];
        assert_eq!(
            (cartel.titulo, &*cartel.detalle),
            (NO_ABRIO, "src/no-esta.sh is not there.")
        );
        assert!(rt.state().acciones.pedidas().is_empty());

        tocar(&mut rt, "zed", "t4-path:src/riego.sh:12:3");
        match &rt.state().acciones.pedidas()[..] {
            [
                Accion::AbrirArchivo {
                    ruta: r,
                    lugar: (Some(12), Some(3)),
                    carpeta,
                    programa: "zed",
                },
            ] => assert_eq!((Path::new(r), Path::new(carpeta)), (&*ruta, &*raiz)),
            otras => panic!("{otras:?}"),
        }
        assert!(rt.runtime_mut().take_path_requests().is_empty());
        assert!(rt.runtime_mut().take_url_requests().is_empty());
        std::fs::remove_dir_all(&raiz).unwrap();
    }

    #[test]
    fn cuentas_como_las_escribe_t3() {
        let casos = [(0, "0"), (999, "999"), (1234, "1,234"), (99_999, "99,999")];
        for (n, dice) in casos {
            assert_eq!(total(n), dice);
        }
        assert_eq!(
            (total(123_456), total(1_250_000)),
            ("123K".into(), "1.2M".into())
        );
    }
}
