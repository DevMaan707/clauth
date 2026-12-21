//! The fuel panel: the feed line's glyphs, the feeding row's accent, the
//! gauge's switch-line tick, the no-5h and spent rows, the narrow figures-only
//! layout, and the order a short frame gives rows up in.

use super::*;
use crate::profile::{AppState, ProfileName};
use crate::testutil::{HomeSandbox, TierSandbox, buffer_rows, countdown_reset_in, oauth_pair};
use crate::usage::UsageInfo;
use ratatui::buffer::Buffer;
use ratatui::style::Color;

/// One account's readings: 5h and 7d utilization, `None` for no window.
struct Acct<'a> {
    name: &'a str,
    five: Option<f64>,
    seven: Option<f64>,
}

fn acct(name: &str, five: Option<f64>, seven: Option<f64>) -> Acct<'_> {
    Acct { name, five, seven }
}

/// An app over `accounts` in roster order, `chain` as the fallback chain and
/// `active` feeding, each account logged in with its readings in the store,
/// and the weekly switch line at 70.
fn panel(accounts: &[Acct<'_>], chain: &[&str], active: Option<&str>) -> App {
    let profiles: Vec<Profile> = accounts
        .iter()
        .map(|a| {
            let mut p = crate::testutil::blank_profile(&ProfileName::from(a.name));
            p.credentials = Some(oauth_pair(a.name));
            p
        })
        .collect();
    let app = App::new(AppConfig {
        state: AppState {
            active_profile: active.map(Into::into),
            profiles: profiles.iter().map(|p| p.name.clone()).collect(),
            fallback_chain: chain.iter().map(|&n| n.into()).collect(),
            weekly_switch_threshold: Some(70.0),
            ..AppState::default()
        },
        profiles,
    });
    for a in accounts {
        let window = |pct: f64, secs: i64| UsageWindow {
            utilization: pct,
            resets_at: Some(countdown_reset_in(secs)),
        };
        let usage = UsageInfo {
            five_hour: a.five.map(|p| window(p, 2 * 3600)),
            seven_day: a.seven.map(|p| window(p, 3 * 86_400)),
            ..UsageInfo::default()
        };
        app.usage_store
            .lock()
            .expect("usage store")
            .insert(a.name.to_string(), usage);
    }
    app
}

fn render(app: &App, width: u16, height: u16) -> Buffer {
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height))
        .expect("terminal");
    term.draw(|f| draw(f, f.area(), app, &app.readings_snapshot()))
        .expect("draw");
    term.backend().buffer().clone()
}

/// The whole frame, header and key row included.
fn render_frame(app: &App, width: u16, height: u16) -> Vec<String> {
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height))
        .expect("terminal");
    term.draw(|f| crate::tui::render::draw(f, app))
        .expect("draw");
    buffer_rows(term.backend().buffer())
}

/// The roster lists a, b, c, d; the chain runs c, a, b with a feeding. The
/// table lists the chain first in switch order, numbered, on one rail: `╷`
/// opens it, `◆` marks the member feeding now, `╵` closes it. d, outside the
/// chain, has neither rail nor number.
#[test]
fn the_feed_line_joins_the_chain_in_switch_order() {
    let _home = HomeSandbox::new();
    let app = panel(
        &[
            acct("a", Some(10.0), Some(20.0)),
            acct("b", Some(0.0), Some(30.0)),
            acct("c", Some(0.0), Some(40.0)),
            acct("d", Some(0.0), Some(50.0)),
        ],
        &["c", "a", "b"],
        Some("a"),
    );
    let rows = buffer_rows(&render(&app, 70, 7));
    assert!(rows[0].trim_start().starts_with("account"), "{rows:#?}");
    assert!(rows[1].starts_with("╷ 1  c "), "{rows:#?}");
    assert!(rows[2].starts_with("◆ 2  a "), "{rows:#?}");
    assert!(rows[3].starts_with("╵ 3  b "), "{rows:#?}");
    assert!(rows[4].starts_with("     d "), "{rows:#?}");
}

/// Only the feeding row carries the clay accent: its name is clay, every
/// other name keeps the terminal's own foreground, and no cell outside that
/// row is clay.
#[test]
fn only_the_feeding_row_carries_the_clay() {
    let _home = HomeSandbox::new();
    let _tier = TierSandbox::new(theme::Tier::Full);
    let app = panel(
        &[
            acct("a", Some(10.0), Some(20.0)),
            acct("b", Some(0.0), Some(30.0)),
            acct("c", Some(0.0), Some(40.0)),
        ],
        &["a", "b", "c"],
        Some("b"),
    );
    let buf = render(&app, 70, 6);
    let clay = theme::accent_2_color();
    assert_eq!(buf[(5, 2)].symbol(), "b");
    assert_eq!(buf[(5, 2)].fg, clay, "the feeding name is clay");
    assert_eq!(buf[(0, 2)].fg, clay, "so is its ◆");
    assert_eq!(
        buf[(5, 1)].fg,
        Color::Reset,
        "a resting name is the terminal's own"
    );
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            if buf[(x, y)].fg == clay {
                assert_eq!(y, 2, "clay outside the feeding row at ({x}, {y})");
            }
        }
    }
}

/// Each gauge ticks the cell its switch line falls in: a 10-cell gauge at 70
/// columns puts the 5h line (95) in the last cell and the weekly line (70) in
/// the eighth, and a 20% week fills two cells before the track.
#[test]
fn the_tick_sits_at_the_switch_line() {
    let _home = HomeSandbox::new();
    let app = panel(&[acct("x", Some(0.0), Some(20.0))], &["x"], None);
    let rows = buffer_rows(&render(&app, 70, 4));
    let row: String = rows[1].chars().take(44).collect();
    assert_eq!(
        row, "╶ 1  x          0 ·········╎   20 ██·····╎··",
        "{rows:#?}"
    );
}

/// A plan with no 5h window says so in the 5h cell instead of a dash.
#[test]
fn a_plan_without_a_5h_window_says_so() {
    let _home = HomeSandbox::new();
    let app = panel(&[acct("v", None, Some(12.0))], &["v"], None);
    app.usage_store
        .lock()
        .expect("usage store")
        .get_mut("v")
        .expect("v's reading")
        .no_five_hour_limit = true;
    let rows = buffer_rows(&render(&app, 70, 4));
    assert!(rows[1].contains("no 5h limit"), "{rows:#?}");
}

/// A member whose week is spent cannot feed: `╳` in red takes its rail cell,
/// and its note names `spent` and the time until it refills.
#[test]
fn a_spent_week_crosses_its_rail_and_names_its_refill() {
    let _home = HomeSandbox::new();
    let _tier = TierSandbox::new(theme::Tier::Full);
    let app = panel(
        &[acct("a", Some(5.0), Some(16.0)), acct("s", Some(0.0), None)],
        &["a", "s"],
        Some("a"),
    );
    app.usage_store
        .lock()
        .expect("usage store")
        .get_mut("s")
        .expect("s's reading")
        .seven_day = Some(UsageWindow {
        utilization: 100.0,
        resets_at: Some(countdown_reset_in(25 * 3600)),
    });
    let buf = render(&app, 100, 5);
    let rows = buffer_rows(&buf);
    assert!(rows[2].starts_with("╳ 2  s "), "{rows:#?}");
    assert_eq!(buf[(0, 2)].fg, theme::spent_color(), "the cross is red");
    let first_block = rows[2].chars().position(|c| c == '█').expect("a block") as u16;
    assert_eq!(
        buf[(first_block, 2)].fg,
        theme::spent_color(),
        "the fill past the line is red"
    );
    assert!(rows[2].trim_end().ends_with("  spent 1d1h"), "{rows:#?}");
}

/// Under 48 columns the table draws figures only: no track, tick or block
/// anywhere, every name whole, and no note cut short.
#[test]
fn a_narrow_panel_draws_figures_without_gauges() {
    let _home = HomeSandbox::new();
    let app = panel(
        &[
            acct("ajay", Some(10.0), Some(71.0)),
            acct("vector-personal", Some(0.0), Some(12.0)),
        ],
        &["ajay", "vector-personal"],
        Some("ajay"),
    );
    let rows = buffer_rows(&render(&app, 44, 5));
    for row in &rows[1..3] {
        assert!(
            !row.contains(['·', '╎', '█']),
            "a gauge at 44 columns: {row}"
        );
        // A note draws whole or not at all.
        assert!(!row.contains('…'), "a clipped name or note: {row}");
    }
    assert!(
        rows[1].contains("ajay") && rows[1].contains(" 71"),
        "{rows:#?}"
    );
    assert!(rows[2].contains("vector-personal"), "{rows:#?}");
}

/// A frame too short for every row gives up the key row first, then the feed
/// line under the table; the accounts stay.
#[test]
fn a_short_frame_gives_up_the_keys_then_the_feed_line() {
    let _home = HomeSandbox::new();
    let app = panel(
        &[
            acct("a", Some(10.0), Some(20.0)),
            acct("b", Some(0.0), Some(30.0)),
            acct("c", Some(0.0), Some(40.0)),
        ],
        &["a", "b", "c"],
        Some("a"),
    );
    let has = |rows: &[String], text: &str| rows.iter().any(|r| r.contains(text));
    let names = |rows: &[String]| {
        ["◆ 1  a", "│ 2  b", "╵ 3  c"]
            .iter()
            .all(|n| rows.iter().any(|r| r.starts_with(n)))
    };

    let tall = render_frame(&app, 70, 7);
    assert!(tall[0].starts_with("clauth  feeding a"), "{tall:#?}");
    assert!(
        has(&tall, "q quit") && has(&tall, "switch at") && names(&tall),
        "{tall:#?}"
    );

    let six = render_frame(&app, 70, 6);
    assert!(!has(&six, "q quit"), "the key row goes first: {six:#?}");
    assert!(has(&six, "switch at") && names(&six), "{six:#?}");

    let five = render_frame(&app, 70, 5);
    assert!(
        !has(&five, "q quit") && !has(&five, "switch at"),
        "{five:#?}"
    );
    assert!(names(&five), "every account keeps its row: {five:#?}");
}

/// A wide name pads by the cells it draws, not by its chars: a CJK-named row's
/// figures and gauges sit in the same columns as an ASCII row's.
#[test]
fn a_wide_name_keeps_every_column_in_line() {
    let _home = HomeSandbox::new();
    let app = panel(
        &[
            acct("測試帳號", Some(10.0), Some(20.0)),
            acct("ascii", Some(10.0), Some(20.0)),
        ],
        &["測試帳號", "ascii"],
        None,
    );
    let buf = render(&app, 70, 4);
    // A buffer x is a cell column: a wide glyph fills two.
    let gauge_cells = |y: u16| -> Vec<(u16, String)> {
        (0..buf.area.width)
            .filter(|&x| matches!(buf[(x, y)].symbol(), "█" | "╎" | "·"))
            .map(|x| (x, buf[(x, y)].symbol().to_owned()))
            .collect()
    };
    let rows = buffer_rows(&buf);
    assert!(!gauge_cells(1).is_empty(), "{rows:#?}");
    assert_eq!(gauge_cells(1), gauge_cells(2), "{rows:#?}");
}

/// A monthly-only plan (qwen's token plan) fills the long cell from its 30d
/// quota, and its note names the window so the figure never reads as a week.
#[test]
fn a_monthly_only_plan_fills_the_long_cell_and_names_its_window() {
    use crate::providers::Provider;
    use crate::usage::{epoch_secs_to_iso, now_epoch_secs};
    let _home = HomeSandbox::new();
    let url = "https://token-plan.maas.qwencloudapi.com/apps/anthropic";
    let mut qwen = Profile::new(
        "qwen".to_string(),
        Some(url.to_string()),
        Some("k".to_string()),
    );
    qwen.provider = Provider::from_base_url(url);
    let app = App::new(AppConfig {
        state: AppState {
            profiles: vec![qwen.name.clone()],
            ..AppState::default()
        },
        profiles: vec![qwen],
    });
    let mut stats: crate::providers::ThirdPartyStats =
        serde_json::from_str(crate::testutil::QWEN_MONTHLY_CACHE).expect("captured cache parses");
    for bar in &mut stats.bars {
        bar.resets_at = Some(epoch_secs_to_iso(now_epoch_secs() + 20 * 86_400));
    }
    app.third_party_usage_store
        .lock()
        .expect("third-party store")
        .insert("qwen".to_string(), stats);
    let rows = buffer_rows(&render(&app, 70, 4));
    let row = rows
        .iter()
        .find(|r| r.contains("qwen"))
        .unwrap_or_else(|| panic!("a qwen row: {rows:#?}"));
    assert!(
        row.contains("  0 ·"),
        "the 30d quota fills the long cell: {row}"
    );
    assert!(
        row.trim_end().ends_with("30d"),
        "the note names the window: {row}"
    );
}

/// Today's local date, `days` on: the renderer reads the plan note off the
/// wall clock.
fn days_from_today(days: u64) -> chrono::NaiveDate {
    crate::format::local_day(now_epoch_secs())
        .and_then(|d| d.checked_add_days(chrono::Days::new(days)))
        .expect("a local date")
}

/// A plan that renews before the week resets (the fixture's week resets in
/// three days) says how many days are left, in the note behind the 7d cell.
#[test]
fn plan_chip_renews_in_n_days_before_the_week_resets() {
    let _home = HomeSandbox::new();
    let app = panel(&[acct("billing", Some(10.0), Some(30.0))], &[], None);
    app.config()
        .find_mut(&ProfileName::from("billing"))
        .expect("billing")
        .plan_renews = Some(days_from_today(2));
    let rows = buffer_rows(&render(&app, 70, 4));
    let row = rows
        .iter()
        .find(|r| r.contains("billing"))
        .unwrap_or_else(|| panic!("a billing row: {rows:#?}"));
    assert!(
        row.trim_end().ends_with("30 ███····╎··  renews in 2d"),
        "{rows:#?}"
    );
}

/// A plan that ends before the week resets names the days left, or `today`.
#[test]
fn plan_chip_ends_in_n_days_or_today_before_the_week_resets() {
    let _home = HomeSandbox::new();
    let app = panel(
        &[
            acct("ending", Some(10.0), Some(30.0)),
            acct("final", Some(10.0), Some(30.0)),
        ],
        &[],
        None,
    );
    {
        let mut cfg = app.config();
        cfg.find_mut(&ProfileName::from("ending"))
            .expect("ending")
            .plan_ends = Some(days_from_today(2));
        cfg.find_mut(&ProfileName::from("final"))
            .expect("final")
            .plan_ends = Some(days_from_today(0));
    }
    let rows = buffer_rows(&render(&app, 70, 5));
    let row = |name: &str| {
        rows.iter()
            .find(|r| r.contains(name))
            .cloned()
            .unwrap_or_default()
    };
    assert!(
        row("ending").trim_end().ends_with("ends in 2d"),
        "{rows:#?}"
    );
    assert!(row("final").trim_end().ends_with("ends today"), "{rows:#?}");
}

/// A quarantined codex chain cannot feed: `╳` in red takes its mark cell,
/// over the active mark, its row steps down and its note names the broken
/// login. A sound active account keeps the codex mark.
#[test]
fn a_quarantined_codex_row_renders_the_broken_marker() {
    let home = HomeSandbox::new();
    let _tier = TierSandbox::new(theme::Tier::Full);
    let dir = home.home().join(".clauth");
    crate::profile::mkdir_700(&dir).expect("mkdir .clauth");
    std::fs::write(
        dir.join("codex-profiles.toml"),
        "active_profile = \"cx2\"\nprofiles = [\"cx1\", \"cx2\"]\n",
    )
    .expect("write codex state");
    crate::testutil::write_codex_store(
        "cx1",
        &crate::testutil::codex_auth_body("acc.1", "refresh.cx1"),
    );
    crate::testutil::write_codex_store(
        "cx2",
        &crate::testutil::codex_auth_body("acc.2", "refresh.cx2"),
    );
    crate::codex_auth::quarantine_for_test("cx1", "reused", "refresh.cx1");

    let rows = crate::tui::app::codex_rows();
    assert_eq!(rows.len(), 2);
    assert!(rows[0].broken, "the snapshot carries the quarantine read");
    assert!(!rows[1].broken, "no record for cx2");

    let broken = codex_tank(&rows[0]);
    assert_eq!(broken.mark.content, theme::DRY);
    assert_eq!(broken.mark.style, theme::spent(), "the cross is red");
    assert!(broken.quiet, "the row steps down");
    assert_eq!(
        broken.note.as_ref().map(|(text, _)| text.as_str()),
        Some(crate::format::DIAG_AUTH_BROKEN)
    );
    assert_eq!(
        codex_tank(&rows[1]).mark.content,
        theme::active_codex_mark(),
        "the active account's codex mark takes the mark cell"
    );
    let active_broken = codex_tank(&CodexRow {
        active: true,
        ..rows[0].clone()
    });
    assert_eq!(
        active_broken.mark.content,
        theme::DRY,
        "the dead credential outranks the active mark"
    );
}
