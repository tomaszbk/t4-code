//! El orden dentro de cada sección. Todas las funciones ordenan posiciones de una lista de [`View`].
//!
//! Portado de `packages/client-runtime/src/state/{threadSort,threadInbox,threadGroups,threadList}.ts`
//! de T3 Code (MIT).

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::rules::View;
use crate::js::locale_compare;

/// Cuánto pueden diferir los relojes de dos servidores.
const CLOCK_SKEW_MS: i64 = 60_000;
/// 26^10 - 1: diez letras.
const KEY_MAX: i64 = 141_167_095_653_375;

/// Dónde cayó el primer hilo de un grupo, por hilo y momento en que se formó el grupo.
pub type Origins = HashMap<(Arc<str>, Arc<str>, i64), i64>;

/// Los hilos de una lista y los servidores de donde salen.
#[derive(Clone, Copy)]
pub struct List<'a> {
    pub views: &'a [View<'a>],
    pub environments: &'a [Arc<str>],
}

impl<'a> List<'a> {
    fn group(&self, at: usize) -> Option<&'a Arc<str>> {
        self.views[at].group()
    }

    fn created(&self, at: usize) -> i64 {
        self.views[at].shell.created
    }

    pub fn environment(&self, at: usize) -> &'a Arc<str> {
        &self.environments[self.views[at].environment]
    }

    /// Desempate por identidad: el mismo id puede estar en dos servidores.
    fn identity(&self, a: usize, b: usize) -> Ordering {
        locale_compare(&self.views[a].shell.id, &self.views[b].shell.id)
            .then_with(|| locale_compare(self.environment(a), self.environment(b)))
    }

    /// `adjacentGroupMembers`: junta a los de un grupo en el lugar del primero.
    pub fn adjacent(&self, rows: Vec<usize>, groups_first: bool) -> Vec<usize> {
        let mut groups: Vec<Vec<usize>> = Vec::new();
        let mut places: HashMap<&str, usize> = HashMap::new();
        for &row in &rows {
            if let Some(id) = self.group(row) {
                let place = *places.entry(id).or_insert_with(|| {
                    groups.push(Vec::new());
                    groups.len() - 1
                });
                groups[place].push(row);
            }
        }
        if groups.is_empty() {
            return rows;
        }
        if groups_first {
            let alone = rows
                .iter()
                .copied()
                .filter(|row| self.group(*row).is_none());
            return groups.iter().flatten().copied().chain(alone).collect();
        }
        let mut result = Vec::with_capacity(rows.len());
        for row in rows {
            match self.group(row) {
                None => result.push(row),
                Some(id) => result.append(&mut groups[places[&**id]]),
            }
        }
        result
    }

    /// `placePinnedGroups`: un fijado se lleva a su grupo a Pinned.
    pub fn place_pinned_groups(&self, pinned: &mut Vec<usize>, active: &mut Vec<usize>) {
        let groups: HashSet<_> = pinned.iter().filter_map(|row| self.group(*row)).collect();
        if groups.is_empty() {
            return;
        }
        active.retain(|row| {
            let moves = self.group(*row).is_some_and(|id| groups.contains(id));
            if moves {
                pinned.push(*row);
            }
            !moves
        });
    }

    /// `sortPinnedThreadsByOrderKey`.
    pub fn pinned(&self, rows: Vec<usize>) -> Vec<usize> {
        let mut own = |row: usize, _: Option<i64>| self.views[row].shell.pin_key.clone();
        let of_groups = self.member_keys(&rows, &rows, &mut own, None, &|_| i64::MIN);
        let mut keyed = Vec::new();
        let mut keyless = Vec::new();
        for row in rows {
            let key = match of_groups.get(&row) {
                Some(key) => key.clone(),
                None => self.views[row].shell.pin_key.clone(),
            };
            match key {
                Some(key) => keyed.push((key, row)),
                None => keyless.push(row),
            }
        }
        keyed.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| self.identity(a.1, b.1)));
        // Sin clave: el más nuevo primero, pero un grupo va en el lugar del más viejo.
        let mut oldest: HashMap<&str, i64> = HashMap::new();
        for &row in &keyless {
            if let Some(id) = self.group(row) {
                let at = oldest.entry(id).or_insert(i64::MAX);
                *at = (*at).min(self.created(row));
            }
        }
        let place = |row: usize| match self.group(row) {
            Some(id) => oldest[&**id],
            None => self.created(row),
        };
        let name = |row: usize| self.group(row).map_or("", |id| &**id);
        keyless.sort_by(|&a, &b| {
            place(b)
                .cmp(&place(a))
                .then_with(|| locale_compare(name(a), name(b)))
                .then_with(|| self.created(a).cmp(&self.created(b)))
                .then_with(|| self.identity(a, b))
        });
        keyed
            .into_iter()
            .map(|(_, row)| row)
            .chain(keyless)
            .collect()
    }

    /// `sortWorkingThreadsBySend`: el último mensaje de la persona primero.
    pub fn by_send(&self, mut rows: Vec<usize>) -> Vec<usize> {
        let sent = |row: usize| {
            let shell = self.views[row].shell;
            let at = match shell.user_authored {
                Some(at) => at,
                None => shell.run_requested.filter(|_| shell.run.is_some()),
            };
            shell.created.max(at.unwrap_or(0)).max(0)
        };
        rows.sort_by(|&a, &b| sent(b).cmp(&sent(a)).then_with(|| self.identity(a, b)));
        rows
    }

    /// `sortSnoozedThreads`: el que vuelve antes primero.
    pub fn by_wake(&self, mut rows: Vec<usize>) -> Vec<usize> {
        rows.sort_by_key(|row| self.views[*row].shell.snoozed_until.unwrap_or(0));
        rows
    }

    /// `sortSettledThreads`. Los empates van en orden de bytes, como los pagina el servidor.
    pub fn settled(&self, mut rows: Vec<usize>) -> Vec<usize> {
        rows.sort_by(|&a, &b| {
            let (a, b) = (&self.views[a], &self.views[b]);
            let newest = b.settled_at().cmp(&a.settled_at());
            newest.then_with(|| a.shell.id.cmp(&b.shell.id))
        });
        rows
    }

    /// `sortInboxThreadsByReturn`: con Working prendida, un hilo va arriba cuando vuelve.
    ///
    /// `visible` son los de todas las secciones: un miembro en pausa le guarda el lugar al grupo.
    pub fn by_return(
        &self,
        rows: Vec<usize>,
        visible: &[usize],
        returned: impl Fn(usize) -> Option<i64>,
        origins: &mut Origins,
    ) -> Vec<usize> {
        let key = |row: usize| self.inbox_key(row, returned(row));
        let mut own = |row: usize, formed: Option<i64>| {
            let since = self.placed_at(row, formed, origins);
            (self.arranged_key(row, since), since)
        };
        self.by_active_key(rows, visible, &key, &mut own)
    }

    /// `sortActiveThreadsByOrderKey`: con Working apagada, el lugar que eligió la persona.
    pub fn by_order_key(&self, rows: Vec<usize>, visible: &[usize]) -> Vec<usize> {
        let own_key = |row: usize| self.views[row].shell.order_key.clone();
        let key = |row: usize| own_key(row).unwrap_or_else(|| order_key_at(self.anchor(row)));
        let mut own = |row: usize, _: Option<i64>| (own_key(row), self.anchor(row));
        self.by_active_key(rows, visible, &key, &mut own)
    }

    /// `activeSortKeys`. `own` da la clave elegida y la hora que la reemplaza si no hay.
    fn by_active_key(
        &self,
        rows: Vec<usize>,
        visible: &[usize],
        key: &dyn Fn(usize) -> String,
        own: &mut dyn FnMut(usize, Option<i64>) -> (Option<String>, i64),
    ) -> Vec<usize> {
        // Prestada por turnos: la misma función da la clave propia y la del primero del grupo.
        let own = std::cell::RefCell::new(own);
        let mut arranged = |row, formed| (own.borrow_mut())(row, formed).0;
        let first = |row, formed| {
            let (key, since) = (own.borrow_mut())(row, Some(formed));
            key.unwrap_or_else(|| order_key_at(since))
        };
        let moved = |row: usize| self.views[row].shell.order_at.unwrap_or(i64::MIN);
        let of_groups = self.member_keys(&rows, visible, &mut arranged, Some(&first), &moved);
        let mut keyed: Vec<(String, usize)> = rows
            .into_iter()
            .map(|row| {
                let of_group = of_groups.get(&row).cloned().flatten();
                (of_group.unwrap_or_else(|| key(row)), row)
            })
            .collect();
        keyed.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| self.identity(a.1, b.1)));
        keyed.into_iter().map(|(_, row)| row).collect()
    }

    /// `activeThreadAnchorTimestampMs`.
    fn anchor(&self, row: usize) -> i64 {
        let shell = self.views[row].shell;
        shell.created.max(shell.unsettled_at.unwrap_or(0)).max(0)
    }

    /// `computeInboxThreadSortKey`.
    fn inbox_key(&self, row: usize, observed: Option<i64>) -> String {
        let shell = self.views[row].shell;
        let run = shell.latest_run();
        let requested = shell.run_requested.filter(|_| run.is_some());
        let completed = run.and_then(|(_, at)| at);
        let returned = self
            .anchor(row)
            .max(requested.unwrap_or(0))
            .max(completed.unwrap_or(0));
        let arranged = match observed {
            None => self.arranged_key(row, returned),
            Some(_) => None,
        };
        arranged.unwrap_or_else(|| order_key_at(returned.max(observed.unwrap_or(0))))
    }

    /// `arrangedInboxKey`: el lugar elegido vale hasta que el hilo vuelve.
    fn arranged_key(&self, row: usize, returned: i64) -> Option<String> {
        let shell = self.views[row].shell;
        let (key, ordered) = (shell.order_key.as_ref()?, shell.order_at?);
        if returned > ordered {
            return None;
        }
        let top = order_key_at(ordered.saturating_add(CLOCK_SKEW_MS));
        Some(if *key < top { top } else { key.clone() })
    }

    fn placed_at(&self, row: usize, formed: Option<i64>, origins: &mut Origins) -> i64 {
        let origin = formed.map_or(0, |formed| self.origin(row, formed, origins));
        self.anchor(row).max(origin)
    }

    /// `inboxOriginAt`: cuándo volvió el primero de un grupo, visto cuando el grupo se formó.
    fn origin(&self, row: usize, formed: i64, origins: &mut Origins) -> i64 {
        let shell = self.views[row].shell;
        let run = shell.latest_run();
        let requested = shell.run_requested.filter(|_| run.is_some()).unwrap_or(0);
        let completed = run.and_then(|(_, at)| at).unwrap_or(0);
        let key = (self.environment(row).clone(), shell.id.clone(), formed);
        if requested > formed || completed > formed {
            return origins.get(&key).copied().unwrap_or(formed);
        }
        let returned = requested.max(completed);
        if formed != i64::MAX {
            origins.insert(key, returned);
        }
        returned
    }

    /// `groupMemberKeys`: las claves que mantienen a cada grupo en el lugar de su primer hilo.
    ///
    /// `own` recibe cuándo se formó el grupo solo para el primero. Sin `first`, vale `own`.
    fn member_keys(
        &self,
        rows: &[usize],
        context: &[usize],
        own: &mut dyn FnMut(usize, Option<i64>) -> Option<String>,
        first: Option<&dyn Fn(usize, i64) -> String>,
        own_at: &dyn Fn(usize) -> i64,
    ) -> HashMap<usize, Option<String>> {
        let mut keys = HashMap::new();
        if rows.iter().all(|row| self.group(*row).is_none()) {
            return keys;
        }
        let listed: HashSet<usize> = rows.iter().copied().collect();
        let mut groups: HashMap<&str, Vec<usize>> = HashMap::new();
        let others = context.iter().filter(|row| !listed.contains(row));
        for &row in rows.iter().chain(others) {
            if let Some(id) = self.group(row) {
                groups.entry(id).or_default().push(row);
            }
        }
        for members in groups.values_mut() {
            if !members.iter().any(|row| listed.contains(row)) {
                continue;
            }
            members.sort_by(|&a, &b| {
                let oldest = self.created(a).cmp(&self.created(b));
                oldest.then_with(|| self.identity(a, b))
            });
            let formed = members.get(1).map_or(i64::MAX, |row| self.created(*row));
            let own_keys: Vec<Option<String>> = members
                .iter()
                .enumerate()
                .map(|(at, &row)| own(row, (at == 0).then_some(formed)))
                .collect();
            let first_has_own = own_keys[0].is_some();
            let place = match first {
                Some(first) if !first_has_own => Some(first(members[0], formed)),
                _ => own_keys[0].clone(),
            };
            let mut floor = place.clone();
            if first_has_own {
                floor = own_keys.iter().flatten().min().cloned();
            }
            for (at, &row) in members.iter().enumerate() {
                let own = if at == 0 { &place } else { &own_keys[at] };
                let key = own.clone().or_else(|| {
                    // Debajo de los creados antes y de los movidos antes de que este existiera.
                    let mut base = floor.as_ref();
                    for (other, key) in members.iter().zip(&own_keys) {
                        if let Some(key) = key
                            && own_at(*other) < self.created(row)
                            && base.is_none_or(|base| key > base)
                        {
                            base = Some(key);
                        }
                    }
                    floor = base.map(|base| format!("{base}n"));
                    floor.clone()
                });
                if listed.contains(&row) {
                    keys.insert(row, key);
                }
            }
        }
        keys
    }
}

/// `activeOrderKeyAt`: una clave que ordena de lo más nuevo a lo más viejo, antes que toda clave
/// elegida a mano (`LEADING_ORDER_TIER`).
pub fn order_key_at(at: i64) -> String {
    let mut value = KEY_MAX - at.clamp(0, KEY_MAX);
    let mut key = [b'0'; 12];
    key[11] = b'n';
    for letter in key[1..11].iter_mut().rev() {
        *letter = b'a' + (value % 26) as u8;
        value /= 26;
    }
    String::from_utf8_lossy(&key).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claves_por_hora() {
        assert_eq!(KEY_MAX, 26i64.pow(10) - 1);
        // Salida de `activeOrderKeyAt` en Node.
        assert_eq!(order_key_at(0), "0zzzzzzzzzzn");
        assert_eq!(order_key_at(1_797_908_645_678), "0zrkdykurxxn");
        assert!(order_key_at(2) < order_key_at(1));
    }
}
