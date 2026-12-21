//! The one-row header: `clauth`, the account feeding now, and the fleet's live
//! sessions and token rate on the left; any tab holding an unseen event, the
//! current tab and the status.claude.ai dot on the right. Narrow widths shed
//! the unseen tabs, then the rate, then the live count, then the tab name, and
//! only then cut the feeding name; the brand and the dot always stay.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::super::app::{App, Tab, ToastKind};
use super::super::theme;
use super::format::truncate;

/// The version the help overlay names beside the mascot.
pub(super) const VERSION: &str = env!("CARGO_PKG_VERSION");

const BRAND: &str = "clauth";

pub(super) fn draw(frame: &mut Frame<'_>, area: Rect, app: &App) {
    let line = Line::from(spans(app, usize::from(area.width)));
    frame.render_widget(Paragraph::new(line).style(theme::base()), area);
}

fn width(spans: &[Span<'_>]) -> usize {
    spans.iter().map(Span::width).sum()
}

/// The header row at `cols` cells.
fn spans(app: &App, cols: usize) -> Vec<Span<'static>> {
    let feeding = app
        .config()
        .state
        .active_profile
        .as_ref()
        .map(ToString::to_string);
    let brand = Span::styled(BRAND, theme::primary().bold());
    let dot = Span::styled(theme::DOT_ON, Style::default().fg(status_dot_color(app)));

    // Optional pieces, most expendable first: each drops whole.
    let pending: Vec<Span<'static>> = Tab::ALL
        .iter()
        .filter(|&&tab| tab != app.tab)
        .filter_map(|&tab| {
            let kind = app.tab_activity[tab.index()]?;
            Some(Span::styled(
                format!("{} ", tab.title().to_lowercase()),
                Style::default().fg(activity_color(kind)),
            ))
        })
        .collect();
    let tps = Span::styled(format!(" · {} t/s", app.tps_rate_text()), theme::muted());
    let live = Span::styled(format!(" · {} live", live_count(app)), theme::muted());
    let tab = Span::styled(
        match app.harness_filter.label_name() {
            Some(harness) if app.tab == Tab::Overview => {
                format!("{} · {harness} ", app.tab.title().to_lowercase())
            }
            _ => format!("{} ", app.tab.title().to_lowercase()),
        },
        theme::muted(),
    );
    let (mut keep_pending, mut keep_tps, mut keep_live, mut keep_tab) = (true, true, true, true);

    let lead = 2 + "feeding ".len();
    let name_w = feeding
        .as_deref()
        .map_or("idle".len(), |n| Span::raw(n).width());
    let fixed = BRAND.len() + lead + 2 + 1;
    let optional = |p: bool, t: bool, l: bool, b: bool| {
        (if p { width(&pending) } else { 0 })
            + if t { tps.width() } else { 0 }
            + if l { live.width() } else { 0 }
            + if b { tab.width() } else { 0 }
    };
    for step in 0..4 {
        if fixed + name_w + optional(keep_pending, keep_tps, keep_live, keep_tab) <= cols {
            break;
        }
        match step {
            0 => keep_pending = false,
            1 => keep_tps = false,
            2 => keep_live = false,
            _ => keep_tab = false,
        }
    }
    let name_room =
        cols.saturating_sub(fixed + optional(keep_pending, keep_tps, keep_live, keep_tab));

    let mut left = vec![brand];
    match feeding {
        Some(name) => {
            left.push(Span::styled("  feeding ", theme::muted()));
            left.push(Span::styled(
                truncate(&name, name_room.max(1)),
                theme::feed(),
            ));
        }
        None => left.push(Span::styled("  idle", theme::muted())),
    }
    if keep_live {
        left.push(live);
    }
    if keep_tps {
        left.push(tps);
    }
    let mut right: Vec<Span<'static>> = Vec::new();
    if keep_pending {
        right.extend(pending);
    }
    if keep_tab {
        right.push(tab);
    }
    right.push(dot);
    let gap = cols.saturating_sub(width(&left) + width(&right));
    left.push(Span::raw(" ".repeat(gap)));
    left.extend(right);
    left
}

/// Live sessions across the fleet, own and delegated together; `—` while the
/// tally cannot be read.
fn live_count(app: &App) -> String {
    match (app.live_sessions.own(), app.live_sessions.delegates()) {
        (None, None) => "—".to_owned(),
        (own, delegates) => (own.unwrap_or(0) + delegates.unwrap_or(0)).to_string(),
    }
}

/// An unseen event's tab, in its event's color.
fn activity_color(kind: ToastKind) -> Color {
    match kind {
        ToastKind::Success => theme::success_color(),
        ToastKind::Danger => theme::spent_color(),
        ToastKind::Warning => theme::warning_color(),
        ToastKind::Info => theme::secondary_color(),
    }
}

fn status_dot_color(app: &App) -> Color {
    use crate::status::Impact;
    match app.status.worst_active_impact() {
        Impact::Critical | Impact::Major => theme::spent_color(),
        Impact::Minor => theme::warning_color(),
        Impact::Maintenance => theme::muted_color(),
        Impact::None | Impact::Other(_) => theme::success_color(),
    }
}

// ── Name shimmer ─────────────────────────────────────────────────────────
//
// The Services tab's save cue sweeps a clay crest over a value; it lived here
// beside the old header gauge and stays as that tab's helper.

const PULSE_SWEEP_MS: u64 = 900;
const PULSE_REST_MS: u64 = 1700;
const PULSE_DEPTH: f32 = 0.4;
const PULSE_CYCLE_MS: u64 = PULSE_SWEEP_MS + PULSE_REST_MS;

pub(super) fn pulse_name_spans(name: &str, style: Style, elapsed_ms: u64) -> Vec<Span<'static>> {
    use std::f32::consts::{PI, TAU};
    let plain = || vec![Span::styled(name.to_string(), style)];
    if theme::tier() != theme::Tier::Full {
        return plain();
    }
    let t = (elapsed_ms % PULSE_CYCLE_MS) as f32;
    let sweep = PULSE_SWEEP_MS as f32;
    if t >= sweep {
        return plain();
    }
    let progress = t / sweep;
    let envelope = (PI * progress).sin();
    let head = progress * TAU;
    // One span per grapheme, never per char: `⚠️` (U+26A0 + U+FE0F) is one
    // grapheme, and a split leaves the base a cell narrow with the selector
    // drawn as nothing. `styled_graphemes` is the same segmentation the
    // buffer draws from (control graphemes dropped), so each unit keeps its
    // bytes and width across sweep frames.
    let source = Span::raw(name);
    let graphemes: Vec<&str> = source
        .styled_graphemes(Style::default())
        .map(|g| g.symbol)
        .collect();
    let len = graphemes.len().max(1) as f32;
    let base = style.fg.unwrap_or_else(theme::text_color);
    graphemes
        .iter()
        .enumerate()
        .map(|(i, symbol)| {
            let col = (i as f32 / len) * TAU;
            let crest = ((col - head).cos() * 0.5 + 0.5).powi(2);
            let lean = f64::from(crest * envelope * PULSE_DEPTH);
            let fg = theme::blend_over(base, theme::accent_2_color(), lean);
            Span::styled((*symbol).to_string(), style.fg(fg))
        })
        .collect()
}

#[cfg(test)]
#[path = "../../../tests/inline/tui_render_header.rs"]
mod tests;
