//! Arma la barra lateral con lo que se sabe de cada servidor. No usa la red ni mira el reloj.
//!
//! Portado de `partitionThreadList` y `deriveThreadListShelves`,
//! `packages/client-runtime/src/state/threadList.ts` de T3 Code (MIT), con el orden de pasos de
//! `apps/web/src/components/Sidebar.tsx`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::act::grace_ends;
use super::family::{Families, Household, Place};
use super::inbox::Inbox;
use super::record::{Pull, Remote, Shell};
use super::rules::{Phase, View, recedes};
use super::settled::{self, Load, Pages};
use super::sort::List;
use super::state::{Config, State};
use crate::sidebar::{Connection, Environment, Link, Row, Section, Shelf, Sidebar, ThreadKey};

/// Un servidor, tal como está ahora.
pub struct Source<'a> {
    pub id: &'a Arc<str>,
    pub name: &'a str,
    pub phase: Phase,
    pub connection: Connection,
    pub state: &'a State,
    pub config: &'a Config,
    pub pages: &'a Pages,
    /// Hilos que el servidor confirmó que ya no tiene.
    pub missing: &'a HashSet<Arc<str>>,
}

/// Preferencias de este equipo. En T3 las guarda cada cliente, no el servidor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preferences {
    /// `sidebarWorkingShelfEnabled`: los que trabajan van en su propia sección.
    pub working_shelf: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Preferences {
            working_shelf: true,
        }
    }
}

/// Lo que recuerda la lista entre una vez y la siguiente.
#[derive(Debug, Default)]
pub struct Memory {
    pub inbox: Inbox,
    rows: HashMap<ThreadKey, Arc<Row>>,
}

/// Lo que hay que pedir para completar la lista.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Wants {
    /// Servidores, por posición, de los que hace falta otra página de Settled.
    pub pages: Vec<usize>,
    /// Hilos mudados que no están en su destino: preguntarle si todavía existen.
    pub families: Vec<Remote>,
}

impl State {
    /// Los hilos del servidor, más los de las páginas que no están entre ellos
    /// (`threadFamilyRowsMissingFromShell`).
    pub(super) fn with_pages<'a>(&'a self, pages: &'a Pages) -> Vec<&'a Shell> {
        let mut threads: Vec<&Shell> = self.threads().iter().collect();
        if pages.read.is_empty() {
            return threads;
        }
        let cut = self.cut().map_or(0, |cut| cut.sequence);
        let mut present: HashSet<&str> = threads.iter().map(|shell| &*shell.id).collect();
        for page in pages.read.iter().filter(|page| page.sequence >= cut) {
            for shell in &page.threads {
                let stale = self.removed(&shell.id).is_some_and(|at| at > page.sequence);
                if !stale && present.insert(&shell.id) {
                    threads.push(shell);
                }
            }
        }
        threads
    }
}

fn link(pull: &Pull) -> Link {
    Link {
        number: pull.number,
        label: format!("#{}", pull.number),
        url: pull.url.clone(),
        title: pull.title.clone(),
        state: pull.state.clone(),
    }
}

fn row(source: &Source<'_>, view: &View<'_>, section: Section, now: i64) -> Row {
    let shell = view.shell;
    let status = view.status();
    let (unread, woke) = (view.unread(), view.woke(now));
    let text = |text: &str| (!text.is_empty()).then(|| text.to_string());
    let drivers = &source.config.drivers;
    let providers: Vec<_> = view
        .providers()
        .map(|id| drivers.get(id).cloned())
        .collect();
    // Sin saber cuál es el actual no se muestra ninguno.
    let providers = match providers.last() {
        Some(Some(_)) => providers.into_iter().flatten().collect(),
        _ => Vec::new(),
    };
    Row {
        key: ThreadKey {
            environment: source.id.clone(),
            thread: shell.id.clone(),
        },
        title: shell.title.clone(),
        section,
        status,
        unread,
        woke,
        recede: recedes(status, unread, woke),
        project_id: shell.project.to_string(),
        project: source
            .state
            .project(&shell.project)
            .unwrap_or("")
            .to_string(),
        branch: shell.branch.clone(),
        worktree: shell.worktree.clone(),
        providers,
        model: text(&shell.model),
        at: Some(match section {
            Section::Settled => view.settled_at(),
            _ => view.activity_at(),
        }),
        working_since: view.working_since(status),
        snoozed_until: shell.snoozed_until,
        unsettled_at: shell.unsettled_at,
        pinned: shell.pinned_at.is_some(),
        can: view.can(now),
        retitling: shell.retitling,
        retitled: shell.retitled.clone(),
        group: view.group().cloned(),
        group_name: view
            .group()
            .and(shell.group.as_ref())
            .map(|group| group.name.clone()),
        pull_requests: view.pulls().into_iter().map(link).collect(),
        issues: shell
            .issues
            .iter()
            .map(|issue| Link {
                number: issue.key.trim_start_matches('#').parse().unwrap_or(0),
                label: issue.key.clone(),
                url: issue.url.clone(),
                title: issue.title.clone(),
                state: String::new(),
            })
            .collect(),
    }
}

/// Reparte y ordena. `settled_limit` es cuántas de Settled se muestran.
pub fn arrange(
    sources: &[Source<'_>],
    memory: &mut Memory,
    preferences: Preferences,
    settled_limit: usize,
    now: i64,
) -> (Sidebar, Wants) {
    let ids: Vec<Arc<str>> = sources.iter().map(|source| source.id.clone()).collect();
    let homes = sources.iter().map(|source| {
        let threads = source.state.with_pages(source.pages);
        let tags = source.config.hidden_tags.as_deref();
        Household::new(source.id, source.phase, threads, tags)
    });
    let families = Families::new(homes.collect());

    let mut wants = Wants::default();
    let places = families.listed(|to| {
        let source = sources.iter().find(|source| *source.id == to.environment);
        let Some(source) = source.filter(|source| source.state.is_live()) else {
            return false;
        };
        let gone =
            source.state.removed(&to.thread).is_some() || source.missing.contains(&to.thread);
        if !gone {
            wants.families.push(to.clone());
        }
        gone
    });
    let asks = families.asks();
    let remote = families.remote_work();
    let view = |(home, at): Place| {
        let shell = families.homes[home].threads[at];
        let own_state = shell.is_active()
            || matches!(
                shell.runtime(),
                Some(super::record::Run::Idle | super::record::Run::Failed)
            );
        View {
            environment: home,
            shell,
            phase: families.homes[home].phase,
            ask: asks[home].get(&*shell.id).copied(),
            remote_working: !own_state && remote.contains(&(home, at)),
            groups: sources[home].config.groups,
        }
    };
    let views: Vec<View<'_>> = places.into_iter().map(view).collect();
    let list = List {
        views: &views,
        environments: &ids,
    };

    let inbox = &mut memory.inbox;
    if preferences.working_shelf {
        inbox.observe(views.iter().map(|view| (&ids[view.environment], view)), now);
    } else {
        *inbox = Inbox::default();
    }
    let visible: Vec<usize> = (0..views.len()).collect();
    let mut sections: [Vec<usize>; 5] = Default::default();
    for (at, view) in views.iter().enumerate() {
        let section = if view.is_snoozed(now) {
            Section::Snoozed
        } else if view.shell.is_settled() {
            Section::Settled
        } else if view.shell.pinned_at.is_some() {
            Section::Pinned
        } else if preferences.working_shelf
            && view.group().is_none()
            && inbox.is_working(&ids[view.environment], view)
        {
            Section::Working
        } else {
            Section::Active
        };
        sections[section as usize].push(at);
    }
    let [mut pinned, mut active, working, snoozed, settled] = sections;
    list.place_pinned_groups(&mut pinned, &mut active);
    let active = if preferences.working_shelf {
        let mut origins = std::mem::take(&mut inbox.origins);
        let returned = |row: usize| inbox.returned(list.environment(row), &views[row].shell.id);
        let active = list.by_return(active, &visible, returned, &mut origins);
        inbox.origins = origins;
        active
    } else {
        list.by_order_key(active, &visible)
    };

    // Settled: hasta donde está cargado, y de eso lo que entra en el límite.
    let settled = list.settled(settled);
    let held = settled.len();
    let frontier = settled::frontier(sources.iter().map(|source| source.pages));
    let mut shown: Vec<usize> = settled
        .into_iter()
        .filter(|row| frontier.is_none_or(|cursor| cursor.covers(views[*row].shell)))
        .collect();
    if shown.len() < settled_limit
        && let Some(frontier) = frontier
    {
        let at_frontier = sources.iter().enumerate().filter(|(_, source)| {
            source.pages.load == Load::Ready && source.pages.frontier.as_ref() == Some(frontier)
        });
        wants.pages = at_frontier.map(|(at, _)| at).collect();
    }
    shown.truncate(settled_limit);
    let more = (held + unloaded(sources, &views)).saturating_sub(shown.len());

    let refresh_at = views
        .iter()
        .filter_map(|view| view.shell.snoozed_until)
        .filter(|until| *until > now)
        .chain(views.iter().filter_map(|view| grace_ends(view.shell, now)))
        .chain(inbox.deadline())
        .min();
    let mut rows = HashMap::with_capacity(views.len());
    let mut shelf = |section: Section, places: Vec<usize>, more: usize| Shelf {
        section,
        rows: places
            .into_iter()
            .map(|at| {
                let row = row(&sources[views[at].environment], &views[at], section, now);
                let row = match memory.rows.remove(&row.key) {
                    Some(same) if *same == row => same,
                    _ => Arc::new(row),
                };
                rows.insert(row.key.clone(), row.clone());
                row
            })
            .collect(),
        more,
    };
    let shelves = vec![
        shelf(
            Section::Pinned,
            list.adjacent(list.pinned(pinned), false),
            0,
        ),
        shelf(Section::Active, list.adjacent(active, true), 0),
        shelf(
            Section::Working,
            list.adjacent(list.by_send(working), true),
            0,
        ),
        shelf(
            Section::Snoozed,
            list.adjacent(list.by_wake(snoozed), true),
            0,
        ),
        shelf(Section::Settled, list.adjacent(shown, false), more),
    ];
    memory.rows = rows;
    let environments = sources.iter().map(|source| Environment {
        id: source.id.clone(),
        name: source.name.to_string(),
        link: source.connection.clone(),
    });
    let sidebar = Sidebar {
        environments: environments.collect(),
        shelves,
        refresh_at,
    };
    (sidebar, wants)
}

/// `unloadedOlderSettledCount`: las viejas que cuenta el servidor menos las que ya están acá.
fn unloaded(sources: &[Source<'_>], views: &[View<'_>]) -> usize {
    let total: u64 = sources
        .iter()
        .filter_map(|source| source.state.cut())
        .map(settled::Cut::total)
        .sum();
    let held = views.iter().filter(|view| {
        let cut = sources[view.environment].state.cut();
        cut.is_some_and(|cut| view.shell.is_older_settled(cut.before))
    });
    usize::try_from(total)
        .unwrap_or(usize::MAX)
        .saturating_sub(held.count())
}
