//! Valores que el contrato completa al leer un registro viejo o abreviado.
//!
//! De los `Schema.withDecodingDefault` de `packages/contracts/src/orchestrationV2.ts` que aparecen en
//! los registros de un hilo. El cliente oficial los pone al decodificar cada evento, y el servidor al
//! leer su base: sin esto, a un registro que llegó por evento le faltan campos que el servidor sí da.

use serde_json::{Value, json};

/// Completa el registro que trae un evento de este tipo.
pub fn fill(kind: &str, payload: &mut Value) {
    let Some(record) = payload.as_object_mut() else {
        return;
    };
    let mut set = |name: &str, value: Value| {
        if !record.contains_key(name) {
            record.insert(name.to_string(), value);
        }
    };
    match kind {
        "provider-thread.updated" => {
            set("pendingBackgroundTasks", json!([]));
            set("contextUsage", Value::Null);
            set("nativeMetadata", Value::Null);
            set("goal", Value::Null);
        }
        "provider-session.attached" | "provider-session.updated" => {
            set("extensionStatuses", json!([]));
            if let Some(Value::Object(capabilities)) = record.get_mut("capabilities") {
                capabilities
                    .entry("runtimePolicy")
                    .or_insert_with(|| json!({ "enforcement": "client-boundary" }));
            }
        }
        _ if kind.starts_with("thread.") => {
            set("settledOverride", Value::Null);
            set("settledAt", Value::Null);
            set("lastVisitedAt", Value::Null);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completa_sin_pisar() {
        let mut thread = json!({ "id": "p", "goal": "x" });
        fill("provider-thread.updated", &mut thread);
        assert_eq!(
            thread,
            json!({ "id": "p", "goal": "x", "pendingBackgroundTasks": [], "contextUsage": null, "nativeMetadata": null })
        );
        let mut session = json!({ "capabilities": { "turns": 1 } });
        fill("provider-session.updated", &mut session);
        assert_eq!(
            session["capabilities"]["runtimePolicy"]["enforcement"],
            "client-boundary"
        );
        let mut run = json!({ "id": "r" });
        fill("run.updated", &mut run);
        assert_eq!(run, json!({ "id": "r" }));
    }
}
