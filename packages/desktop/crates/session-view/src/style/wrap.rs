//! Code-block wrapping state, hover toolbar cards, and shared Markdown style/scope caches.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use rune::{El, Tx, col, icon, row};
use rune_kit::MarkdownStyle;
use rune_theme_opencode::icons as ic;

use super::{CODE, INSTANT, content_w, sides};
use crate::TimelineHost;
use crate::focus::FocusExt;
use crate::palette::Pal;

const SCOPE_CACHE_LEN: usize = 4;
const STYLE_CACHE_LEN: usize = 4;

struct StyleCacheEntry {
    key: (u64, u64),
    style: Rc<MarkdownStyle>,
}

thread_local! {
    static EMPTY_SCOPE: Rc<str> = Rc::from("");
    static SCOPE_CACHE: RefCell<[Option<Rc<str>>; SCOPE_CACHE_LEN]> =
        const { RefCell::new([const { None }; SCOPE_CACHE_LEN]) };
    static SCOPE_NEXT: Cell<usize> = const { Cell::new(0) };
    static STYLE_CACHE: RefCell<[Option<StyleCacheEntry>; STYLE_CACHE_LEN]> =
        const { RefCell::new([const { None }; STYLE_CACHE_LEN]) };
    static STYLE_NEXT: Cell<usize> = const { Cell::new(0) };
}

#[inline]
fn empty_scope() -> Rc<str> {
    EMPTY_SCOPE.with(Rc::clone)
}

/// Reuses the `Rc<str>` allocation for hot streaming `TurnText` row scopes rebuilt at 10-60 Hz.
fn intern_scope(scope: &str) -> Rc<str> {
    if scope.is_empty() {
        return empty_scope();
    }
    SCOPE_CACHE.with_borrow_mut(|slots| {
        if let Some(hit) = slots.iter().flatten().find(|s| s.as_ref() == scope) {
            return Rc::clone(hit);
        }
        let rc: Rc<str> = Rc::from(scope);
        let idx = SCOPE_NEXT.get();
        slots[idx] = Some(Rc::clone(&rc));
        SCOPE_NEXT.set((idx + 1) % SCOPE_CACHE_LEN);
        rc
    })
}

/// Per-markdown code-block wrapping state (`Settings › Timeline › Wrap code blocks` plus any
/// per-block hover toggles keyed by `"{scope}:{index}"`).
#[derive(Clone)]
pub struct CodeWrap {
    pub default: bool,
    pub scope: Rc<str>,
    pub overrides: Option<Rc<HashMap<String, bool>>>,
    /// When set, `code_card` evaluates narrow-pane overflow for top-level code blocks via a
    /// boolean `layout_with` predicate on this column frame key instead of reading exact width.
    pub(crate) overflow_frame: Option<Rc<str>>,
}

impl Default for CodeWrap {
    fn default() -> Self {
        Self {
            default: false,
            scope: empty_scope(),
            overrides: None,
            overflow_frame: None,
        }
    }
}

impl CodeWrap {
    pub fn of<S: TimelineHost>(s: &S, scope: &str) -> Self {
        // Fast-path empty overrides with zero map scan or allocation, and allocate a scoped map
        // only when at least one override matches `<scope>:<n>`.
        let overrides = s
            .code_wrap_overrides()
            .filter(|m| !m.is_empty())
            .and_then(|m| {
                let mut scoped = HashMap::new();
                for (k, &on) in m {
                    if k.strip_prefix(scope).is_some_and(|r| r.starts_with(':')) {
                        scoped.insert(k.clone(), on);
                    }
                }
                (!scoped.is_empty()).then(|| Rc::new(scoped))
            });
        Self {
            default: s.wrap_code_blocks(),
            scope: intern_scope(scope),
            overrides,
            overflow_frame: None,
        }
    }

    /// Stable non-empty Markdown identity scope without host wrap overrides (for reasoning parts).
    pub(crate) fn scoped(scope: &str) -> Self {
        Self {
            default: false,
            scope: intern_scope(scope),
            overrides: None,
            overflow_frame: None,
        }
    }

    pub(crate) fn with_overflow_frame(mut self, frame: Option<Rc<str>>) -> Self {
        self.overflow_frame = frame;
        self
    }
}

/// Strips optional CommonMark blockquote/list-marker prefixes before a fence opener.
#[inline]
pub(crate) fn strip_fence_container(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len()
        && matches!(
            bytes[i],
            b' ' | b'\t' | b'>' | b'-' | b'*' | b'+' | b'.' | b')' | b'0'..=b'9'
        )
    {
        i += 1;
    }
    &line[i..]
}

/// Scans only CommonMark fence opening lines (backtick or tilde fences after optional container prefix)
/// for a `mermaid` language tag or HTML/backslash escape (`&` / `\\`, e.g. `merm&#97;id`),
/// skipping prose scans and avoiding `diagram_frame` wiring on regular code blocks.
pub(crate) fn may_have_mermaid_diagram(s: &str) -> bool {
    for line in s.lines() {
        let stripped = strip_fence_container(line);
        let rest = stripped.as_bytes();
        let fence = match rest.first().copied() {
            Some(b @ (b'`' | b'~')) => b,
            _ => continue,
        };
        let ticks = rest.iter().take_while(|&&b| b == fence).count();
        if ticks < 3 {
            continue;
        }
        let info = &stripped[ticks..];
        let info = info.trim_start_matches([' ', '\t']);
        let word = info
            .split(|c: char| c.is_whitespace() || c == ',')
            .next()
            .unwrap_or("");
        if word.eq_ignore_ascii_case("mermaid") || word.contains('&') || word.contains('\\') {
            return true;
        }
    }
    false
}

/// Returns a shared `Rc<MarkdownStyle>` cached by 128-bit style hash so `10-60 Hz` rebuilds of
/// replies containing diagrams skip `Rc::new(style.clone())`.
pub(super) fn shared_markdown_style(style: &MarkdownStyle) -> Rc<MarkdownStyle> {
    let mut fx = rustc_hash::FxHasher::default();
    style.hash(&mut fx);
    let mut sip = DefaultHasher::new();
    style.hash(&mut sip);
    let key = (fx.finish(), sip.finish());
    STYLE_CACHE.with_borrow_mut(|slots| {
        if let Some(hit) = slots.iter().flatten().find(|e| e.key == key) {
            return Rc::clone(&hit.style);
        }
        let rc = Rc::new(style.clone());
        let idx = STYLE_NEXT.get();
        slots[idx] = Some(StyleCacheEntry {
            key,
            style: Rc::clone(&rc),
        });
        STYLE_NEXT.set((idx + 1) % STYLE_CACHE_LEN);
        rc
    })
}

/// A code block with Desktop's hover toolbar (`markdown.css`'s `markdown-code-toolbar`): optional
/// plugin actions, per-block Wrap button (when the block overflows), and Copy button, sitting 4 pt
/// in from the top right over an opaque background fade that stops 1 pt inside the block's 0.5 pt
/// border (`anomalyco/opencode#64545`, `#64576`).
#[allow(dead_code)]
fn code_line_width_cached(source: &str) -> f32 {
    const KEPT: usize = 512;
    thread_local! {
        static CACHE: RefCell<crate::timeline::lru::SessionLru<(u64, usize, u64), f32, KEPT>> =
            RefCell::new(crate::timeline::lru::SessionLru::new());
        static PITCH: Cell<Option<(u64, bool, f32)>> = const { Cell::new(None) };
    }
    if source.is_empty() {
        return 0.0;
    }
    let epoch = rune::text::font_epoch();
    let mut h = DefaultHasher::new();
    source.hash(&mut h);
    let key = (h.finish(), source.len(), epoch);
    CACHE.with_borrow_mut(|c| {
        *c.get_or_insert_with(key, || {
            let (fixed_pitch, wide_ascii) = match PITCH.get() {
                Some((e, fp, wa)) if e == epoch => (fp, wa),
                _ => {
                    let w0 = rune::text::measure("0", &[], CODE, None).0;
                    let wi = rune::text::measure("i", &[], CODE, None).0;
                    let ww = rune::text::measure("W", &[], CODE, None).0;
                    let fp = w0 > 0.0 && (w0 - wi).abs() < 0.01 && (w0 - ww).abs() < 0.01;
                    let wa = w0.max(wi).max(ww).max(CODE.size) * 1.1;
                    PITCH.set(Some((epoch, fp, wa)));
                    (fp, wa)
                }
            };
            let mut max_w = 0.0f32;
            let mut widest_ascii: Option<(usize, &str)> = None;
            for raw in source.split('\n') {
                let trimmed = raw.strip_suffix('\r').unwrap_or(raw);
                for line in trimmed.split('\r') {
                    if line.is_empty() {
                        continue;
                    }
                    let bytes = line.as_bytes();
                    if fixed_pitch
                        && bytes
                            .iter()
                            .all(|&b| (0x20..0x7f).contains(&b) || b == b'\t')
                    {
                        let mut cols = 0usize;
                        for &b in bytes {
                            cols += if b == b'\t' { 4 - (cols % 4) } else { 1 };
                        }
                        if widest_ascii.is_none_or(|(best, _)| cols > best) {
                            widest_ascii = Some((cols, line));
                        }
                    } else if !bytes.contains(&b'\t')
                        && bytes.iter().all(|&b| (0x20..0x7f).contains(&b))
                        && (bytes.len() as f32) * wide_ascii <= max_w
                    {
                        continue;
                    } else {
                        max_w = max_w.max(rune::text::measure(line, &[], CODE, None).0);
                    }
                }
            }
            if let Some((_, line)) = widest_ascii {
                max_w = max_w.max(rune::text::measure(line, &[], CODE, None).0);
            }
            max_w
        })
        .0
    })
}

#[allow(dead_code)]
fn code_card_overflows(
    c: &rune_kit::CodeFrame<'_>,
    scale: f32,
    overflow_frame: Option<&str>,
) -> bool {
    if c.overflows_at(scale) {
        return true;
    }
    let Some(frame) = overflow_frame else {
        return false;
    };
    let widest = code_line_width_cached(c.source);
    if widest <= 0.0 {
        return false;
    }
    let s = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let border_side = (0.5 * s + 1.0 / 64.0).floor().max(1.0) / s;
    let needed = widest + 24.0 + 2.0 * border_side;
    let max_w = content_w().max(0.0);
    let side_pad = sides();
    let pred = move |r: [f32; 4]| (r[2] - side_pad).clamp(0.0, max_w) < needed;
    rune::memo::layout_with("timeline-area", pred)
        .or_else(|| rune::memo::layout_with(frame, pred))
        .unwrap_or(false)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn code_card<S: TimelineHost>(
    p: &Pal,
    card: El,
    c: &rune_kit::CodeFrame<'_>,
    copied: &[String],
    wrap_default: bool,
    scope: &str,
    overflow_frame: Option<&str>,
    code_index_offset: usize,
) -> El {
    let abs_index = c.index + code_index_offset;
    let key = copy_key("code-copy", &(abs_index, c.source));
    let copy = copy_button::<S>(
        p,
        c.source,
        key,
        opencode_i18n::t!("ui.message.copy"),
        copied,
    );
    let actions = if c.open {
        Vec::new()
    } else {
        S::code_block_actions(p, c.language, c.source)
    };
    let (own, below) = if c.open {
        (Vec::new(), None)
    } else {
        S::code_block_own(p, &format!("{scope}:{abs_index}"), c.language, c.source)
    };
    // T4: T3 offers it on every block, not only on those that overflow.
    let _ = overflow_frame;
    let wrap = (!c.open)
        .then(|| wrap_button::<S>(p, format!("{scope}:{abs_index}"), c.wrapped, wrap_default));
    // T4: T3 Code's `MarkdownCodeBlockFrame` (`components/chat/MarkdownCodeBlock.tsx`, MIT): one
    // rounded surface with the language and the buttons in a header of its own.
    let language = c
        .language
        .filter(|l| !l.is_empty())
        .unwrap_or("text")
        .to_owned();
    let title = match language_icon(&language) {
        Some(glyph) => row()
            .grow(1.0)
            .label(language)
            .child(icon(glyph, 14.0).color(p.text)),
        None => row().grow(1.0).shrink().min_w(0.0).child(
            rune::text(language)
                .font(
                    rune::TextStyle::new(11.0, 400.0)
                        .lh(16.0)
                        .family(rune::Family::Mono),
                )
                .color(p.text.alpha(0.72))
                .truncate()
                .shrink()
                .min_w(0.0),
        ),
    };
    let header = row()
        .key("code-header")
        .w_full()
        .pt(6.0)
        .pr(6.0)
        .pl(12.0)
        .gap(8.0)
        .center_y()
        .child(title)
        .child(
            row()
                .key("code-actions")
                .gap(2.0)
                .children(wrap)
                .children(actions)
                .children(own)
                .child(copy),
        );
    col()
        .w_full()
        .radius(8.0)
        .fill(p.code_bg)
        .border(
            1.0,
            if p.dark {
                rune::Color::TRANSPARENT
            } else {
                p.border
            },
        )
        .child(header)
        .child(card)
        .children(below)
}

/// T4: the icon a file in `language` has, or `None` when it would be the plain one, as T3's
/// `syntheticFileNameForLanguageId` and `hasSpecificPierreIconForFileName`.
fn language_icon(language: &str) -> Option<&'static rune::Icon> {
    use rune_theme_opencode::file_icons::file;
    let l = language.to_ascii_lowercase();
    let ext = match &*l {
        "typescript" => "ts",
        "javascript" => "js",
        "python" => "py",
        "rust" => "rs",
        "markdown" => "md",
        "ruby" => "rb",
        "kotlin" => "kt",
        "csharp" => "cs",
        "yaml" => "yml",
        "bash" | "shell" | "zsh" | "fish" | "console" => "sh",
        "text" | "txt" | "plain" | "plaintext" => return None,
        other => other,
    };
    let glyph = file(&format!("file.{ext}"));
    (!std::ptr::eq(glyph, file("file.unknown-kind"))).then_some(glyph)
}

/// The 24 pt ghost button that toggles soft-wrapping for one code block (`markdown.tsx:240-264`).
fn wrap_button<S: TimelineHost>(p: &Pal, key: String, wrapped: bool, wrap_default: bool) -> El {
    let label = if wrapped {
        opencode_i18n::t!("ui.message.unwrapLines")
    } else {
        opencode_i18n::t!("ui.message.wrapLines")
    };
    row()
        .key("wrap")
        .role("button")
        .label(label)
        .help(label)
        .help_above()
        .size(24.0, 24.0)
        .center()
        .radius(6.0)
        .focus_default(p)
        .hover(p.hover)
        .press(p.pressed)
        .fill(if wrapped {
            p.hover
        } else {
            rune::Color::TRANSPARENT
        })
        .hover_motion(INSTANT, INSTANT)
        .on_press(move |s: &mut S, _tx: &mut Tx| {
            let next = !wrapped;
            // Choosing the default again follows Settings › Timeline › Wrap code blocks from then on.
            s.set_code_wrap_override(key.clone(), (next != wrap_default).then_some(next));
        })
        .child(icon(&ic::TEXT_WRAP, 14.0).color(p.icon_muted))
}

/// A copy button's `copied::mark_copied` mark: `prefix` and a hash of `what`.
fn copy_key(prefix: &str, what: &impl Hash) -> String {
    let mut h = DefaultHasher::new();
    what.hash(&mut h);
    format!("{prefix}-{:016x}", h.finish())
}

/// The 24 pt ghost button that copies `text`, its glyph a tick for a moment after (while
/// `copied` holds its `key`), its tooltip `label` until then.
fn copy_button<S: TimelineHost>(
    p: &Pal,
    text: &str,
    key: String,
    label: &'static str,
    copied: &[String],
) -> El {
    let done = copied.contains(&key);
    let glyph = icon(if done { &ic::CHECK } else { &ic::OUTLINE_COPY }, 14.0).color(p.icon_muted);
    crate::copied::icon_button::<S>(p, "copy", key, done, label, true, glyph, text.to_owned())
}
