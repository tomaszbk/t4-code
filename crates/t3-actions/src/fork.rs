//! Bifurcar un hilo: otro que empieza con todo lo hablado hasta una respuesta.
//!
//! Portado de T3 Code (MIT): `packages/client-runtime/src/state/{threadWorkflows,itemSupport}.ts` y
//! `packages/client-runtime/src/operations/commands.ts`.

use serde_json::{Value, json};
use t3_state::projection::VisibleItem;
use t3_state::record::{flag, id, str_of, text};
use t3_state::{Effect, Projection};

use crate::failure::Failure;
use crate::server::{DISPATCH, Pending, Receipt, Server, typed};

/// Desde dónde se bifurca.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForkPoint {
    /// El hilo donde está la respuesta: no es el abierto si viene de otra bifurcación.
    pub thread: String,
    pub run: String,
}

/// `canForkProjectedAssistantItem`.
fn point(p: &Projection, v: &VisibleItem) -> Option<ForkPoint> {
    let item = &v.item;
    if str_of(item, "type") != "assistant_message" || str_of(item, "status") != "completed" {
        return None;
    }
    let run = text(item, "runId")?;
    let session = text(item, "providerThreadId")
        .and_then(|wanted| p.provider_threads.iter().find(|one| id(one) == wanted))
        .and_then(|thread| text(thread, "providerSessionId"))
        .and_then(|wanted| p.provider_sessions.iter().find(|one| id(one) == wanted));
    // De lo viejo o heredado puede no quedar la sesión: el servidor lo resuelve.
    let knows_how = session.is_none_or(|one| {
        let can = &one["capabilities"];
        let native = flag(&can["threads"], "canForkThread")
            && flag(&can["threads"], "canForkFromTurn")
            && str_of(&can["identity"], "nativeThreadIds") == "strong";
        native || flag(&can["context"], "supportsFullThreadHandoff")
    });
    knows_how.then(|| ForkPoint {
        thread: v.source_thread_id.clone(),
        run: run.into(),
    })
}

/// Desde dónde se bifurca una respuesta, por el id de su ítem. `None`: no se puede.
pub fn fork_point(p: &Projection, item: &str) -> Option<ForkPoint> {
    let mut all = p.visible_turn_items.iter().rev();
    point(p, all.find(|v| id(&v.item) == item)?)
}

/// Lo que bifurca `/fork`: la última respuesta terminada.
pub fn latest_fork_point(p: &Projection) -> Option<ForkPoint> {
    let mut all = p.visible_turn_items.iter().rev();
    all.find_map(|v| point(p, v))
}

impl Server {
    /// Crea el hilo `target` (un id nuevo). `title`: el del hilo del que sale.
    pub fn fork(&self, from: &ForkPoint, target: &str, title: &str) -> Result<Receipt, Failure> {
        let mut payload = typed("thread.fork");
        for (key, value) in [
            ("createdBy", "user"),
            ("creationSource", "web"),
            ("sourceThreadId", from.thread.as_str()),
            ("targetThreadId", target),
        ] {
            payload[key] = value.into();
        }
        payload["sourcePoint"] = json!({ "type": "run", "runId": from.run });
        payload["title"] = Value::from(format!("{title} fork"));
        let effect = Effect::Thread {
            thread: target.into(),
        };
        self.run(Pending::new(DISPATCH, payload, effect))
    }
}
