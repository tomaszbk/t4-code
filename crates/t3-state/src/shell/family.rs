//! Lo que un hilo hereda de los demás: pedidos de sus hijos, trabajo delegado en otro servidor, y si se
//! muestra o queda debajo de su padre.
//!
//! Portado de `packages/client-runtime/src/state/{threadShell,threadTagFilter}.ts` de T3 Code (MIT).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::record::{PendingKind, Remote, Run, Shell};
use super::rules::{Ask, Phase};

/// Los hilos de un servidor y dónde está cada uno.
pub struct Household<'a> {
    pub id: &'a Arc<str>,
    pub phase: Phase,
    pub threads: Vec<&'a Shell>,
    /// Etiquetas que este servidor esconde, si el filtro está prendido.
    pub hidden_tags: Option<&'a [String]>,
    places: HashMap<&'a str, usize>,
}

impl<'a> Household<'a> {
    pub fn new(
        id: &'a Arc<str>,
        phase: Phase,
        threads: Vec<&'a Shell>,
        hidden_tags: Option<&'a [String]>,
    ) -> Self {
        let places = threads.iter().enumerate();
        let places = places.map(|(at, shell)| (&*shell.id, at)).collect();
        Household {
            id,
            phase,
            threads,
            hidden_tags,
            places,
        }
    }

    pub fn place(&self, thread: &str) -> Option<usize> {
        self.places.get(thread).copied()
    }

    fn get(&self, thread: &str) -> Option<&'a Shell> {
        Some(self.threads[self.place(thread)?])
    }
}

/// Todos los servidores juntos.
pub struct Families<'a> {
    pub homes: Vec<Household<'a>>,
    by_id: HashMap<&'a str, usize>,
}

/// Un hilo: servidor y posición.
pub type Place = (usize, usize);

type Asks<'a> = HashMap<&'a str, Ask>;

/// `isChildRunLive`.
fn is_child_live(shell: &Shell) -> bool {
    match shell.activity {
        Some(activity) => activity.is_some(),
        None => matches!(
            shell.status(),
            Run::Preparing | Run::Starting | Run::Running | Run::Waiting
        ),
    }
}

/// `requestOf`.
fn request_of(shell: &Shell) -> Option<Ask> {
    match shell.pending.as_ref()?.kind {
        PendingKind::AuthRefresh => None,
        PendingKind::Input => Some(Ask::Input),
        PendingKind::Approval => Some(Ask::Approval),
    }
}

fn user_only(shell: &Shell) -> bool {
    shell
        .pending
        .as_ref()
        .is_some_and(|pending| pending.user_only)
}

/// `subagentRequest`, con la marca de `rolledUpRequest`. Los subagentes propios del proveedor
/// preguntan en su padre.
fn subagent_ask(shell: &Shell) -> Option<Ask> {
    let is_child = shell.subagent || shell.delegated_from.is_some();
    if !is_child || (shell.subagent && shell.by_provider) {
        return None;
    }
    let waits = shell.waits_on_user();
    let asked = request_of(shell).filter(|_| is_child_live(shell) || user_only(shell));
    match asked.or(waits.then_some(Ask::Input))? {
        Ask::Input if waits || user_only(shell) => Some(Ask::UserInput),
        ask => Some(ask),
    }
}

/// `sideChatRequest`: una charla al costado le pregunta directo a la persona.
fn side_chat_ask(shell: &Shell) -> Option<Ask> {
    request_of(shell).or(shell.waits_on_user().then_some(Ask::Input))
}

/// `wakeIsPending`: el servidor todavía va a despertar al padre para que conteste.
fn is_wake_pending(parent: &Shell, asked: i64) -> bool {
    let after = |at: Option<i64>| at.is_some_and(|at| at >= asked);
    let stopped = matches!(parent.status(), Run::Interrupted | Run::Cancelled);
    parent.status() == Run::Queued
        || !(after(parent.run_requested) || (stopped && after(parent.run_completed.flatten())))
}

/// Un subagente que espera a la persona.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asking {
    pub thread: Arc<str>,
    pub title: String,
    /// El hijo directo del hilo por el que se llega a él: es la tarjeta que se ve ahí.
    pub through: Arc<str>,
    pub at: Option<i64>,
}

/// `childThreadInputsAtom`: los subagentes de `thread`, directos o no, que esperan algo. El que
/// pregunta por una duda puede tener quién le conteste arriba; igual se lo nombra.
pub fn asking(threads: &[Shell], thread: &str) -> Vec<Asking> {
    let by_id: HashMap<&str, &Shell> = threads.iter().map(|one| (&*one.id, one)).collect();
    let through = |child: &Shell| {
        let mut below = child;
        // El tope corta un ciclo, que no debería existir.
        for _ in 0..32 {
            let parent = below.parent.as_deref().filter(|_| below.subagent)?;
            if parent == thread {
                return Some(below.id.clone());
            }
            below = by_id.get(parent)?;
        }
        None
    };
    threads
        .iter()
        .filter(|child| child.pending.is_some() && subagent_ask(child).is_some())
        .filter_map(|child| {
            Some(Asking {
                thread: child.id.clone(),
                title: child.title.clone(),
                through: through(child)?,
                at: child.pending.as_ref()?.at,
            })
        })
        .collect()
}

/// `pendingSubagentRequestsByThread`. `delegated` son las tareas que corren en otros servidores.
fn asks_of<'a>(home: &Household<'a>, delegated: &[(&'a str, Ask)]) -> Asks<'a> {
    let mut asks = Asks::new();
    fn raise<'a>(asks: &mut Asks<'a>, id: &'a str, ask: Ask) {
        let known = asks.entry(id).or_insert(ask);
        *known = (*known).max(ask);
    }
    let climb = |asks: &mut Asks<'a>, first: Option<&'a str>, ask: Ask, from: Option<&'a str>| {
        let mut seen: HashSet<&str> = from.into_iter().collect();
        let mut next = first;
        while let Some(id) = next.filter(|id| seen.insert(id)) {
            let parent = home.get(id);
            // Un padre que trabaja puede contestarle al hijo; uno quieto necesita a la persona.
            if ask == Ask::Input && parent.is_none_or(is_child_live) {
                return;
            }
            raise(asks, id, ask);
            next = parent
                .filter(|parent| parent.subagent || parent.side_chat)
                .and_then(|parent| parent.parent.as_deref());
        }
    };
    for child in home.threads.iter().copied() {
        let parent = child.parent.as_deref();
        if child.side_chat {
            if let (Some(id), Some(ask)) = (parent, side_chat_ask(child)) {
                raise(&mut asks, id, ask);
            }
            continue;
        }
        if !child.subagent {
            continue;
        }
        let Some(ask) = subagent_ask(child) else {
            continue;
        };
        let asked = child.pending.as_ref().and_then(|pending| pending.at);
        if let (Ask::Input, Some(parent), Some(asked)) =
            (ask, parent.and_then(|id| home.get(id)), asked)
            && is_wake_pending(parent, asked)
        {
            continue;
        }
        climb(&mut asks, parent, ask, Some(&*child.id));
    }
    for (parent, ask) in delegated {
        climb(&mut asks, Some(parent), *ask, None);
    }
    asks
}

impl<'a> Families<'a> {
    pub fn new(homes: Vec<Household<'a>>) -> Self {
        let by_id = homes.iter().enumerate();
        let by_id = by_id.map(|(at, home)| (&**home.id, at)).collect();
        Families { homes, by_id }
    }

    fn all(&self) -> impl Iterator<Item = (Place, &'a Shell)> {
        self.homes.iter().enumerate().flat_map(|(home, of)| {
            let threads = of.threads.iter().enumerate();
            threads.map(move |(at, shell)| ((home, at), *shell))
        })
    }

    pub fn find(&self, remote: &Remote) -> Option<Place> {
        let home = *self.by_id.get(&*remote.environment)?;
        Some((home, self.homes[home].place(&remote.thread)?))
    }

    /// `pendingSubagentRequestsAtom` de cada servidor, contando lo que delegaron unos en otros.
    pub fn asks(&self) -> Vec<Asks<'a>> {
        let mut asks: Vec<_> = self.homes.iter().map(|home| asks_of(home, &[])).collect();
        let mut tasks: HashMap<usize, Vec<(Place, &'a Shell, &'a str)>> = HashMap::new();
        for (place, shell) in self.all() {
            if let Some(from) = &shell.delegated_from
                && let Some(home) = self.by_id.get(&*from.environment)
                && *home != place.0
            {
                let of_home = tasks.entry(*home).or_default();
                of_home.push((place, shell, &*from.thread));
            }
        }
        // Cada vuelta resuelve un salto más de la cadena. Las marcas solo crecen, así que termina.
        loop {
            let mut next = Vec::new();
            for (home, tasks) in &tasks {
                let delegated: Vec<_> = tasks
                    .iter()
                    .filter_map(|((runs_in, _), shell, parent)| {
                        let below = asks[*runs_in].get(&*shell.id).copied();
                        Some((*parent, below.max(subagent_ask(shell))?))
                    })
                    .collect();
                if delegated.is_empty() {
                    continue;
                }
                let found = asks_of(&self.homes[*home], &delegated);
                if found != asks[*home] {
                    next.push((*home, found));
                }
            }
            if next.is_empty() {
                return asks;
            }
            for (home, found) in next {
                asks[home] = found;
            }
        }
    }

    /// `remoteWorkAtom`: hilos con una tarea trabajando en otro servidor conectado.
    pub fn remote_work(&self) -> HashSet<Place> {
        let working = self.all().filter(|((home, _), shell)| {
            self.homes[*home].phase == Phase::Connected
                && shell.archived.is_none()
                && shell.is_active()
                && !shell.blocked_on_wait
        });
        working
            .filter_map(|((home, _), shell)| {
                let from = shell.delegated_from.as_ref()?;
                (from.environment != *self.homes[home].id).then(|| self.find(from))?
            })
            .collect()
    }

    /// `delegatedUnderParentAtom`: la tarea va debajo de su padre solo si el padre está a la vista.
    fn is_under_parent(&self, shell: &Shell) -> bool {
        let parent = shell
            .delegated_from
            .as_ref()
            .and_then(|from| self.find(from));
        parent.is_some_and(|(home, at)| self.homes[home].threads[at].archived.is_none())
    }

    /// `hiddenThreadKeys`: los hijos siguen a su padre.
    fn hidden(&self) -> HashSet<Place> {
        if self.homes.iter().all(|home| home.hidden_tags.is_none()) {
            return HashSet::new();
        }
        let mut known: HashMap<Place, bool> = HashMap::new();
        for (place, _) in self.all() {
            let mut chain = Vec::new();
            let mut at = place;
            let hidden = loop {
                if let Some(hidden) = known.get(&at) {
                    break *hidden;
                }
                // Por si hay un ciclo: termina a la vista.
                known.insert(at, false);
                chain.push(at);
                let shell = self.homes[at.0].threads[at.1];
                let parent = match (&shell.parent, &shell.delegated_from) {
                    (Some(parent), _) if !shell.is_listed() => {
                        Some(self.homes[at.0].place(parent).map(|place| (at.0, place)))
                    }
                    (_, from) => from.as_ref().map(|from| self.find(from)),
                };
                match parent {
                    Some(Some(parent)) => at = parent,
                    // Su padre no está cargado: mejor esconderlo que mostrar de más.
                    Some(None) => break true,
                    None => {
                        let tags = self.homes[at.0].hidden_tags.unwrap_or_default();
                        break tags.iter().any(|tag| shell.tags.contains(tag));
                    }
                }
            };
            for at in chain {
                known.insert(at, hidden);
            }
        }
        known
            .into_iter()
            .filter(|(_, hidden)| *hidden)
            .map(|(place, _)| place)
            .collect()
    }

    /// Los hilos con fila propia (`navigationThreadShellsAtom`).
    ///
    /// `is_gone` dice si el servidor de destino ya no tiene la continuación de un hilo mudado.
    pub fn listed(&self, mut is_gone: impl FnMut(&Remote) -> bool) -> Vec<Place> {
        let hidden = self.hidden();
        let mut listed: Vec<(Place, &Shell)> = self
            .all()
            .filter(|(place, shell)| {
                shell.archived.is_none()
                    && shell.is_listed()
                    && !self.is_under_parent(shell)
                    && !hidden.contains(place)
                    && !shell.departed_to.as_ref().is_some_and(|to| {
                        self.by_id.contains_key(&*to.environment)
                            && self.find(to).is_none()
                            && is_gone(to)
                    })
            })
            .collect();
        // De un hilo mudado se muestra solo donde sigue, si eso se muestra.
        if listed.iter().any(|(_, shell)| shell.departed_to.is_some()) {
            let shown: HashSet<Place> = listed.iter().map(|(place, _)| *place).collect();
            listed.retain(|(_, shell)| {
                let to = shell.departed_to.as_ref().and_then(|to| self.find(to));
                !to.is_some_and(|to| shown.contains(&to))
            });
        }
        listed.into_iter().map(|(place, _)| place).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::record::Strings;
    use super::*;
    use serde_json::{Value, json};

    fn shell(id: &str, parent: Option<&str>, more: Value) -> Shell {
        let mut one = json!({ "id": id, "title": id, "status": "running", "lineage": {
            "relationshipToParent": parent.map(|_| "subagent"), "parentThreadId": parent } });
        for (key, value) in more.as_object().unwrap() {
            one[key] = value.clone();
        }
        Shell::read(&one, false, &Strings::default()).unwrap()
    }

    #[test]
    fn los_subagentes_que_esperan() {
        let asks = json!({ "pendingRuntimeRequest": { "kind": "command", "createdAt": "2026-01-01T00:00:00.000Z" } });
        let mut dead = asks.clone();
        dead["status"] = "completed".into();
        let threads = [
            shell("root", None, asks.clone()),
            shell("child", Some("root"), json!({})),
            shell("grandchild", Some("child"), asks.clone()),
            shell("dead", Some("root"), dead),
            shell("elsewhere", Some("other"), asks),
        ];
        let found = asking(&threads, "root");
        let found: Vec<_> = found.iter().map(|a| (&*a.thread, &*a.through)).collect();
        assert_eq!(found, [("grandchild", "child")]);
        assert_eq!(asking(&threads, "child").len(), 1);
        assert!(asking(&threads, "grandchild").is_empty());
    }
}
