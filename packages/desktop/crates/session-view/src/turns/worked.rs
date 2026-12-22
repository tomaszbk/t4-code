//! T4: the row a finished turn's work folds under, "Worked for 5.1s", as T3 Code draws it
//! (`deriveTurnFolds` in `MessagesTimeline.logic.ts`, `TurnFoldTimelineRow`, MIT).

use std::ops::Range;
use std::rc::Rc;

use opencode_kit::model::{Assistant, Message, Transcript};
use rune::{El, TextStyle, col, el, icon, row, text};
use rune_kit::glyphs;

use crate::palette::Pal;
use crate::timeline::{RowContent, RowSpec, TurnRowKind};

fn step(m: &Message) -> Option<&Assistant> {
    match m {
        Message::Assistant(a) => Some(a),
        Message::Note { step, .. } => Some(step),
        _ => None,
    }
}

/// Gives the turn's first group of work its row: `rows` are the finished turn's `turn`.
pub(crate) fn mark(t: &Transcript, turn: Range<usize>, rows: &mut [RowSpec]) {
    let first = rows.iter_mut().find_map(|r| match &mut r.content {
        RowContent::Turn { detail, .. } => match &mut detail.kind {
            TurnRowKind::Group {
                fold: None, worked, ..
            } => Some(worked),
            _ => None,
        },
        _ => None,
    });
    if let Some(worked) = first {
        *worked = label(t, turn).map(Rc::new);
    }
}

fn label(t: &Transcript, turn: Range<usize>) -> Option<String> {
    let all = t.messages.get(turn.clone())?;
    let start = t.messages[..turn.start]
        .last()
        .and_then(|m| match m {
            Message::User { id, .. } => opencode_kit::model::user_created(id),
            _ => None,
        })
        .or_else(|| all.iter().find_map(step).map(|a| a.created));
    let end = all
        .iter()
        .filter_map(step)
        .filter_map(|a| a.completed.get())
        .max();
    let stopped = all
        .iter()
        .filter_map(step)
        .filter_map(Assistant::failure)
        .any(|f| crate::timeline::interrupted(&f.kind));
    let time = start
        .zip(end)
        .filter(|(a, b)| b >= a)
        .map(|(a, b)| duration(b - a));
    let words = match (stopped, time) {
        (true, Some(d)) => format!("You stopped after {d}"),
        (true, None) => "You stopped this response".into(),
        (false, Some(d)) => format!("Worked for {d}"),
        (false, None) => "Worked".into(),
    };
    // The second line is when the work began, for [`at`].
    Some(match all.iter().find_map(step).map(|a| a.created) {
        Some(ms) if ms > 0 => format!("{words}\n{ms}"),
        _ => words,
    })
}

/// What a label reads, without the time it carries.
pub(super) fn said(label: &str) -> &str {
    label.split('\n').next().unwrap_or_default()
}

/// When the work began, at the row's end while the pointer is on it (`TimelineRowTimestamp`).
pub(super) fn at(p: &Pal, label: &str, now: i64) -> Option<El> {
    let ms = label.split_once('\n')?.1.parse().ok()?;
    let when = text(when(ms, now))
        .font(TextStyle::new(12.0, 400.0).lh(16.0))
        .color(p.muted);
    Some(crate::style::hover_reveal(row().shrink_by(0.0).pr(6.0).child(when)))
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

pub(super) fn words(p: &Pal, label: &str, open: bool) -> El {
    row()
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
        .child(row().w_full().h(28.0).center_y().child(words))
        .child(line(p))
}

pub(super) fn line(p: &Pal) -> El {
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
