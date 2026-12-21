#![allow(clippy::unwrap_used, clippy::expect_used)]

//! `fixed_split` truncation contract: content + pad always total `width`, and
//! ANY dropped character is signalled with a trailing `…` — including the
//! boundary case where the value is exactly one char over the window, which
//! the old `for`-loop consumed and mistook for end-of-string.

use super::*;

fn joined(value: &str, width: usize) -> String {
    let (content, pad) = fixed_split(value, width);
    format!("{content}{pad}")
}

#[test]
fn fits_exactly_no_ellipsis() {
    assert_eq!(fixed_split("Max 20", 6), ("Max 20".into(), "".into()));
}

#[test]
fn shorter_pads_to_width() {
    assert_eq!(fixed_split("ok", 5), ("ok".into(), "   ".into()));
}

/// The off-by-one: one char over the window must still truncate visibly.
#[test]
fn one_char_over_truncates_with_ellipsis() {
    assert_eq!(fixed_split("Max 20x", 6).0, "Max 2…");
    assert_eq!(fixed_split("x@computelabs.ai", 15).0, "x@computelabs.…");
}

#[test]
fn far_over_truncates_with_ellipsis() {
    assert_eq!(fixed_split("a-long-account-name", 8).0, "a-long-…");
}

#[test]
fn width_zero_yields_nothing() {
    assert_eq!(fixed_split("anything", 0), (String::new(), String::new()));
}

/// Invariant across the boundary: rendered cell is always exactly `width`
/// chars for any non-empty value.
#[test]
fn cell_is_always_exactly_width() {
    for len in 0..12usize {
        let value: String = "abcdefghijkl".chars().take(len).collect();
        for width in 1..10usize {
            assert_eq!(
                joined(&value, width).chars().count(),
                width,
                "value len {len}, width {width}"
            );
        }
    }
}

// ── display-cell budgeting ─────────────────────────────────────────────────
//
// A wide glyph occupies two cells but one `char`/grapheme; the helpers budget
// cells so a CJK or emoji value keeps its `…` inside the column instead of
// overrunning the pane edge.

/// CJK is two cells per char: a 5-cell column holds two glyphs plus `…`.
#[test]
fn fixed_split_budgets_grapheme_cells_for_cjk() {
    assert_eq!(fixed_split("日本語", 5), ("日本…".into(), "".into()));
    assert_eq!(fixed_split("日本語", 6).0, "日本語");
}

/// An emoji (`🧭`, one two-cell glyph) never splits and the `…` stays inside
/// an odd budget.
#[test]
fn fixed_split_keeps_a_wide_glyph_whole_at_an_odd_budget() {
    assert_eq!(fixed_split("🧭🧭", 3), ("🧭…".into(), "".into()));
    assert_eq!(fixed_split("🧭🧭", 4).0, "🧭🧭");
}

/// `truncate` shares the cell budget: the content is `fixed_split`'s.
#[test]
fn truncate_budgets_grapheme_cells() {
    assert_eq!(truncate("日本語", 5), "日本…");
    assert_eq!(truncate("日本語", 6), "日本語");
    assert_eq!(truncate("🧭🧭", 3), "🧭…");
    assert_eq!(truncate("abc", 5), "abc");
    assert_eq!(truncate("abc", 0), "");
}

/// Middle ellipsis budgets both halves by cells, so a CJK path's head and tail
/// stay inside the column instead of the tail being silently dropped.
#[test]
fn middle_truncate_budgets_grapheme_cells_for_cjk() {
    assert_eq!(middle_truncate("日本語/アカウント", 12), "日本語…ント");
    assert_eq!(middle_truncate("🧭🧭🧭🧭", 5), "🧭…🧭");
    // ASCII stays byte-identical to the old char budget.
    assert_eq!(
        middle_truncate("~/repos/rs/src/tui/theme.rs", 20),
        "~/repos/rs…/theme.rs"
    );
}

// ── trailing-ellipsis grapheme trim ──────────────────────────────────────

/// `trim_trailing_ellipsis_graphemes` re-concatenates the graphemes the render
/// walk keeps, so a control grapheme the walk drops never shifts a byte cut:
/// `"a\u{1}b…"` keeps `b`, `"\u{1}é…"` keeps `é`, and a plain name only loses
/// its trailing `…`.
#[test]
fn trim_trailing_ellipsis_keeps_control_free_graphemes_whole() {
    assert_eq!(trim_trailing_ellipsis_graphemes("a\u{1}b…"), "ab");
    assert_eq!(trim_trailing_ellipsis_graphemes("\u{1}é…"), "é");
    assert_eq!(trim_trailing_ellipsis_graphemes("abc…"), "abc");
}

/// A 2-cell glyph that does not fit the content budget leaves the `…` inside
/// the column and the pad absorbs the straddle, so `fixed` renders exactly
/// `width` cells.
#[test]
fn fixed_split_pads_the_straddled_wide_glyph() {
    assert_eq!(fixed_split("日本語", 4), ("日…".into(), " ".into()));
}

/// Multi-codepoint graphemes stay whole: `⚠️` (base + VS16) and a ZWJ family
/// are one grapheme each, never split.
#[test]
fn helpers_keep_a_multicodepoint_grapheme_whole() {
    assert_eq!(fixed_split("⚠️⚠️", 3), ("⚠️…".into(), "".into()));
    assert_eq!(truncate("⚠️⚠️", 3), "⚠️…");
    assert_eq!(fixed_split("👨‍👩‍👧👨‍👩‍👧", 3), ("👨‍👩‍👧…".into(), "".into()));
    assert_eq!(truncate("👨‍👩‍👧👨‍👩‍👧", 3), "👨‍👩‍👧…");
}

/// Arabic lam-alef renders per grapheme as two cells though the whole-string
/// width folds it to one; every helper measures per grapheme, so it never
/// overruns its budget.
#[test]
fn helpers_budget_lam_alef_per_grapheme() {
    assert_eq!(truncate("لالالا", 3), "لا…");
    assert_eq!(fixed_split("لالالا", 3), ("لا…".into(), "".into()));
    assert_eq!(middle_truncate("لالالا", 5), "لا…لا");
    assert_eq!(fixed("لا", 2), "لا");
    assert_eq!(fixed("لا", 3), "لا ");
}

/// A halfwidth katakana sound mark (U+FF9E) draws its own cell though
/// `unicode-width` reports it zero (`Grapheme_Extend`), and the buffer
/// advances each grapheme by `CellWidth::cell_width` — `unicode-width` plus
/// one cell per mark. `ｶﾞｶﾞ` is two clusters drawing 2 cells each, so 4 drawn
/// where a per-grapheme `Span::width` sum reads 2: `grapheme_cells` counts 4
/// and `prefix_in_cells` keeps one cluster of a 3-cell budget (the next would
/// draw 4).
#[test]
fn helpers_budget_katakana_sound_marks_by_cell_width() {
    assert_eq!(grapheme_cells("ｶﾞｶﾞ"), 4);
    assert_eq!(grapheme_cells("ｶﾞ"), 2);
    assert_eq!(prefix_in_cells("ｶﾞｶﾞ", 3), ("ｶﾞ".into(), 2));
    assert_eq!(prefix_in_cells("ｶﾞｶﾞ", 4), ("ｶﾞｶﾞ".into(), 4));
}

// ── Reset display (issue #39) ───────────────────────────────────────────────
//
// `clock_text` and the three compositions are pure, so these pin exact strings
// without depending on the box's timezone. The zone lookup itself
// (`local_clock`) is a single chrono call over them.

use chrono::NaiveDate;

fn at(y: i32, m: u32, d: u32, h: u32, min: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(y, m, d)
        .expect("valid date")
        .and_hms_opt(h, min, 0)
        .expect("valid time")
}

#[test]
fn clock_text_drops_the_day_on_todays_date() {
    let now = at(2026, 6, 21, 8, 5);
    assert_eq!(
        clock_text(at(2026, 6, 21, 21, 20), now, ClockFormat::H24),
        "21:20"
    );
    assert_eq!(
        clock_text(at(2026, 6, 21, 21, 20), now, ClockFormat::H12),
        "9:20pm"
    );
}

/// 12-hour notation has no zero hour and no 0 o'clock: midnight and noon both
/// read `12`, and the meridiem is what separates them.
#[test]
fn clock_text_h12_handles_midnight_and_noon() {
    let now = at(2026, 6, 21, 8, 5);
    assert_eq!(
        clock_text(at(2026, 6, 21, 0, 5), now, ClockFormat::H12),
        "12:05am"
    );
    assert_eq!(
        clock_text(at(2026, 6, 21, 12, 5), now, ClockFormat::H12),
        "12:05pm"
    );
    // The same two instants stay unambiguous in 24-hour, zero-padded.
    assert_eq!(
        clock_text(at(2026, 6, 21, 0, 5), now, ClockFormat::H24),
        "00:05"
    );
    assert_eq!(
        clock_text(at(2026, 6, 21, 12, 5), now, ClockFormat::H24),
        "12:05"
    );
}

/// The day qualifier is what makes a 7d window's reset readable. A weekday
/// alone only works while it can't wrap onto today's own name, so day 7 and
/// beyond takes the date instead.
#[test]
fn clock_text_qualifies_the_day_by_distance() {
    let now = at(2026, 6, 21, 8, 5); // a sunday
    assert_eq!(
        clock_text(at(2026, 6, 22, 21, 20), now, ClockFormat::H24),
        "mon 21:20"
    );
    assert_eq!(
        clock_text(at(2026, 6, 27, 21, 20), now, ClockFormat::H24),
        "sat 21:20"
    );
    assert_eq!(
        clock_text(at(2026, 6, 28, 21, 20), now, ClockFormat::H24),
        "jun 28, 21:20"
    );
    // An instant already past never borrows a weekday it would share with today.
    assert_eq!(
        clock_text(at(2026, 6, 19, 21, 20), now, ClockFormat::H24),
        "jun 19, 21:20"
    );
}

/// The countdown never disappears: an unresolvable stamp (or the setting off)
/// falls back to it on every surface, in every mode.
#[test]
fn every_surface_falls_back_to_the_countdown_without_a_clock() {
    for display in [
        ResetDisplay::Relative,
        ResetDisplay::Clock,
        ResetDisplay::Both,
    ] {
        assert_eq!(phrase_text("40m", None, display), "resets in 40m");
        assert_eq!(pill_text("40m", None, display), "40m");
    }
}

#[test]
fn each_surface_words_the_clock_its_own_way() {
    let at = Some("21:20");
    assert_eq!(
        phrase_text("40m", at, ResetDisplay::Clock),
        "resets at 21:20"
    );
    assert_eq!(
        phrase_text("40m", at, ResetDisplay::Both),
        "resets in 40m (21:20)"
    );
    // The pill's `until` keeps a bare stamp from reading as when the block began.
    assert_eq!(pill_text("40m", at, ResetDisplay::Clock), "until 21:20");
    assert_eq!(pill_text("40m", at, ResetDisplay::Both), "40m (21:20)");
}

/// An overdue reset must not be dressed up as a future time. `/usage` data
/// outlives its window whenever a fetch fails, and `resets at 17:42` at 19:42 is
/// a wrong claim rather than a cosmetic one — every surface drops back to the
/// countdown, which already reads `now` there.
#[test]
fn an_overdue_reset_never_renders_a_clock() {
    for display in [ResetDisplay::Clock, ResetDisplay::Both] {
        let fmt = ResetFmt {
            display,
            clock: ClockFormat::H24,
        };
        for overdue in [0, -60, -3 * 86400] {
            assert_eq!(
                reset_phrase(overdue, fmt),
                "resets in now",
                "{display:?} at {overdue}s must not promise a past instant"
            );
            assert_eq!(reset_pill(overdue, fmt), "now");
            assert_eq!(reset_resume(overdue, fmt), "in ~now");
        }
    }
}

/// The all-exhausted caption reads `resumes: kerry <tail>`. Its `~` rides the
/// countdown alone — the stamp comes from a stored `resets_at`, not an estimate.
#[test]
fn the_resume_caption_keeps_its_tilde_on_the_countdown() {
    let at = Some("21:20");
    assert_eq!(resume_text("4h 0m", None, ResetDisplay::Both), "in ~4h 0m");
    assert_eq!(resume_text("4h 0m", at, ResetDisplay::Clock), "at 21:20");
    assert_eq!(
        resume_text("4h 0m", at, ResetDisplay::Both),
        "in ~4h 0m (21:20)"
    );
}

// ── stale (past-reset) predicate ────────────────────────────────────────
//
// `is_past_reset`: true once the window's stored reset instant has passed,
// so its utilization is a frozen pre-reset reading awaiting the next fetch.

fn reset_window(offset_secs: i64) -> UsageWindow {
    UsageWindow {
        utilization: 50.0,
        resets_at: Some(crate::usage::epoch_secs_to_iso(
            crate::usage::now_epoch_secs() + offset_secs,
        )),
    }
}

#[test]
fn is_past_reset_true_once_the_stamp_has_passed() {
    assert!(is_past_reset(&reset_window(-60)));
}

#[test]
fn is_past_reset_false_while_the_stamp_is_future() {
    assert!(!is_past_reset(&reset_window(60)));
}

#[test]
fn is_past_reset_false_with_no_reset_stamp() {
    let w = UsageWindow {
        utilization: 50.0,
        resets_at: None,
    };
    assert!(!is_past_reset(&w));
}

/// The exact boundary: a reset instant equal to `now` counts as past
/// (`secs <= 0`), not future.
#[test]
fn is_past_reset_true_at_the_exact_boundary() {
    assert!(is_past_reset(&reset_window(0)));
}

/// The 30-day arm edge of `relative_age`, which the ladder pin in
/// `tui_render_chain.rs` walks straight past: it steps 30s / 5m30 / 2h30 /
/// 3d12h / 12d and then jumps to a fixed 2023 epoch, so nothing sits near the
/// cutover and `days < 30` is free to become `days < 31`.
///
/// Both fixtures sit HALF A DAY off the boundary, so the wall clock cannot walk
/// either across it between building the fixture and rendering it. The date
/// arm renders the contract's absolute ISO date (`YYYY-MM-DD`, no time) in the
/// local wall clock; the expected string derives through chrono's own `format`
/// rather than the crate's formatter, so the pin is a second derivation of the
/// same claim, not a copy of the code's arithmetic — it holds in any zone, UTC
/// included (local equals UTC there, and the contract is satisfied by either).
/// The literal date is also pinned against a fixed epoch through the chain
/// surface by `the_last_swap_age_renders_one_unit_and_a_date_past_thirty_days`;
/// what this owns is the branch.
///
/// `relative_age` also feeds the status tab's incident ages (the list row and
/// the detail header), so the arm protects three surfaces, not one.
#[test]
fn relative_age_switches_to_an_iso_date_at_thirty_days() {
    const DAY_MS: u64 = 86_400_000;
    const HALF_DAY_MS: u64 = 43_200_000;
    let ago = |ms: u64| crate::usage::now_ms().saturating_sub(ms);

    // 29d12h — the last age still inside the relative arm, floored to 4 weeks.
    assert_eq!(relative_age(ago(29 * DAY_MS + HALF_DAY_MS)), "4w ago");

    // 30d12h — the first age past it. `days < 31` renders `4w ago` here.
    let at_ms = ago(30 * DAY_MS + HALF_DAY_MS);
    let dated = relative_age(at_ms);
    let local = chrono::DateTime::from_timestamp((at_ms / 1000) as i64, 0)
        .unwrap()
        .with_timezone(&chrono::Local)
        .format("%Y-%m-%d")
        .to_string();
    assert_eq!(dated, local, "30d12h must take the ISO date arm");

    // Where the fixture instant's local date differs from its UTC one, the UTC
    // date must NOT be the answer: a date that regressed to UTC digits would
    // still equal the local one on a UTC box, and where the two spellings
    // coincide there is no second spelling to ban. The condition compares
    // spellings, never the run-instant offset: a DST zone can read +00 at the
    // fixture instant and nonzero now (the trap `sessions_cli`'s stamp pin
    // records), and the offset read would fire the guard over two identical
    // spellings.
    let utc = chrono::DateTime::from_timestamp((at_ms / 1000) as i64, 0)
        .unwrap()
        .format("%Y-%m-%d")
        .to_string();
    if local != utc {
        assert_ne!(
            dated, utc,
            "the arm rendered the UTC date, not local wall clock: {dated:?}"
        );
    }
}

/// The Usage tab's plan-end phrase: the day it falls on and how many days
/// away, `today` for one due today, the bare day for one already past, and
/// the year for a day more than half a year out.
#[test]
fn plan_end_text_names_the_day_and_the_days_left() {
    let day = |y, m, d| chrono::NaiveDate::from_ymd_opt(y, m, d).unwrap();
    let today = day(2026, 11, 4);
    assert_eq!(
        plan_end_text(PlanEnd::Ends(day(2026, 11, 20)), today),
        "ends nov 20 (16d)"
    );
    assert_eq!(plan_end_text(PlanEnd::Ends(today), today), "ends today");
    assert_eq!(
        plan_end_text(PlanEnd::Ends(day(2026, 11, 2)), today),
        "ended nov 2"
    );
    assert_eq!(
        plan_end_text(PlanEnd::Ends(day(2027, 8, 1)), today),
        "ends aug 1, 2027 (270d)"
    );
    assert_eq!(
        plan_end_text(PlanEnd::Renews(day(2026, 12, 15)), today),
        "renews dec 15 (41d)"
    );
}
