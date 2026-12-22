//! T4: the compact rows of a run, as T3 Code lists them (`WorkLog.tsx`,
//! `TimelineToolActivityIcon.tsx`, MIT): a 16 pt icon with no box, and the words 28 pt in.

use rune::{Color, El, Icon, LoopSpec, Transition, el, icon, row};

use super::icons::{RUN_ARC, RUN_RING};
use super::{ROW_H, TileState};
use crate::palette::Pal;

/// Where a row's words start.
pub(crate) const WORDS_X: f32 = 28.0;

macro_rules! lucide {
    ($($name:ident $id:literal $body:literal)*) => {$(
        pub(crate) static $name: Icon = Icon {
            name: $id,
            view: 24.0,
            body: concat!(
                r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"#,
                $body,
                "</g>",
            ),
        };
    )*};
}

// Lucide (ISC).
lucide! {
    TERMINAL "mark-terminal" r#"<path d="M12 19h8"/><path d="m4 17 6-6-6-6"/>"#
    BRAIN "mark-brain" r#"<path d="M12 18V5"/><path d="M15 13a4.17 4.17 0 0 1-3-4 4.17 4.17 0 0 1-3 4"/><path d="M17.598 6.5A3 3 0 1 0 12 5a3 3 0 1 0-5.598 1.5"/><path d="M17.997 5.125a4 4 0 0 1 2.526 5.77"/><path d="M18 18a4 4 0 0 0 2-7.464"/><path d="M19.967 17.483A4 4 0 1 1 12 18a4 4 0 1 1-7.967-.517"/><path d="M6 18a4 4 0 0 1-2-7.464"/><path d="M6.003 5.125a4 4 0 0 0-2.526 5.77"/>"#
    BOT "mark-bot" r#"<path d="M12 8V4H8"/><rect width="16" height="12" x="4" y="8" rx="2"/><path d="M2 14h2"/><path d="M20 14h2"/><path d="M15 13v2"/><path d="M9 13v2"/>"#
    PEN "mark-square-pen" r#"<path d="M12 3H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7"/><path d="M18.375 2.625a1 1 0 0 1 3 3l-9.013 9.014a2 2 0 0 1-.853.505l-2.873.84a.5.5 0 0 1-.62-.62l.84-2.873a2 2 0 0 1 .506-.852z"/>"#
    EYE "mark-eye" r#"<path d="M2.062 12.348a1 1 0 0 1 0-.696 10.75 10.75 0 0 1 19.876 0 1 1 0 0 1 0 .696 10.75 10.75 0 0 1-19.876 0"/><circle cx="12" cy="12" r="3"/>"#
    SEARCH "mark-search" r#"<path d="m21 21-4.34-4.34"/><circle cx="11" cy="11" r="8"/>"#
    GLOBE "mark-globe" r#"<circle cx="12" cy="12" r="10"/><path d="M12 2a14.5 14.5 0 0 0 0 20 14.5 14.5 0 0 0 0-20"/><path d="M2 12h20"/>"#
    WRENCH "mark-wrench" r#"<path d="M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.106-3.105c.32-.322.863-.22.983.218a6 6 0 0 1-8.259 7.057l-7.91 7.91a1 1 0 0 1-2.999-3l7.91-7.91a6 6 0 0 1 7.057-8.259c.438.12.54.662.219.984z"/>"#
    INFO "mark-info" r#"<circle cx="12" cy="12" r="10"/><path d="M12 16v-4"/><path d="M12 8h.01"/>"#
    CHECK "mark-check" r#"<path d="M20 6 9 17l-5-5"/>"#
    CROSS "mark-x" r#"<path d="M18 6 6 18"/><path d="m6 6 12 12"/>"#
    STOP "mark-circle-stop" r#"<circle cx="12" cy="12" r="10"/><rect x="9" y="9" width="6" height="6" rx="1"/>"#
}

/// The column of a row's icon. `gap`: what the row itself leaves before its words.
pub(crate) fn mark(glyph: &'static Icon, ink: Color, gap: f32) -> El {
    row()
        .key("mark")
        .size(WORDS_X - gap, ROW_H)
        .shrink_by(0.0)
        .center_y()
        .pl(2.0)
        .transition(Transition::none())
        .child(icon(glyph, 16.0).key("glyph").color(ink).a11y_hidden())
}

/// How a subagent is doing, after its time (`SubagentTimelineLink`).
pub(crate) fn state(p: &Pal, state: TileState, reduced_motion: bool) -> Option<El> {
    const SIDE: f32 = 14.0;
    let still = |glyph, ink| Some(icon(glyph, SIDE).key("state").color(ink).shrink_by(0.0).a11y_hidden());
    match state {
        TileState::Done => still(&CHECK, p.success),
        TileState::Failed => still(&CROSS, p.danger),
        TileState::Stopped => still(&STOP, p.muted),
        TileState::Running => {
            let mut arc = icon(&RUN_ARC, 12.0).key("arc").absolute(0.0, 0.0).color(p.muted);
            if !reduced_motion {
                arc = arc.looping(LoopSpec::rotation(0.9).fps(30.0));
            }
            let ring = icon(&RUN_RING, 12.0).key("ring").absolute(0.0, 0.0).color(p.muted).opacity(0.28);
            Some(el().key("state").size(12.0, 12.0).mx(1.0).shrink_by(0.0).child(ring).child(arc).a11y_hidden())
        }
        _ => None,
    }
}
