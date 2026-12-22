//! T4: the row a finished run's work folds under, "Worked for 5.1s", as T3 Code draws it
//! (`deriveTurnFolds` in `MessagesTimeline.logic.ts`, `TurnFoldTimelineRow`, MIT).

use std::collections::HashSet;
use std::ops::Range;

use opencode_kit::model::{Assistant, Message, Notice, Part, ProseText, ToolStatus, Transcript};
use rune::{El, TextStyle, Tx, col, el, icon, row as fila, spacer, text};
use rune_kit::glyphs;

use super::{Entry, Loc};
use crate::TimelineHost;
use crate::activity::events;
use crate::disclosure::Disclosures;
use crate::focus::FocusExt;
use crate::palette::Pal;
use crate::timeline::{RowContent, RowSpec, TurnRowKind};

/// How the key of a run's row starts. It is also what opens it.
const KEY: &str = "w-";

/// Which runs the reader opened, for the projection to know when that changes.
pub(crate) fn opened(expanded: &Disclosures) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let hash = |key: &String| {
        let mut h = DefaultHasher::new();
        key.hash(&mut h);
        h.finish()
    };
    let keys = expanded.iter().filter(|k| k.starts_with(KEY));
    keys.fold(0, |all, key| all ^ hash(key))
}

/// Whether a run of the turn ended and another followed it.
pub(crate) fn ended(entries: &[Entry]) -> bool {
    let idle = entries.iter().position(|e| matches!(e, Entry::Idle));
    idle.is_some_and(|i| entries[i..].iter().any(|e| matches!(e, Entry::Step(_))))
}

/// A run of a turn: its entries, and the rows they project.
struct Run {
    entries: Range<usize>,
    rows: Vec<RowSpec>,
}

/// Puts the work of the finished runs in `rows[base..]`, the turn whose `entries` start at message
/// `start`, under a row of its own, and leaves out what it hides while shut. `running`: the last
/// run hasn't ended, or was stopped and nothing followed it.
pub(crate) fn fold(
    t: &Transcript,
    start: usize,
    entries: &[Entry],
    running: bool,
    open: &dyn Fn(&str) -> bool,
    rows: &mut Vec<RowSpec>,
    base: usize,
) {
    let last = entries.iter().rposition(|e| matches!(e, Entry::Step(_)));
    let mut work = rows.split_off(base).into_iter().peekable();
    // The run being folded, with the ones its subagents woke when they came back.
    let mut group: Vec<Run> = Vec::new();
    let mut launched: HashSet<String> = HashSet::new();
    let mut from = 0;
    while from < entries.len() {
        let idle = entries[from..].iter().position(|e| matches!(e, Entry::Idle));
        let end = idle.map_or(entries.len(), |i| from + i + 1);
        let mut own = Vec::new();
        while let Some(r) = work.next_if(|r| entry_of(r, start).is_none_or(|e| e < end)) {
            own.push(r);
        }
        let woken = entries[from..end].iter().find_map(|e| match e {
            Entry::Skip | Entry::Idle => None,
            Entry::Notice(n) => Some(came_back(n, &launched)),
            Entry::Step(_) => Some(false),
        });
        if woken.is_none() && own.is_empty() {
            from = end;
            continue;
        }
        if woken == Some(false) {
            fold_runs(t, start, entries, open, std::mem::take(&mut group), rows);
            launched.clear();
        }
        launched.extend(own.iter().filter_map(|r| launches(t, start, r)));
        if !running || last.is_some_and(|l| l >= end) {
            own.retain(|r| !reports(t, start, r, &launched));
            group.push(Run { entries: from..end, rows: own });
        } else {
            fold_runs(t, start, entries, open, std::mem::take(&mut group), rows);
            rows.append(&mut own);
        }
        from = end;
    }
    fold_runs(t, start, entries, open, group, rows);
    rows.extend(work);
}

fn fold_runs(
    t: &Transcript,
    start: usize,
    entries: &[Entry],
    open: &dyn Fn(&str) -> bool,
    runs: Vec<Run>,
    out: &mut Vec<RowSpec>,
) {
    let all = runs.first().zip(runs.last()).map(|(a, b)| a.entries.start..b.entries.end);
    let first = all.into_iter().flat_map(|all| &entries[all]).find_map(|e| match e {
        Entry::Step(a) => Some(*a),
        _ => None,
    });
    let count = runs.len();
    let hidden: Vec<Vec<bool>> = runs.iter().enumerate().map(|(i, r)| hides(t, start, &r.rows, i + 1 < count)).collect();
    let Some(first) = first.filter(|_| hidden.iter().flatten().any(|h| *h)) else {
        return out.extend(runs.into_iter().flat_map(|r| r.rows));
    };
    let key = format!("{KEY}{}", first.id);
    let open = open(&key);
    out.push(RowSpec {
        key,
        content: RowContent::Worked { label: label(t, start, &runs).into(), open, pt: 0.0 },
        streaming: false,
    });
    let shown = runs.into_iter().flat_map(|r| r.rows).zip(hidden.into_iter().flatten());
    out.extend(shown.filter(|(_, hides)| open || !hides).map(|(r, _)| r));
}

/// Which of a finished run's rows go under its row. `woke`: its subagents woke another one, which
/// has the last word, so a short reply of this one is just more work.
fn hides(t: &Transcript, start: usize, run: &[RowSpec], woke: bool) -> Vec<bool> {
    let reply = reply_at(t, run);
    let after = |i: usize| reply.is_some_and(|r| i > r);
    let mut hidden: Vec<bool> = Vec::with_capacity(run.len());
    for (i, r) in run.iter().enumerate() {
        let hides = match &r.content {
            RowContent::TurnText { .. } if pinned_card(t, r) => false,
            RowContent::TurnText { .. } if Some(i) == reply => woke && said_at(t, r).is_some_and(short),
            RowContent::TurnText { .. } => !after(i),
            // A group's pictures go with it.
            RowContent::ToolImages { .. } => hidden.last().copied().unwrap_or(false),
            RowContent::Turn { detail, .. } => match &detail.kind {
                TurnRowKind::Question { .. } | TurnRowKind::Secret { .. } => false,
                TurnRowKind::Subagent { loc } => !after(i) && done(t, start, *loc),
                TurnRowKind::Group { .. } | TurnRowKind::Thought { .. } => true,
                _ => !after(i),
            },
            _ => false,
        };
        hidden.push(hides);
    }
    hidden
}

/// `isSubstantiveReply` in T3's `packages/shared/src/turnFold.ts`, by its length alone.
fn short(body: &ProseText) -> bool {
    body.prefix(1_000).trim().chars().count() < 120
}

fn said_at<'a>(t: &'a Transcript, r: &RowSpec) -> Option<&'a ProseText> {
    let RowContent::TurnText { message, part, .. } = &r.content else {
        return None;
    };
    match step(&t.messages[*message])?.parts.get(*part)? {
        Part::Text { text } => Some(text),
        _ => None,
    }
}

/// T4: an inline HTML preview card stays visible outside "Worked for", without taking the reply's slot.
fn pinned_card(t: &Transcript, r: &RowSpec) -> bool {
    said_at(t, r).is_some_and(|s| s.prefix(32).starts_with("~~~~~~~~t4-host\nhtml:"))
}

/// The run's answer: its last words, or its last card when it said nothing.
fn reply_at(t: &Transcript, run: &[RowSpec]) -> Option<usize> {
    let words = |r: &RowSpec| {
        said_at(t, r).filter(|s| !s.prefix(32).starts_with("~~~~~~~~t4-host\nhtml:")).map(|s| !s.prefix(8).starts_with("```ui"))
    };
    let last = |plain: bool| run.iter().rposition(|r| words(r).is_some_and(|w| w || !plain));
    last(true).or_else(|| last(false))
}

/// A finished subagent of this turn, whose row already tells it.
fn came_back(n: &Notice, launched: &HashSet<String>) -> bool {
    let event = events::notice_event(n).filter(|e| e.kind == events::Kind::Subagent && !e.failed);
    event.is_some_and(|e| e.confirmed_session().is_some_and(|id| launched.contains(id)))
}

/// The subagent a row launched.
fn launches(t: &Transcript, start: usize, r: &RowSpec) -> Option<String> {
    let step = locs(r)?.0.step(&t.messages[start..], false)?;
    step.tool_ref()?;
    let event = crate::activity::label::step_event(&step)?;
    (event.kind == events::Kind::Subagent).then(|| event.confirmed_session().map(str::to_owned))?
}

fn reports(t: &Transcript, start: usize, r: &RowSpec, launched: &HashSet<String>) -> bool {
    let step = locs(r).and_then(|(first, _)| first.step(&t.messages[start..], false));
    r.key.starts_with("a-") && matches!(step, Some(super::Step::Notice(n)) if came_back(n, launched))
}

/// Whether a subagent's row has nothing left to tell: one that still works, or failed, stays.
fn done(t: &Transcript, start: usize, loc: Loc) -> bool {
    let step = loc.step(&t.messages[start..], false);
    let status = step.as_ref().and_then(|s| s.tool_ref()).map(|t| t.status);
    status.is_none_or(|s| *s == ToolStatus::Completed)
}

fn locs(r: &RowSpec) -> Option<(Loc, Loc)> {
    let RowContent::Turn { detail, .. } = &r.content else {
        return None;
    };
    let ends = |all: &[Loc]| Some((*all.first()?, *all.last()?));
    match &detail.kind {
        TurnRowKind::Group { group, .. } => ends(group),
        TurnRowKind::Events { group } | TurnRowKind::Thought { group, .. } | TurnRowKind::Calls { group, .. } => ends(group),
        TurnRowKind::Subagent { loc } | TurnRowKind::Question { loc } | TurnRowKind::Secret { loc } => Some((*loc, *loc)),
        TurnRowKind::Fallback { .. } => None,
    }
}

/// The entry of the turn a row starts at; `None` when it goes with the row above it.
fn entry_of(r: &RowSpec, start: usize) -> Option<usize> {
    match &r.content {
        RowContent::TurnText { message, .. } | RowContent::Error { message, .. } => Some(message - start),
        _ => locs(r).map(|(first, _)| first.entry as usize),
    }
}

fn last_entry(r: &RowSpec, start: usize) -> Option<usize> {
    locs(r).map(|(_, last)| last.entry as usize).or_else(|| entry_of(r, start))
}

fn step(m: &Message) -> Option<&Assistant> {
    match m {
        Message::Assistant(a) => Some(a),
        Message::Note { step, .. } => Some(step),
        _ => None,
    }
}

fn label(t: &Transcript, start: usize, runs: &[Run]) -> String {
    let steps = || {
        let messages = runs.iter().flat_map(|r| &t.messages[start + r.entries.start..start + r.entries.end]);
        messages.filter_map(step)
    };
    let began = steps().next().map(|a| a.created);
    // Each run counts its own time, not the wait until its subagents came back.
    let time = runs.iter().map(|r| took(t, start, r)).try_fold(0, |all, ms| Some(all + ms?));
    let stopped = steps()
        .filter_map(Assistant::failure)
        .any(|f| crate::timeline::interrupted(&f.kind));
    let words = match (stopped, time.map(duration)) {
        (true, Some(d)) => format!("You stopped after {d}"),
        (true, None) => "You stopped this response".into(),
        (false, Some(d)) => format!("Worked for {d}"),
        (false, None) => "Worked".into(),
    };
    // The second line is when the work began, for [`at`].
    match began {
        Some(ms) if ms > 0 => format!("{words}\n{ms}"),
        _ => words,
    }
}

/// How long a run took, until its reply or its last work, whichever ended later.
fn took(t: &Transcript, start: usize, run: &Run) -> Option<i64> {
    let steps = &t.messages[start + run.entries.start..start + run.entries.end];
    // The turn's first run began with the prompt above it; the others, with what woke them.
    let prompt = t.messages[..start].last().filter(|_| run.entries.start == 0);
    let asked = prompt.and_then(|m| match m {
        Message::User { id, .. } => opencode_kit::model::user_created(id),
        _ => None,
    });
    let woken = steps.iter().take_while(|m| step(m).is_none()).find_map(|m| match m {
        Message::Notice(n) => opencode_kit::model::user_created(&n.id),
        _ => None,
    });
    let began = asked.or(woken).or_else(|| steps.iter().find_map(step).map(|a| a.created))?;
    let reply = reply_at(t, &run.rows);
    // A subagent that came back after the reply takes none of the run's time.
    let late = |(i, r): &(usize, &RowSpec)| reply.is_some_and(|at| *i > at) && r.key.starts_with("a-");
    let last = run.rows.iter().enumerate().rfind(|r| !late(r)).and_then(|(_, r)| last_entry(r, start));
    let reply = reply.and_then(|i| entry_of(&run.rows[i], start));
    let ended = |i: usize| {
        let a = step(&t.messages[start + i])?;
        Some(a.completed.get().unwrap_or(a.created))
    };
    let end = [last, reply].into_iter().flatten().filter_map(ended).max()?;
    (end >= began).then_some(end - began)
}

/// The run's row, over the line that closes it.
pub(crate) fn row<S: TimelineHost>(s: &S, p: &Pal, key: &str, label: &str, open: bool) -> El {
    let press = key.to_owned();
    let trigger = fila()
        .key("trigger")
        .role("button")
        .label(said(label).to_owned())
        .expanded(open)
        .w_full()
        .min_w(0.0)
        .h(28.0)
        .center_y()
        .radius(4.0)
        .focus_default(p)
        .hover_group_focus()
        .on_press(move |s: &mut S, tx: &mut Tx| crate::disclosure::press_rows(s, tx, &press))
        .child(words(p, label, open))
        .child(spacer())
        .children(at(p, label, s.now_ms()));
    col().w_full().child(trigger).child(line(p))
}

/// What a label reads, without the time it carries.
fn said(label: &str) -> &str {
    label.split('\n').next().unwrap_or_default()
}

/// When the work began, at the row's end while the pointer is on it (`TimelineRowTimestamp`).
fn at(p: &Pal, label: &str, now: i64) -> Option<El> {
    let ms = label.split_once('\n')?.1.parse().ok()?;
    let when = text(when(ms, now))
        .font(TextStyle::new(12.0, 400.0).lh(16.0))
        .color(p.muted);
    Some(crate::style::hover_reveal(fila().shrink_by(0.0).pr(6.0).child(when)))
}

/// `formatDayAwareTimestamp` in T3's `apps/web/src/timestampFormat.ts`.
fn when(ms: i64, now: i64) -> String {
    use opencode_i18n::date::{Style, format};
    let moment = |ms| crate::turn_errors::moment(rune::LocalTime::at(ms));
    let (at, today) = (moment(ms), moment(now));
    let time = format(Style::Time, at);
    match today.days() - at.days() {
        ..=0 => time,
        1 => format!("yesterday at {time}"),
        _ if at.year == today.year => format!("{}/{} {time}", at.month, at.day),
        _ => format!("{}/{}/{} {time}", at.month, at.day, at.year),
    }
}

/// `formatDuration` in T3's `packages/shared/src/orchestrationTiming.ts`.
fn duration(ms: i64) -> String {
    if ms < 1_000 {
        return format!("{}ms", ms.max(1));
    }
    if ms < 10_000 {
        return format!("{}s", (ms as f64 / 100.0).round() / 10.0);
    }
    let s = (ms + 500) / 1_000;
    if s < 60 {
        return format!("{s}s");
    }
    long(s)
}

/// "Working for 21s", `ms` after the turn began (`formatWorkingTimerNow`).
pub fn working_for(ms: i64) -> String {
    let s = ms.max(0) / 1_000;
    let time = if s < 60 { format!("{s}s") } else { long(s) };
    format!("Working for {time}")
}

fn long(s: i64) -> String {
    let (h, m, s) = (s / 3_600, s % 3_600 / 60, s % 60);
    let mut out = Vec::new();
    if h > 0 {
        out.push(format!("{h}h"));
    }
    if m > 0 {
        out.push(format!("{m}m"));
    }
    if s > 0 || m > 0 {
        out.push(format!("{s}s"));
    }
    out.join(" ")
}

fn words(p: &Pal, label: &str, open: bool) -> El {
    fila()
        .gap(4.0)
        .center_y()
        .child(
            text(said(label).to_owned())
                .font(TextStyle::new(14.0, 400.0).lh(22.75))
                .color(p.muted),
        )
        .child(
            icon(
                if open {
                    &glyphs::CHEVRON_DOWN
                } else {
                    &glyphs::CHEVRON_RIGHT
                },
                14.0,
            )
            .color(p.muted),
        )
}

/// The same row while the turn runs, "Working for 21s" (`WorkingTimelineRow`), without a chevron.
pub(crate) fn working(p: &Pal, label: Option<&rune::LiveText>) -> El {
    let words = |t: String| {
        text(t)
            .key("working-for")
            .font(TextStyle::new(14.0, 400.0).lh(22.75))
            .color(p.muted)
    };
    let words = match label {
        Some(l) => words(l.get().to_string()).live_text_reflow(l),
        None => words("Working...".into()),
    };
    col()
        .w_full()
        .child(fila().w_full().h(28.0).center_y().child(words))
        .child(line(p))
}

fn line(p: &Pal) -> El {
    el().key("worked-line")
        .w_full()
        .h(1.0)
        .mt(7.0)
        .fill(p.border_muted)
}

#[cfg(test)]
mod tests {
    #[test]
    fn durations_read_as_in_t3() {
        let all = [
            (0, "1ms"),
            (999, "999ms"),
            (5_049, "5s"),
            (5_100, "5.1s"),
            (59_500, "1m 0s"),
            (61_000, "1m 1s"),
            (3_600_000, "1h"),
            (3_661_000, "1h 1m 1s"),
        ];
        for (ms, text) in all {
            assert_eq!(super::duration(ms), text);
        }
        assert_eq!(super::working_for(-5), "Working for 0s");
        assert_eq!(super::working_for(21_999), "Working for 21s");
        assert_eq!(super::working_for(60_000), "Working for 1m 0s");
    }
}
