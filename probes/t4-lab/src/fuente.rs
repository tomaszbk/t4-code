//! De dónde sale el hilo: un archivo con la proyección, o el servidor en vivo.
//!
//! El aplicador de eventos es mínimo y provisorio: alcanza para ver una respuesta en vivo. El de
//! verdad es `t3-state`.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use rune::Waker;
use serde_json::{Value, json};
use t3_state::{Projection, VisibleItem};
use t3_wire::{Client, Session};

pub type Falla = Box<dyn std::error::Error + Send + Sync>;

/// Una proyección suelta o dentro de `{"projection": …}`, como la manda la ruta HTTP.
pub fn de_archivo(ruta: &str) -> Result<Projection, Falla> {
    de_bytes(&std::fs::read(ruta)?)
}

pub fn de_bytes(bytes: &[u8]) -> Result<Projection, Falla> {
    #[derive(serde::Deserialize)]
    struct Envuelta {
        projection: Projection,
    }
    Ok(match serde_json::from_slice::<Envuelta>(bytes) {
        Ok(e) => e.projection,
        Err(_) => serde_json::from_slice(bytes)?,
    })
}

/// Un hilo en vivo: por `novedades` llega lo que manda el servidor, y por `pedir` sale el id de
/// cada ítem del que hace falta el detalle completo.
pub struct Vivo {
    pub novedades: Receiver<Result<Value, String>>,
    pub pedir: Sender<String>,
}

pub fn en_vivo(hilo: String, waker: Waker) -> Vivo {
    let (tx, novedades) = channel();
    let (pedir, pedidos) = channel();
    std::thread::spawn(move || {
        if let Err(e) = escuchar(hilo, &tx, pedidos, &waker) {
            let _ = tx.send(Err(e.to_string()));
            waker();
        }
    });
    Vivo { novedades, pedir }
}

fn escuchar(
    hilo: String,
    tx: &Sender<Result<Value, String>>,
    pedidos: Receiver<String>,
    waker: &Waker,
) -> Result<(), Falla> {
    let base = std::env::var("T4_BASE").unwrap_or_else(|_| "http://127.0.0.1:3901".into());
    let puerto = base
        .rsplit(':')
        .next()
        .unwrap_or("3901")
        .trim_end_matches('/');
    let token = std::fs::read_to_string(format!(".local/token-{puerto}"))?;
    let cliente = Client::connect(&Session::new(&base, token.trim().to_string()))?;
    let stream = cliente.subscribe(
        "orchestration.subscribeThread",
        &json!({"threadId": hilo, "acceptTextDeltas": true}),
    );
    let (salida, despertar) = (tx.clone(), waker.clone());
    std::thread::spawn(move || {
        while let Ok(id) = pedidos.recv() {
            let pedido = json!({"threadId": hilo, "itemId": id});
            let item = cliente
                .call("orchestration.getTurnItem", &pedido)
                .ok()
                .and_then(|r| serde_json::from_str::<Value>(r.get()).ok())
                .map(|mut r| r["item"].take())
                .unwrap_or_default();
            if salida
                .send(Ok(json!({"kind": "detalle", "id": id, "item": item})))
                .is_err()
            {
                break;
            }
            despertar();
        }
    });
    while let Some(item) = stream.next() {
        if tx.send(Ok(serde_json::from_str(item?.get())?)).is_err() {
            break;
        }
        waker();
    }
    Ok(())
}

/// Aplica una novedad de la suscripción. Devuelve si pudo haber cambiado algo.
pub fn aplicar(p: &mut Option<Projection>, novedad: Value) -> bool {
    match novedad["kind"].as_str() {
        Some("snapshot") => {
            let Ok(nueva) = serde_json::from_value(novedad["projection"].clone()) else {
                return false;
            };
            *p = Some(nueva);
            true
        }
        Some("event") => p.as_mut().is_some_and(|p| evento(p, &novedad["event"])),
        Some("detalle") => p.as_mut().is_some_and(|p| detalle(p, &novedad)),
        Some("text-delta") => p.as_mut().is_some_and(|p| delta(p, &novedad)),
        _ => false,
    }
}

fn evento(p: &mut Projection, e: &Value) -> bool {
    let nuevo = &e["payload"];
    match e["type"].as_str() {
        Some("run.created" | "run.updated") => poner(&mut p.runs, nuevo),
        Some("message.updated") => poner(&mut p.messages, nuevo),
        Some("turn-item.updated") => {
            let item = Arc::new(nuevo.clone());
            let id = &nuevo["id"];
            match p
                .visible_turn_items
                .iter_mut()
                .rev()
                .find(|v| &v.item["id"] == id)
            {
                Some(v) => v.item = item,
                None => {
                    let ordinal = nuevo["ordinal"].as_u64();
                    let en = p
                        .visible_turn_items
                        .iter()
                        .rposition(|v| v.item["ordinal"].as_u64() <= ordinal)
                        .map_or(0, |i| i + 1);
                    let v = VisibleItem {
                        position: en as u64,
                        visibility: "local".into(),
                        source_thread_id: nuevo["threadId"].as_str().unwrap_or_default().into(),
                        source_item_id: id.as_str().unwrap_or_default().into(),
                        item,
                    };
                    p.visible_turn_items.insert(en, v);
                }
            }
            true
        }
        _ => false,
    }
}

/// Pone el ítem completo en el lugar del recortado. Los cambios de archivo no: su diff va por
/// `TimelineHost::script_file_fallback`, para que la fila no cambie de forma al abrirse.
fn detalle(p: &mut Projection, d: &Value) -> bool {
    if d["item"].is_null() || d["item"]["type"] == "file_change" {
        return false;
    }
    let Some(v) = p
        .visible_turn_items
        .iter_mut()
        .rev()
        .find(|v| v.item["id"] == d["id"])
    else {
        return false;
    };
    v.item = Arc::new(d["item"].clone());
    true
}

fn poner(lista: &mut Vec<Arc<Value>>, nuevo: &Value) -> bool {
    match lista.iter_mut().find(|v| v["id"] == nuevo["id"]) {
        Some(v) => *v = Arc::new(nuevo.clone()),
        None => lista.push(Arc::new(nuevo.clone())),
    }
    true
}

/// Agrega un pedazo de texto. Solo si calza justo donde termina lo que hay; el servidor cuenta en
/// unidades UTF-16.
fn delta(p: &mut Projection, d: &Value) -> bool {
    let (Some(pedazo), Some(en)) = (d["chunk"].as_str(), d["offset"].as_u64()) else {
        return false;
    };
    let campo = if d["target"] == "plan" {
        "markdown"
    } else {
        "text"
    };
    let id = if d["target"] == "turn-item" {
        &d["id"]
    } else {
        &d["mirrorItemId"]
    };
    let Some(v) = p
        .visible_turn_items
        .iter_mut()
        .rev()
        .find(|v| &v.item["id"] == id)
    else {
        return false;
    };
    let item = Arc::make_mut(&mut v.item);
    if let Some(Value::String(texto)) = item.get_mut(campo)
        && texto.encode_utf16().count() as u64 == en
    {
        texto.push_str(pedazo);
    }
    if d["done"] == true {
        // También cierra el ítem: el servidor no manda otra novedad para avisarlo.
        let cuando = ["mirrorUpdatedAt", "updatedAt", "occurredAt"]
            .iter()
            .find_map(|c| d[*c].as_str());
        item["streaming"] = false.into();
        item["status"] = "completed".into();
        item["completedAt"] = cuando.into();
    }
    true
}
