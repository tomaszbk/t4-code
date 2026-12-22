//! Alarma para cuando cambie T3: compara `model.rs` con el esquema exportado.
//!
//! `schema/turn-items.json` es un resumen del esquema (lo hace `schema/resumir.py`). De ahí salen
//! muestras de cada tipo, con cada forma posible de cada campo, y se leen con un lector que anota
//! qué campos pide cada estructura. Falla si:
//!
//! - aparece o desaparece un tipo de ítem;
//! - T3 agrega un campo que nadie miró (se lee, o se suma a `NO_LEIDOS` con su motivo);
//! - se lee un campo que T3 ya no manda;
//! - un campo cambió de forma, o una enumeración sumó un valor.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use serde::de::value::Error;
use serde::de::{DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::forward_to_deserialize_any;
use serde_json::{Map, Value, json};
use t3_wire::model::{Base, Kind, TIPOS, TurnItem, tolerados};

const RESUMEN: &str = include_str!("schema/turn-items.json");

/// Campos que T4 no lee, a propósito. `*` vale por cualquier tipo.
const NO_LEIDOS: &[(&str, &str)] = &[
    ("*", "type"),                 // lo mira `TurnItem::parse`
    ("*", "nativeItemRef"),        // identidad interna del proveedor
    ("*", "providerTurnId"),       // ídem
    ("*", "toolIcon"),             // íconos remotos: pedirían red
    ("*", "toolNonExecutionKind"), // solo métricas
    ("*", "toolSource.icon"),
    ("notification", "source.pullRequest.headSha"),
    ("notification", "source.pullRequest.section"),
    ("notification", "source.pullRequest.watchEnded"),
    ("notification", "source.pullRequest.watchStartedAt"),
    ("notification", "source.otherPullRequests[].headSha"),
    ("notification", "source.otherPullRequests[].section"),
    ("notification", "source.otherPullRequests[].watchEnded"),
    ("notification", "source.otherPullRequests[].watchStartedAt"),
    ("user_message", "context"), // registros que el servidor arma para el agente
    ("user_message", "attachments[].source"),
    ("user_message", "attachments[].fullSizeBytes"),
    ("user_message", "modelSwitch.from.options"),
    ("user_message", "modelSwitch.from.provider"),
    ("user_message", "modelSwitch.to.options"),
    ("user_message", "modelSwitch.to.provider"),
    ("assistant_message", "attachments[].source"),
    ("assistant_message", "attachments[].fullSizeBytes"),
    ("assistant_message", "delivery"),
    ("assistant_message", "mediaSizes"),
    ("todo_list", "steps[].durationAnchorAt"),
    ("user_input_request", "questionAnswer"), // `TurnItem::answers`
    ("user_input_request", "responseMode"),
    ("file_change", "changes[].fileType"),
    ("file_change", "changes[].mimeType"),
    ("command_execution", "completionWake"),
    ("handoff", "fromProviderThreadIds"),
    ("handoff", "fromModelSelections[].options"),
    ("handoff", "fromModelSelections[].provider"),
    ("fork", "source.providerTurnId"),
    ("feedback_request", "conversationTrace.entries"),
    ("feedback_request", "preview.trace.entries"),
    ("subagent", "remoteChild.runId"),
    ("subagent", "remoteChild.stopCount"),
    ("subagent", "remoteChild.stoppedThere"),
    ("dynamic_tool", "input"),  // `TurnItem::input`
    ("dynamic_tool", "output"), // `TurnItem::output`
];

#[test]
fn los_tipos_son_los_mismos() {
    let mut del_esquema = esquema();
    del_esquema.remove("_comunes");
    let del_esquema: BTreeSet<_> = del_esquema.keys().cloned().collect();
    let propios: BTreeSet<_> = TIPOS.iter().map(|t| t.to_string()).collect();
    assert_eq!(propios, del_esquema);
}

#[test]
fn los_campos_y_sus_formas_son_los_mismos() {
    let mut problemas = Vec::new();
    let mut usados = BTreeSet::new();
    let mut esquema = esquema();
    let comunes = esquema.remove("_comunes").unwrap();
    for (tipo, propio) in &esquema {
        let mut campos = comunes["o"].as_object().unwrap().clone();
        campos.extend(propio["o"].as_object().unwrap().clone());
        campos.insert("type".into(), json!({"e": [tipo]}));

        let registro = Registro::default();
        for muestra in muestras(&json!({"o": campos})) {
            let antes = tolerados();
            let lector = Lector {
                v: &muestra,
                ruta: String::new(),
                registro: &registro,
            };
            Base::deserialize(lector.clone()).unwrap();
            let kind = Kind::leer(tipo, lector).unwrap();
            assert_eq!(kind.tipo(), tipo);
            assert!(
                !matches!(kind, Kind::Desconocido { .. }),
                "{tipo} no tiene estructura"
            );
            if tolerados() != antes {
                problemas.push(format!("{tipo}: un campo tiene otra forma en {muestra}"));
            }
        }
        let (mandados, pedidos) = (
            registro.mandados.into_inner(),
            registro.pedidos.into_inner(),
        );
        for (ruta, nombres) in &mandados {
            for nombre in nombres.difference(pedidos.get(ruta).unwrap_or(&BTreeSet::new())) {
                let campo = format!("{ruta}{nombre}");
                match NO_LEIDOS
                    .iter()
                    .find(|(t, c)| (*t == "*" || t == tipo) && *c == campo)
                {
                    Some(par) => {
                        usados.insert(*par);
                    }
                    None => problemas.push(format!("{tipo}: T3 manda `{campo}` y no se lee")),
                }
            }
        }
        for (ruta, nombres) in &pedidos {
            for nombre in nombres.difference(mandados.get(ruta).unwrap_or(&BTreeSet::new())) {
                problemas.push(format!("{tipo}: se lee `{ruta}{nombre}` y T3 no lo manda"));
            }
        }
    }
    for par in NO_LEIDOS {
        if !usados.contains(par) {
            problemas.push(format!("NO_LEIDOS tiene de más {par:?}"));
        }
    }
    problemas.sort();
    problemas.dedup();
    assert!(
        problemas.is_empty(),
        "{} diferencias:\n{}",
        problemas.len(),
        problemas.join("\n")
    );
}

#[test]
fn un_tipo_nuevo_es_desconocido() {
    let raw = json!({"type": "holograma", "id": "i1", "status": "teletransportado", "x": [1, 2]});
    let item = TurnItem::parse(&raw);
    assert_eq!(item.kind, Kind::Desconocido { tipo: "holograma" });
    assert_eq!(item.base.id, "i1");
    assert_eq!(item.base.status.as_str(), "");
    for raw in [
        json!(null),
        json!(7),
        json!([]),
        json!({}),
        json!({"type": 3}),
    ] {
        assert!(matches!(
            TurnItem::parse(&raw).kind,
            Kind::Desconocido { tipo: "" }
        ));
    }
}

#[test]
fn un_campo_raro_no_rompe_el_item() {
    let raw = json!({
        "type": "todo_list", "id": "i1", "ordinal": "tres", "title": {"es": "no"},
        "planId": "p1", "explanation": 4,
        "steps": [
            {"id": "a", "text": "Uno", "status": "completed"},
            "suelto",
            {"id": "b", "text": 9, "status": "congelado"},
            null,
            {"id": "c", "text": "Tres", "status": "running", "durationMs": -4},
        ],
    });
    let item = TurnItem::parse(&raw);
    assert_eq!(
        (item.base.id, item.base.ordinal, item.base.title),
        ("i1", 0, None)
    );
    let Kind::TodoList(todo) = item.kind else {
        panic!("{:?}", item.kind)
    };
    assert_eq!((todo.plan_id, todo.explanation), ("p1", None));
    let pasos: Vec<_> = todo.steps.iter().map(|s| (s.id, s.text)).collect();
    assert_eq!(pasos, [("a", "Uno"), ("b", ""), ("c", "Tres")]);
}

#[test]
fn los_textos_son_prestados() {
    let raw = json!({"type": "assistant_message", "id": "m", "text": "hola", "streaming": true});
    let item = TurnItem::parse(&raw);
    let Kind::AssistantMessage(m) = item.kind else {
        panic!()
    };
    assert!(std::ptr::eq(m.text, raw["text"].as_str().unwrap()));
}

fn esquema() -> Map<String, Value> {
    serde_json::from_str(RESUMEN).unwrap()
}

/// Valores que cubren cada forma que admite `s`; el primero es el más completo.
fn muestras(s: &Value) -> Vec<Value> {
    if let Some(simple) = s.as_str() {
        return vec![match simple {
            "string" | "any" => json!("texto"),
            "integer" | "number" => json!(3),
            "boolean" => json!(true),
            "null" => Value::Null,
            otro => panic!("forma sin muestra: {otro}"),
        }];
    }
    let (clave, dentro) = s.as_object().unwrap().iter().next().unwrap();
    match clave.as_str() {
        "e" => dentro.as_array().unwrap().clone(),
        "u" => dentro
            .as_array()
            .unwrap()
            .iter()
            .flat_map(muestras)
            .collect(),
        "a" => vec![Value::Array(muestras(dentro)), json!([])],
        "m" => vec![json!({"clave": muestras(dentro)[0]}), json!({})],
        "o" => {
            let campos: Vec<_> = dentro
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, s)| (k.trim_end_matches('?'), k.ends_with('?'), muestras(s)))
                .collect();
            let lleno: Map<_, _> = campos
                .iter()
                .map(|(k, _, m)| (k.to_string(), m[0].clone()))
                .collect();
            let mut out = vec![Value::Object(lleno.clone())];
            for (k, _, variantes) in &campos {
                for v in &variantes[1..] {
                    let mut otro = lleno.clone();
                    otro.insert(k.to_string(), v.clone());
                    out.push(Value::Object(otro));
                }
            }
            let minimo = campos
                .iter()
                .filter(|c| !c.1)
                .map(|(k, _, m)| (k.to_string(), m[0].clone()));
            out.push(Value::Object(minimo.collect()));
            out
        }
        otro => panic!("forma sin muestra: {otro}"),
    }
}

type PorRuta = RefCell<BTreeMap<String, BTreeSet<String>>>;

#[derive(Default)]
struct Registro {
    /// Claves vistas en los objetos que se leyeron como estructura, por ruta.
    mandados: PorRuta,
    /// Campos que pidió la estructura, por ruta.
    pedidos: PorRuta,
}

/// Un `&Value` que anota qué estructuras se leen de él.
#[derive(Clone)]
struct Lector<'a> {
    v: &'a Value,
    ruta: String,
    registro: &'a Registro,
}

impl<'de> Deserializer<'de> for Lector<'de> {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match self.v {
            Value::Null => visitor.visit_unit(),
            Value::Bool(b) => visitor.visit_bool(*b),
            Value::Number(n) => visitor.visit_u64(n.as_u64().unwrap()),
            Value::String(s) => visitor.visit_borrowed_str(s),
            Value::Array(items) => visitor.visit_seq(Lista {
                items: items.iter(),
                padre: self,
            }),
            Value::Object(map) => visitor.visit_map(Mapa {
                items: map.iter(),
                valor: None,
                padre: self,
            }),
        }
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        if self.v.is_null() {
            visitor.visit_none()
        } else {
            visitor.visit_some(self)
        }
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        campos: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        if let Value::Object(map) = self.v {
            let anotar = |en: &PorRuta, nombres: &mut dyn Iterator<Item = String>| {
                en.borrow_mut()
                    .entry(self.ruta.clone())
                    .or_default()
                    .extend(nombres);
            };
            anotar(&self.registro.mandados, &mut map.keys().cloned());
            anotar(
                &self.registro.pedidos,
                &mut campos.iter().map(|c| c.to_string()),
            );
        }
        self.deserialize_any(visitor)
    }

    forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf unit
        unit_struct newtype_struct seq tuple tuple_struct map enum identifier ignored_any
    }
}

struct Lista<'a> {
    items: std::slice::Iter<'a, Value>,
    padre: Lector<'a>,
}

impl<'de> SeqAccess<'de> for Lista<'de> {
    type Error = Error;
    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        t: T,
    ) -> Result<Option<T::Value>, Error> {
        let Some(v) = self.items.next() else {
            return Ok(None);
        };
        let ruta = format!("{}[].", self.padre.ruta.trim_end_matches('.'));
        t.deserialize(Lector {
            v,
            ruta,
            registro: self.padre.registro,
        })
        .map(Some)
    }
    fn size_hint(&self) -> Option<usize> {
        Some(self.items.len())
    }
}

struct Mapa<'a> {
    items: serde_json::map::Iter<'a>,
    valor: Option<(&'a str, &'a Value)>,
    padre: Lector<'a>,
}

impl<'de> MapAccess<'de> for Mapa<'de> {
    type Error = Error;
    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, k: K) -> Result<Option<K::Value>, Error> {
        let Some((clave, v)) = self.items.next() else {
            return Ok(None);
        };
        self.valor = Some((clave, v));
        k.deserialize(serde::de::value::BorrowedStrDeserializer::new(clave))
            .map(Some)
    }
    fn next_value_seed<T: DeserializeSeed<'de>>(&mut self, t: T) -> Result<T::Value, Error> {
        let (clave, v) = self.valor.take().unwrap();
        let ruta = format!("{}{clave}.", self.padre.ruta);
        t.deserialize(Lector {
            v,
            ruta,
            registro: self.padre.registro,
        })
    }
}
