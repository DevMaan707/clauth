//! Shared formatters and style helpers used across multiple screens.
//! Screen-only helpers stay in their own modules.

use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveDateTime, Timelike, Weekday};
use ratatui::style::Style;
use ratatui::text::Span;

use super::super::theme;
pub(super) use crate::format::{grapheme_cell_width, grapheme_cells};
use crate::profile::{AppState, ClockFormat, ResetDisplay};
use crate::usage::{
    PlanEnd, ProfileActivity, UsageWindow, humanize_duration, iso_to_epoch_secs, now_epoch_secs,
};

pub(super) fn fixed(value: &str, width: usize) -> String {
    let (mut content, pad) = fixed_split(value, width);
    content.push_str(&pad);
    content
}

/// Keep whole graphemes from `value`, front to back, while they fit `budget`
/// cells. Returns the kept prefix and its cell count.
pub(super) fn prefix_in_cells(value: &str, budget: usize) -> (String, usize) {
    let mut out = String::new();
    let mut used = 0usize;
    for grapheme in Span::raw(value).styled_graphemes(Style::default()) {
        let w = grapheme_cell_width(grapheme.symbol);
        if used + w > budget {
            break;
        }
        out.push_str(grapheme.symbol);
        used += w;
    }
    (out, used)
}

/// Drop each trailing grapheme whose base character is `…`, so a cut that kept
/// an ellipsis (with a combining mark or not) never doubles it with the
/// always-on `…`. Walks the same `styled_graphemes` source as
/// [`prefix_in_cells`], whose output feeds it, so no grapheme is re-segmented;
/// the kept symbols are re-concatenated, never indexed back into the raw
/// string, so a control grapheme the walk drops cannot shift the cut.
pub(super) fn trim_trailing_ellipsis_graphemes(name: &str) -> String {
    let mut graphemes: Vec<String> = Span::raw(name)
        .styled_graphemes(Style::default())
        .map(|g| g.symbol.to_owned())
        .collect();
    while graphemes.last().is_some_and(|g| g.starts_with('\u{2026}')) {
        graphemes.pop();
    }
    graphemes.join("")
}

/// The graphemes of `value` in reverse order, joined (control graphemes
/// dropped, matching the renderer).
fn reversed_graphemes(value: &str) -> String {
    let mut graphemes: Vec<String> = Span::raw(value)
        .styled_graphemes(Style::default())
        .map(|g| g.symbol.to_owned())
        .collect();
    graphemes.reverse();
    graphemes.into_iter().collect()
}

/// Truncate `value` to `width` display cells with a trailing `…`, splitting
/// between graphemes — never inside one, so `⚠️` (two chars, one two-cell
/// glyph) stays whole. Returns the kept content and the cell count it occupies
/// (≤ `width`). Printable ASCII renders exactly as the old char-budgeting did.
fn truncate_to_cells(value: &str, width: usize) -> (String, usize) {
    let full = grapheme_cells(value);
    if full <= width {
        return (value.to_string(), full);
    }
    if width == 0 {
        return (String::new(), 0);
    }
    // One cell is reserved for `…`; the rest fills with whole graphemes.
    let (mut out, used) = prefix_in_cells(value, width - 1);
    out.push('…');
    (out, used + 1)
}

/// Trailing-ellipsis truncation to `width` display cells, grapheme-safe.
/// `pub(crate)` so `render` can re-export it for the app-level toast title.
pub(crate) fn truncate(value: &str, width: usize) -> String {
    truncate_to_cells(value, width).0
}

/// Truncates with `…` and returns `(content, padding)` separately so callers
/// can style only the content without decorations bleeding past the text.
/// Budgets display cells, so a CJK or emoji value keeps its `…` inside the
/// column instead of overrunning the pane edge.
pub(super) fn fixed_split(value: &str, width: usize) -> (String, String) {
    let (content, cells) = truncate_to_cells(value, width);
    let pad = " ".repeat(width.saturating_sub(cells));
    (content, pad)
}

/// Middle-ellipsis truncation (for paths / URLs / IDs — both ends carry
/// meaning). The head and tail share what the ellipsis does not use; an odd
/// budget spends its extra cell on the head. Budgets display cells, so a CJK
/// path's head and tail stay inside the value column.
pub(super) fn middle_truncate(s: &str, max: usize) -> String {
    if grapheme_cells(s) <= max || max < 3 {
        return truncate(s, max);
    }
    let keep = max - 1;
    let head = keep.div_ceil(2);
    let tail = keep - head;
    let (front, _) = prefix_in_cells(s, head);
    let back = reversed_graphemes(&prefix_in_cells(&reversed_graphemes(s), tail).0);
    format!("{front}…{back}")
}

#[cfg(test)]
#[path = "../../../tests/inline/tui_render_format.rs"]
mod tests;

/// The house no-data glyph. A caller that has to branch on "is this cell empty"
/// compares against this rather than a second copy of the literal.
pub(super) const NO_DATA: &str = "—";

/// A duration as its largest whole unit, one unit only (`45s`, `4m`, `1h`,
/// `2d`). The pool row's cooldown slot (4 cells) and the status feed's incident
/// duration share it; unlike [`crate::usage::humanize_duration`] (two units,
/// `1h 0m`), it never spills. The status caller floors sub-minute spans to
/// `1m` at the call site — a sub-minute incident reads `1m`, never `45s`.
pub(super) fn duration_label(secs: u64) -> String {
    let mins = secs / 60;
    let hours = mins / 60;
    let days = hours / 24;
    if days >= 1 {
        format!("{days}d")
    } else if hours >= 1 {
        format!("{hours}h")
    } else if mins >= 1 {
        format!("{mins}m")
    } else {
        format!("{secs}s")
    }
}

/// The age a profile's published refresh deadline overran by, `Some` only when
/// this instance runs no fetch for it: a stood-down mirror's stamp is its own
/// cache-derived estimate and nothing here will fetch the row, so its slot
/// reads the overrun instead of a countdown frozen at `0s`. The instance that
/// fetches draws the queued spinner for a past deadline instead
/// ([`crate::usage::display_activity`]), so it never reaches this.
///
/// The overrun reads overdue only past one
/// [`crate::usage::tick_fetch_deadline`]: the published stamp is the holder's
/// cache estimate, and one tick fetch deadline is the wait the holder gives
/// its own fetch, so a smaller overrun still reads as a healthy cycle — the
/// countdown form, never a per-cycle overdue flash. The age itself still
/// counts from the deadline.
pub(super) fn past_deadline_age(fetches_here: bool, next: u64) -> Option<u64> {
    if fetches_here {
        return None;
    }
    let overrun = crate::usage::now_ms().checked_sub(next)?;
    let grace = crate::usage::tick_fetch_deadline().as_millis() as u64;
    (overrun > grace).then_some(overrun)
}

/// The age a reading overran its own cadence by — `now - (clock + interval)` —
/// the deadline a reading carries when no fetch owner published one (a stuck
/// worker holds the leg, so the countdown map has no entry). `None` without a
/// reading clock to derive the deadline from, or before it falls due.
pub(super) fn reading_due_age(reading_clock: Option<u64>, interval_ms: u64) -> Option<u64> {
    let due = reading_clock?.saturating_add(interval_ms);
    let now = crate::usage::now_ms();
    (due < now).then(|| now - due)
}

/// The overdue fetch-row suffix: `refresh overdue · read 4m ago`. Without a
/// reading clock to date, the overdue state still reads, undated.
pub(super) fn overdue_phrase(verb: &str, reading_clock: Option<u64>) -> String {
    match reading_clock {
        Some(at) => format!("{verb} overdue · read {}", relative_age(at)),
        None => format!("{verb} overdue"),
    }
}

/// True when the window's stored reset instant has already passed, so its
/// utilization is a stale pre-reset reading awaiting the next fetch. A window
/// with no reset stamp (e.g. extra credits) is never past-reset.
pub(super) fn is_past_reset(window: &UsageWindow) -> bool {
    reset_in_secs(window).is_some_and(|s| s <= 0)
}

/// Seconds until the window resets (may be negative if the stamp is overdue).
pub(super) fn reset_in_secs(window: &UsageWindow) -> Option<i64> {
    reset_in_secs_at(window, now_epoch_secs())
}

/// [`reset_in_secs`] against a caller-supplied clock so a test can pin both
/// reads to one instant instead of racing the wall clock.
pub(crate) fn reset_in_secs_at(window: &UsageWindow, now: i64) -> Option<i64> {
    let resets_at = window.resets_at.as_deref()?;
    let target = iso_to_epoch_secs(resets_at)?;
    Some(target - now)
}

/// The operator's reset-rendering choice, snapshotted so a render pass reads the
/// config once instead of once per window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct ResetFmt {
    display: ResetDisplay,
    clock: ClockFormat,
}

impl ResetFmt {
    pub(super) fn from_state(state: &AppState) -> Self {
        Self {
            display: state.reset_display(),
            clock: state.clock_format(),
        }
    }

    pub(super) fn shows_clock(self) -> bool {
        self.display.shows_clock()
    }
}

/// Usage-tab bar line: `resets in 40m` / `resets at 21:20` / `resets in 40m
/// (21:20)`.
pub(super) fn reset_phrase(secs: i64, fmt: ResetFmt) -> String {
    phrase_text(
        &humanize_duration(secs),
        clock_half(secs, fmt).as_deref(),
        fmt.display,
    )
}

/// Fallback blocked-pill reset field: `40m` / `until 21:20` / `40m (21:20)`.
pub(super) fn reset_pill(secs: i64, fmt: ResetFmt) -> String {
    pill_text(
        &humanize_duration(secs),
        clock_half(secs, fmt).as_deref(),
        fmt.display,
    )
}

/// The all-exhausted caption's tail (`resumes: kerry <tail>`): `in ~4h` /
/// `at 21:20` / `in ~4h (21:20)`. The `~` rides the countdown only — the stamp
/// is a stored `resets_at`, not an estimate.
pub(super) fn reset_resume(secs: i64, fmt: ResetFmt) -> String {
    resume_text(
        &humanize_duration(secs),
        clock_half(secs, fmt).as_deref(),
        fmt.display,
    )
}

// The three compositions are pure over an already-resolved clock half, so each
// surface's wording is exact-value testable in any timezone. `at: None` — the
// setting is off, or the instant wouldn't resolve — always falls back to the
// countdown, which is why no arm can drop `rel` on `None`.

fn phrase_text(rel: &str, at: Option<&str>, display: ResetDisplay) -> String {
    match at {
        None => format!("resets in {rel}"),
        Some(at) if display == ResetDisplay::Clock => format!("resets at {at}"),
        Some(at) => format!("resets in {rel} ({at})"),
    }
}

/// The clock-only pill form carries `until` because a bare stamp in a pill that
/// already reads `weekly spent · …` scans as when the block STARTED.
fn pill_text(rel: &str, at: Option<&str>, display: ResetDisplay) -> String {
    match at {
        None => rel.to_string(),
        Some(at) if display == ResetDisplay::Clock => format!("until {at}"),
        Some(at) => format!("{rel} ({at})"),
    }
}

fn resume_text(rel: &str, at: Option<&str>, display: ResetDisplay) -> String {
    match at {
        None => format!("in ~{rel}"),
        Some(at) if display == ResetDisplay::Clock => format!("at {at}"),
        Some(at) => format!("in ~{rel} ({at})"),
    }
}

/// The wall-clock half of a reset stamp, or `None` when the operator didn't ask
/// for one, the reset is already overdue, or the instant can't be resolved.
/// Every surface falls back to the countdown on `None`, so a stamp that would
/// mislead degrades instead of blanking the reset.
///
/// The overdue gate is why no surface can promise `resets at 17:42` at 19:42:
/// `/usage` data outlives its window whenever a fetch fails, and the countdown
/// already reads `now` there.
fn clock_half(secs: i64, fmt: ResetFmt) -> Option<String> {
    (fmt.shows_clock() && secs > 0)
        .then(|| local_clock(secs, fmt.clock))
        .flatten()
}

/// Wall-clock rendering of an instant `secs` from now in the operator's local
/// zone. Thin by design: the zone lookup lives here, the rendering rules live in
/// the pure [`clock_text`]. Re-reading the clock costs sub-millisecond drift
/// against the `now` the caller derived `secs` from, which can't move a minute.
fn local_clock(secs: i64, fmt: ClockFormat) -> Option<String> {
    let now = now_epoch_secs();
    let target = local_naive(now.checked_add(secs)?)?;
    Some(clock_text(target, local_naive(now)?, fmt))
}

fn local_naive(epoch: i64) -> Option<NaiveDateTime> {
    Some(
        DateTime::from_timestamp(epoch, 0)?
            .with_timezone(&Local)
            .naive_local(),
    )
}

/// `21:20` on today's local date, `wed 21:20` inside the next six days,
/// `jun 27, 21:20` beyond that. The day qualifier is what makes a 7d window's
/// reset readable — a bare clock three days out doesn't say which day. Day 7
/// takes the date because a weekday that far out collides with today's own
/// name.
fn clock_text(target: NaiveDateTime, now: NaiveDateTime, fmt: ClockFormat) -> String {
    let time = match fmt {
        ClockFormat::H24 => format!("{:02}:{:02}", target.hour(), target.minute()),
        ClockFormat::H12 => {
            let (pm, hour) = target.hour12();
            let meridiem = if pm { "pm" } else { "am" };
            format!("{hour}:{:02}{meridiem}", target.minute())
        }
    };
    match (target.date() - now.date()).num_days() {
        0 => time,
        1..=6 => format!("{} {time}", weekday_label(target.weekday())),
        _ => format!("{} {}, {time}", month_label(target.month()), target.day()),
    }
}

fn weekday_label(day: Weekday) -> &'static str {
    match day {
        Weekday::Mon => "mon",
        Weekday::Tue => "tue",
        Weekday::Wed => "wed",
        Weekday::Thu => "thu",
        Weekday::Fri => "fri",
        Weekday::Sat => "sat",
        Weekday::Sun => "sun",
    }
}

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

fn month_label(month: u32) -> &'static str {
    MONTHS
        .get((month as usize).saturating_sub(1))
        .copied()
        .unwrap_or("jan")
}

/// The plan-end phrase the Usage tab's `plan` row carries: `renews dec 15
/// (41d)`, `ends nov 20 (16d)`, `ends today`, `ended nov 2`: the day and the
/// whole days from `today` to it. A day more than half a year away also
/// names its year.
pub(super) fn plan_end_text(end: PlanEnd, today: NaiveDate) -> String {
    let verb = end.verb(today);
    let day = end.day();
    let days = (day - today).num_days();
    let date = if days.abs() > 183 {
        format!("{} {}, {}", month_label(day.month()), day.day(), day.year())
    } else {
        format!("{} {}", month_label(day.month()), day.day())
    };
    match days {
        ..0 => format!("{verb} {date}"),
        0 => format!("{verb} today"),
        _ => format!("{verb} {date} ({days}d)"),
    }
}

/// Relative age of an epoch-ms timestamp: single largest unit under 30 days
/// (`4m ago`, `2h ago`, `3d ago`, `2w ago`); the local ISO date (`2026-04-12`,
/// no time) at 30 days and beyond. `< 1 minute` reads `just now`. Routes through
/// the shared [`crate::format::spoken_age`] so the CLI reads the same shape.
pub(super) fn relative_age(epoch_ms: u64) -> String {
    let now = crate::usage::now_ms();
    let age_secs = now.saturating_sub(epoch_ms) / 1000;
    crate::format::spoken_age(age_secs, (epoch_ms / 1000) as i64)
        .unwrap_or_else(|| NO_DATA.to_string())
}

use crate::spinner::SPINNER_FRAMES;

pub(super) fn spinner_frame(tick: u64) -> &'static str {
    SPINNER_FRAMES[(tick as usize) % SPINNER_FRAMES.len()]
}

/// Distinct tint per activity so states read differently at a glance.
pub(super) fn spinner_style(activity: ProfileActivity) -> Style {
    match activity {
        ProfileActivity::Fetching => theme::accent(),
        ProfileActivity::Switching => Style::default().fg(theme::accent_2_color()),
        ProfileActivity::Refreshing => theme::info(),
        ProfileActivity::Queued | ProfileActivity::Idle => theme::faint(),
    }
}

pub(super) fn activity_verb(activity: ProfileActivity) -> &'static str {
    match activity {
        ProfileActivity::Fetching => "fetching",
        ProfileActivity::Refreshing => "refreshing",
        ProfileActivity::Switching => "switching",
        ProfileActivity::Queued => "queued",
        ProfileActivity::Idle => "idle",
    }
}
