//! Overview tab: the fuel panel. Every account is a tank in one borderless
//! table. The feed line in the left column joins the fallback chain in switch
//! order (`╷` `│` `╵`), `◆` in clay marks the tank feeding now and `╳` a chain
//! member that cannot feed. Each window is an eighth-block gauge on a `·`
//! track with a `╎` tick at its switch line; the figure sits before it. The
//! feeding row alone carries the accent and its 5h refill time, a row's note
//! gives the walk's reason in a few words, and one line under the table names
//! the next pick, the switch lines and the weeks of reserve the chain holds.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{ListItem, Paragraph};

use super::super::app::{
    App, BandEntry, CodexRow, MainItemKind, ReadingsSnapshot, ShuntPool, escape_control,
};
use super::super::theme;
use super::format::{
    fixed, fixed_split, grapheme_cells, is_past_reset, reset_in_secs, spinner_frame, truncate,
};
use super::panes::{draw_following_list, empty_state, select_line};
use crate::fallback::{
    BlockedReason, SwitchAction, blocked_reason, member_weekly_line, soonest_resume, threshold_for,
};
use crate::profile::{AppConfig, Profile, ProfileName};
use crate::providers::Provider;
use crate::usage::{
    LABEL_5H, LABEL_7D, LABEL_30D, ProfileActivity, UsageWindow, iso_to_epoch_secs, now_epoch_secs,
    switch_grade_kick_lifts,
};
use std::collections::{HashMap, HashSet};

/// Cells a window's figure takes, right-aligned: `100` at its widest.
const FIG: usize = 3;
/// The name column's label.
const ACCOUNT: &str = "account";
/// Narrowest a name cuts to once nothing else gives way.
const NAME_FLOOR: usize = 4;
/// Narrowest note worth drawing; under it the note column drops.
const NOTE_MIN: usize = 4;

/// One window's cell: a reading against its switch line (`None` for a row
/// with no line, a codex or pool account), the no-5h-limit word, a text in
/// place of a reading (a DeepSeek balance), or nothing read.
#[derive(Debug, Clone, PartialEq)]
enum Fuel {
    Reading {
        pct: f64,
        line: Option<f64>,
        /// The window's reset has passed: the figure is last-known.
        old: bool,
    },
    NoLimit,
    Text(String),
    Empty,
}

impl Fuel {
    fn reading(window: Option<&UsageWindow>, line: Option<f64>) -> Self {
        window.map_or(Fuel::Empty, |w| Fuel::Reading {
            pct: w.utilization,
            line,
            old: is_past_reset(w),
        })
    }
}

/// One table row: a claude account, a codex account or a pool account.
#[derive(Debug, Clone)]
struct Tank {
    /// The feed-line cell: the rail, `◆`, `╳`, a spinner, or blank.
    mark: Span<'static>,
    /// Place in switch order, chain members only.
    num: Option<usize>,
    name: String,
    feeding: bool,
    /// A chain member that cannot feed, or a paused pool account: its name
    /// steps down to secondary.
    quiet: bool,
    five: Fuel,
    seven: Fuel,
    /// The feeding row's 5h refill time.
    reset: Option<String>,
    /// `spent 1d1h`: drawn in the 7d gauge's place where it fits.
    spent: Option<String>,
    note: Option<(String, Style)>,
}

impl Tank {
    /// An empty row holding a place.
    fn blank() -> Self {
        Tank {
            mark: Span::raw(" "),
            num: None,
            name: String::new(),
            feeding: false,
            quiet: false,
            five: Fuel::Empty,
            seven: Fuel::Empty,
            reset: None,
            spent: None,
            note: None,
        }
    }
}

/// The column plan for one frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Columns {
    /// Digits of the widest switch-order number; `0` without a chain.
    num: usize,
    name: usize,
    /// Cells per gauge; `0` draws figures only.
    gauge: usize,
    /// The feeding row's refill time; `0` when no row carries one.
    reset: usize,
}

/// Gauge cells per window at `width`: 10-12 from 64 columns, 6-8 from 48,
/// none below.
fn gauge_tier(width: usize) -> (usize, usize) {
    match width {
        64.. => ((10 + (width - 64) / 12).min(12), 10),
        48.. => ((6 + (width - 48) / 6).min(8), 6),
        _ => (0, 0),
    }
}

/// A window cell's width: the figure, then a space and the gauge.
fn cell_w(gauge: usize) -> usize {
    FIG + if gauge > 0 { 1 + gauge } else { 0 }
}

impl Columns {
    /// The widest gauge of `width`'s tier that keeps the widest name whole,
    /// the name column first padded to its `account` label while that fits;
    /// past the tier's floor the names cut instead, so a name gives way last.
    fn fit(width: usize, widest_name: usize, num: usize, reset: usize) -> Self {
        let (hi, lo) = gauge_tier(width);
        let mut cols = Columns {
            num,
            name: widest_name,
            gauge: lo,
            reset,
        };
        for name in [widest_name.max(ACCOUNT.len()), widest_name] {
            cols.name = name;
            for gauge in (lo..=hi).rev() {
                cols.gauge = gauge;
                if cols.note_at() - 2 <= width {
                    return cols;
                }
            }
        }
        cols.gauge = lo;
        let over = (cols.note_at() - 2).saturating_sub(width);
        cols.name = widest_name
            .saturating_sub(over)
            .max(NAME_FLOOR.min(widest_name));
        cols
    }

    /// Cells before the name: the feed line, then the number column.
    fn lead(&self) -> usize {
        2 + if self.num > 0 { self.num + 2 } else { 0 }
    }

    /// The cells the refill-time column takes after the 5h cell.
    fn reset_w(&self) -> usize {
        if self.reset > 0 { 1 + self.reset } else { 0 }
    }

    /// Where the note column starts: past the 7d cell and a two-cell gap.
    fn note_at(&self) -> usize {
        self.lead()
            + self.name
            + 2
            + cell_w(self.gauge)
            + self.reset_w()
            + 2
            + cell_w(self.gauge)
            + 2
    }
}

/// The rows the Overview wants on screen: its label row, one per account and
/// band heading, and the feed line under them. A frame shorter than this
/// gives up the key row first.
pub(super) fn wanted_height(app: &App) -> u16 {
    let rows = app
        .band_entries(app.harness_filter, true)
        .iter()
        .filter(|e| !matches!(e, BandEntry::Spacer))
        .count();
    u16::try_from(rows + 2).unwrap_or(u16::MAX)
}

/// Reads taken before the config guard: every store here ranks below it.
struct Reads {
    kick_lifts: HashMap<String, i64>,
    key_rejected: HashSet<ProfileName>,
    dead_logins: HashMap<String, u64>,
    next: Option<SwitchAction>,
    eta: Option<i64>,
    now: i64,
}

impl Reads {
    fn take(app: &App) -> Self {
        let kick_lifts = switch_grade_kick_lifts(&app.kick_blocks);
        let key_rejected = app.key_rejected_names();
        let dead_logins = dead_logins(app);
        let (next, eta) = next_pick(app, &key_rejected);
        Self {
            kick_lifts,
            key_rejected,
            dead_logins,
            next,
            eta,
            now: now_epoch_secs(),
        }
    }
}

pub(super) fn draw(frame: &mut Frame<'_>, area: Rect, app: &App, readings: &ReadingsSnapshot) {
    let codex: &[CodexRow] = if app.harness_filter.shows_codex() {
        &app.codex_rows
    } else {
        &[]
    };
    // The shunt band draws even when no rows can: a failed read still names
    // its reason. `Absent` (no adopted gateway) draws nothing.
    let shunt_draws = app.harness_filter.shows_shunt()
        && match &app.shunt_pool {
            ShuntPool::Read(providers) => !providers.is_empty(),
            ShuntPool::NotRead(_) => true,
            ShuntPool::Absent => false,
        };
    // A disabled account draws no row, so a roster of disabled accounts alone
    // leaves the claude rows as empty as no roster at all; it says which.
    let (roster_n, shown_n) = {
        let cfg = app.config();
        (cfg.profiles.len(), cfg.enabled_profiles().count())
    };
    let all_disabled = roster_n > 0 && shown_n == 0 && app.harness_filter.shows_claude();
    if (roster_n == 0 || all_disabled) && codex.is_empty() && !shunt_draws {
        app.overview_selector.offset.set(0);
        app.overview_selector.viewport.set(0);
        app.overview_selector.starts.replace(Vec::new());
        app.overview_selector.block_ends.replace(Vec::new());
        app.overview_selector.total.set(0);
        if all_disabled {
            empty_state(
                frame,
                area,
                "every claude account is disabled",
                "\u{2325}4",
                "to enable one on the setup tab",
            );
        } else {
            empty_state(frame, area, "no accounts yet", "n", "to create one");
        }
        return;
    }

    // Everything that locks a store or walks the bands runs before the
    // config guard below.
    let entries = app.band_entries(app.harness_filter, true);
    let items = app.main_items().len();
    let sel = app.overview_cursor.min(items.saturating_sub(1));
    let reads = Reads::take(app);
    let width = usize::from(area.width);

    enum Row {
        Heading(String),
        Tank(Box<Tank>),
    }
    let (rows, feed) = {
        let cfg = app.config();
        let chain: Vec<&ProfileName> = cfg
            .state
            .fallback_chain
            .iter()
            .filter(|n| cfg.find(n).is_some_and(|p| !p.is_disabled()))
            .collect();
        let mut rows = Vec::with_capacity(entries.len());
        let mut reserve = 0.0;
        for entry in &entries {
            match entry {
                BandEntry::Spacer => {}
                BandEntry::Heading(text) => rows.push(Row::Heading(text.clone())),
                BandEntry::Item(MainItemKind::Profile(idx)) => {
                    // A row whose account vanished mid-frame still holds its
                    // place, so the cursor's row stays the one it names.
                    let Some(profile) = cfg.profiles.get(*idx) else {
                        rows.push(Row::Tank(Box::new(Tank::blank())));
                        continue;
                    };
                    let place = chain.iter().position(|n| **n == profile.name);
                    let tank =
                        claude_tank(app, &cfg, profile, readings, &reads, place, chain.len());
                    if place.is_some() && !tank.quiet {
                        reserve += tank_reserve(&tank);
                    }
                    rows.push(Row::Tank(Box::new(tank)));
                }
                BandEntry::Item(MainItemKind::Codex(i)) => {
                    let tank = codex.get(*i).map_or_else(Tank::blank, codex_tank);
                    rows.push(Row::Tank(Box::new(tank)));
                }
                BandEntry::Item(MainItemKind::Shunt(pi, ai)) => {
                    let tank = app
                        .shunt_pool_row(*pi, *ai)
                        .map(|(account, auth)| pool_tank(app, auth.clone().family(), account));
                    rows.push(Row::Tank(Box::new(tank.unwrap_or_else(Tank::blank))));
                }
            }
        }
        let feed = feed_line(app, &cfg, readings, &reads, chain.len(), reserve, width);
        (rows, feed)
    };

    let tanks = || {
        rows.iter().filter_map(|r| match r {
            Row::Tank(t) => Some(t.as_ref()),
            Row::Heading(_) => None,
        })
    };
    let widest_name = tanks().map(|t| grapheme_cells(&t.name)).max().unwrap_or(0);
    let num = tanks()
        .filter_map(|t| t.num)
        .max()
        .map_or(0, |n| n.to_string().len());
    let reset = tanks()
        .filter_map(|t| t.reset.as_deref())
        .map(grapheme_cells)
        .max()
        .unwrap_or(0);
    let cols = Columns::fit(width, widest_name, num, reset);

    // The label row and the feed line take a row each while the table keeps
    // every row; a short frame gives up the feed line, then the label row,
    // and scrolls the table.
    let table_rows = u16::try_from(rows.len()).unwrap_or(u16::MAX);
    let feed_h = u16::from(area.height >= table_rows.saturating_add(2));
    let label_h = u16::from(area.height >= 2);
    let [label_area, list_area, feed_area] = Layout::vertical([
        Constraint::Length(label_h),
        Constraint::Min(0),
        Constraint::Length(feed_h),
    ])
    .areas(area);
    frame.render_widget(
        Paragraph::new(label_line(cols)).style(theme::base()),
        label_area,
    );
    frame.render_widget(Paragraph::new(feed).style(theme::base()), feed_area);

    let mut items_out: Vec<ListItem<'static>> = Vec::with_capacity(rows.len());
    let mut starts: Vec<usize> = Vec::with_capacity(items);
    for row in &rows {
        match row {
            Row::Heading(text) => items_out.push(ListItem::new(Line::from(Span::styled(
                format!("{}{text}", " ".repeat(cols.lead())),
                theme::muted(),
            )))),
            Row::Tank(tank) => {
                let selected = starts.len() == sel;
                starts.push(items_out.len());
                items_out.push(ListItem::new(select_line(
                    tank_line(tank, cols, width, selected),
                    selected,
                    true,
                    area.width,
                )));
            }
        }
    }
    let render_sel = starts.get(sel).copied().unwrap_or(0);
    draw_following_list(
        frame,
        list_area,
        items_out,
        render_sel,
        &app.overview_selector,
    );
    let block_ends: Vec<usize> = starts.iter().map(|s| s + 1).collect();
    app.overview_selector.starts.replace(starts);
    app.overview_selector.block_ends.replace(block_ends);
}

/// The muted column labels over the table.
fn label_line(cols: Columns) -> Line<'static> {
    let gauge_pad = cell_w(cols.gauge) - FIG;
    Line::from(Span::styled(
        format!(
            "{}{}  {:>FIG$}{}{}  {:>FIG$}",
            " ".repeat(cols.lead()),
            fixed(ACCOUNT, cols.name),
            LABEL_5H,
            " ".repeat(gauge_pad),
            " ".repeat(cols.reset_w()),
            LABEL_7D,
        ),
        theme::muted(),
    ))
}

/// One claude account. `place` is its index among the shown chain members,
/// `members` their count.
fn claude_tank(
    app: &App,
    cfg: &AppConfig,
    profile: &Profile,
    readings: &ReadingsSnapshot,
    reads: &Reads,
    place: Option<usize>,
    members: usize,
) -> Tank {
    let name = profile.name.as_str();
    let usage = readings.usage_of(name);
    let feeding = cfg.is_active(&profile.name);
    let reason = blocked_reason(
        cfg,
        profile,
        reads.kick_lifts.get(name).copied(),
        &reads.key_rejected,
        usage,
        readings.status_of(name),
        app.installs_session_token(&profile.name),
    );
    let dry = place.is_some() && reason.as_ref().is_some_and(cannot_feed);
    let switching = app.activity.lock().ok().is_some_and(|states| {
        crate::usage::selected_activity(&states, profile) == ProfileActivity::Switching
    });
    let busy = switching || app.deleting.as_ref() == Some(&profile.name);
    let mark = if busy {
        Span::styled(spinner_frame(app.tick_count), theme::feed())
    } else if feeding {
        // An account the shunt gateway holds a client token for feeds through
        // it: its own mark, off the tick-kept cache, so no render reads the
        // store.
        let via_shunt = app.shunt_mark.names.iter().any(|held| held == name);
        let glyph = if via_shunt {
            theme::active_shunt_mark()
        } else {
            theme::FEEDING
        };
        Span::styled(glyph, theme::feed())
    } else if dry {
        Span::styled(theme::DRY, theme::spent())
    } else {
        match place {
            Some(_) if members == 1 => Span::styled(theme::RAIL_LONE, theme::muted()),
            Some(0) => Span::styled(theme::RAIL_TOP, theme::muted()),
            Some(i) if i + 1 == members => Span::styled(theme::RAIL_END, theme::muted()),
            Some(_) => Span::styled(theme::RAIL, theme::muted()),
            None => Span::raw(" "),
        }
    };

    let (five_window, long) = overview_windows(profile, readings);
    // DeepSeek bills a wallet, not a window: its balance fills the 5h cell
    // when it reports no window there.
    let balances = (profile.provider == Some(Provider::DeepSeek) && five_window.is_none())
        .then(|| readings.stats_of(name).map(deepseek_balances_to_show))
        .flatten()
        .filter(|b| !b.is_empty());
    let five = if let Some(balances) = balances {
        Fuel::Text(balances.join(", "))
    } else if usage.is_some_and(|u| u.no_five_hour_limit) {
        Fuel::NoLimit
    } else {
        Fuel::reading(five_window.as_ref(), Some(threshold_for(profile)))
    };
    let soft = cfg.state.weekly_switch_threshold_pct();
    let seven = Fuel::reading(
        long.as_ref().map(|l| &l.window),
        Some(member_weekly_line(profile, soft)),
    );
    let reset = feeding
        .then(|| five_window.as_ref().and_then(reset_in_secs))
        .flatten()
        .filter(|s| *s > 0)
        .map(span_label);
    let spent = match &reason {
        Some(BlockedReason::WeeklySpent { resets_in, .. }) => Some(match resets_in {
            Some(secs) if *secs > 0 => format!("spent {}", span_label(*secs)),
            _ => "spent".to_owned(),
        }),
        _ => None,
    };
    let note = if busy {
        Some((
            if switching { "switching" } else { "deleting" }.to_owned(),
            theme::secondary(),
        ))
    } else {
        reason
            .as_ref()
            .and_then(reason_note)
            .or_else(|| claude_note(app, cfg, profile, readings, reads, long.as_ref()))
    };
    Tank {
        mark,
        num: place.map(|i| i + 1),
        name: name.to_owned(),
        feeding,
        quiet: dry,
        five,
        seven,
        reset,
        spent,
        note,
    }
}

/// Whether a reason keeps a chain member from feeding. Old or missing
/// readings block nothing: the walk still counts such a member.
fn cannot_feed(reason: &BlockedReason) -> bool {
    !matches!(reason, BlockedReason::Stale | BlockedReason::NoUsage)
}

/// The walk's reason in a few words, `clauth start --auto --explain`'s
/// vocabulary cut to a note. A spent week rides the 7d cell instead.
fn reason_note(reason: &BlockedReason) -> Option<(String, Style)> {
    let fig = |pct: f64| format!("{:.0}", pct.clamp(0.0, 999.0));
    let (text, style) = match reason {
        BlockedReason::WeeklySpent { .. } => return None,
        BlockedReason::Disabled => (crate::format::DIAG_DISABLED.to_owned(), theme::secondary()),
        BlockedReason::Canceled => (crate::format::DIAG_CANCELED.to_owned(), theme::secondary()),
        BlockedReason::OrgRefused => (
            crate::format::DIAG_ORG_REFUSED.to_owned(),
            theme::secondary(),
        ),
        BlockedReason::AuthBroken => (
            crate::format::DIAG_AUTH_BROKEN.to_owned(),
            theme::secondary(),
        ),
        BlockedReason::KeyRejected => (
            crate::format::DIAG_KEY_REJECTED.to_owned(),
            theme::secondary(),
        ),
        BlockedReason::TokenRejected => (
            crate::format::DIAG_TOKEN_REJECTED.to_owned(),
            theme::secondary(),
        ),
        BlockedReason::LoggedOut => (
            crate::format::DIAG_LOGGED_OUT.to_owned(),
            theme::secondary(),
        ),
        BlockedReason::KickRejected { lifts_in } => (
            format!("blocked {}", span_label(*lifts_in)),
            theme::secondary(),
        ),
        BlockedReason::BudgetSpent => ("budget spent".to_owned(), theme::spent()),
        BlockedReason::FiveHour { pct, .. } => (format!("5h {}", fig(*pct)), theme::spent()),
        BlockedReason::ScopedSpent { label, pct } => {
            (format!("{label} {}", fig(*pct)), theme::spent())
        }
        BlockedReason::CreditCap => ("credit cap".to_owned(), theme::spent()),
        BlockedReason::WeeklySoft { pct, monthly } => (
            format!(
                "{} {}",
                if *monthly { LABEL_30D } else { LABEL_7D },
                fig(*pct)
            ),
            theme::spent(),
        ),
        BlockedReason::Stale => ("stale".to_owned(), theme::muted()),
        BlockedReason::NoUsage => ("no reading".to_owned(), theme::muted()),
    };
    Some((text, style))
}

/// A claude row's note when the walk names no reason: the first of its
/// login's health, its fetch state, a ringing usage alert, its plan date,
/// banked resets, peak hours, live sessions and a monthly window.
fn claude_note(
    app: &App,
    cfg: &AppConfig,
    profile: &Profile,
    readings: &ReadingsSnapshot,
    reads: &Reads,
    long: Option<&OverviewLong>,
) -> Option<(String, Style)> {
    use crate::usage::FetchStatus;
    let name = profile.name.as_str();
    let quiet = |text: &str| Some((text.to_owned(), theme::muted()));
    if token_danger(app, profile, &reads.dead_logins, reads.now) {
        return Some(("token bad".to_owned(), theme::secondary()));
    }
    // A dead pair its setup token outlives: still serving, figures stale.
    if cfg.state.is_auth_broken(&profile.name) {
        return quiet("token only");
    }
    match readings.status_of(name) {
        Some(FetchStatus::Failed) => return Some(("fetch failed".to_owned(), theme::secondary())),
        Some(FetchStatus::AuthExpired) => {
            return Some(("login expired".to_owned(), theme::secondary()));
        }
        _ => {}
    }
    let (five, seven) = overview_windows(profile, readings);
    if !crate::usage::any_fetch_leg_polls(profile) && (five.is_some() || seven.is_some()) {
        return quiet("cached");
    }
    if app.bell_fired.is_ringing(name) {
        return Some(("alert".to_owned(), theme::secondary()));
    }
    if let Some(chip) =
        overview_plan_chip(app, cfg, profile, readings, &reads.dead_logins, reads.now)
    {
        return Some((chip, theme::secondary()));
    }
    if let Some(n) = app
        .claude_resets
        .get(name)
        .map(|r| r.usable)
        .filter(|n| *n > 0)
    {
        return quiet(&format!("↺ {n}"));
    }
    if peak_live(app, profile) {
        return quiet("peak hours");
    }
    let sessions = app.live_sessions.member(&profile.name);
    if sessions.sessions > 0 {
        let follow = if sessions.following > 0 { " ⇄" } else { "" };
        return quiet(&format!("{} live{follow}", sessions.sessions));
    }
    long.filter(|l| l.monthly).and_then(|_| quiet(LABEL_30D))
}

/// One codex account: no feed line (the chain is claude's), its active mark,
/// and no switch line on either gauge.
fn codex_tank(row: &CodexRow) -> Tank {
    Tank {
        mark: if row.active {
            Span::styled(theme::active_codex_mark(), theme::secondary())
        } else {
            Span::raw(" ")
        },
        num: None,
        name: row.name.as_str().to_owned(),
        feeding: false,
        quiet: false,
        five: Fuel::reading(row.five_hour.as_ref(), None),
        seven: Fuel::reading(row.seven_day.as_ref(), None),
        reset: None,
        spent: None,
        note: if row.broken {
            Some((
                crate::format::DIAG_AUTH_BROKEN.to_owned(),
                theme::secondary(),
            ))
        } else {
            row.resets
                .filter(|n| *n > 0)
                .map(|n| (format!("↺ {n}"), theme::muted()))
        },
    }
}

/// One pool account: a spinner while a remove or refresh runs on it, its
/// state as the note, and a paused or disabled row stepped down.
fn pool_tank(
    app: &App,
    family: Option<crate::gateway_admin::PoolFamily>,
    account: &crate::gateway_admin::PoolAccount,
) -> Tank {
    let running = app
        .pool_mutation_row
        .as_ref()
        .is_some_and(|(running_family, name)| {
            family == Some(*running_family) && account.name == name.as_str()
        });
    let note = if account.needs_relogin {
        Some(("re-login".to_owned(), theme::secondary()))
    } else if account.paused {
        Some(("paused".to_owned(), theme::muted()))
    } else if account.disabled {
        Some((crate::format::DIAG_DISABLED.to_owned(), theme::muted()))
    } else {
        account.cooldown_secs_remaining.map(|secs| {
            (
                format!("cooling {}", span_label(secs as i64)),
                theme::secondary(),
            )
        })
    };
    Tank {
        mark: if running {
            Span::styled(spinner_frame(app.tick_count), theme::secondary())
        } else {
            Span::raw(" ")
        },
        num: None,
        name: escape_control(&account.name),
        feeding: false,
        quiet: account.paused || account.disabled,
        five: Fuel::reading(
            pool_window(account.utilization_5h, account.reset_5h).as_ref(),
            None,
        ),
        seven: Fuel::reading(
            pool_window(account.utilization_7d, account.reset_7d).as_ref(),
            None,
        ),
        reset: None,
        spent: None,
        note,
    }
}

/// Weeks of allowance a chain member still holds under its weekly line.
fn tank_reserve(tank: &Tank) -> f64 {
    match tank.seven {
        Fuel::Reading {
            pct,
            line: Some(line),
            ..
        } => (line - pct).max(0.0) / 100.0,
        _ => 0.0,
    }
}

/// A span in two units, the larger first: `1d1h`, `4h52`, `52m`.
fn span_label(secs: i64) -> String {
    let mins = secs.max(0) / 60;
    let (d, h, m) = (mins / 1440, mins / 60 % 24, mins % 60);
    match (d, h) {
        (0, 0) => format!("{m}m"),
        (0, _) => format!("{h}h{m:02}"),
        _ if h == 0 => format!("{d}d"),
        _ => format!("{d}d{h}h"),
    }
}

/// The style a figure and its gauge fill take: muted for an old or stepped-
/// down reading, red past the switch line, clay on the feeding row.
fn fuel_style(tank: &Tank, pct: f64, line: Option<f64>, old: bool, fill: bool) -> Style {
    if old || (tank.quiet && !tank.feeding) {
        theme::muted()
    } else if line.is_some_and(|l| pct >= l) {
        theme::spent()
    } else if tank.feeding {
        theme::feed()
    } else if fill {
        theme::secondary()
    } else {
        theme::primary()
    }
}

/// `cells` of gauge: eighth blocks on a `·` track, a `╎` tick in the cell
/// holding `line` while the fill has not covered it.
fn gauge_spans(pct: f64, line: Option<f64>, cells: usize, fill: Style) -> Vec<Span<'static>> {
    let eighths = (pct.clamp(0.0, 100.0) / 100.0 * (cells * 8) as f64).round() as usize;
    let tick = line.map(|l| ((l.clamp(0.0, 100.0) / 100.0 * cells as f64) as usize).min(cells - 1));
    let mut spans: Vec<Span<'static>> = Vec::new();
    for i in 0..cells {
        let filled = eighths.saturating_sub(i * 8).min(8);
        let (glyph, style) = if filled == 8 {
            (theme::EIGHTHS[8], fill)
        } else if tick == Some(i) {
            (theme::TICK, theme::secondary())
        } else if filled > 0 {
            (theme::EIGHTHS[filled], fill)
        } else {
            (theme::GAUGE_TRACK, theme::muted())
        };
        if let Some(last) = spans.last_mut().filter(|last| last.style == style) {
            last.content.to_mut().push_str(glyph);
        } else {
            spans.push(Span::styled(glyph.to_owned(), style));
        }
    }
    spans
}

/// One window cell, `cell_w(gauge)` wide. `spent` takes the gauge's place
/// when it fits there.
fn fuel_spans(tank: &Tank, fuel: &Fuel, gauge: usize, spent: Option<&str>) -> Vec<Span<'static>> {
    let width = cell_w(gauge);
    let word = |text: &str, style: Style| {
        let text = truncate(text, width);
        let pad = width.saturating_sub(grapheme_cells(&text));
        vec![Span::styled(text, style), Span::raw(" ".repeat(pad))]
    };
    match fuel {
        Fuel::Reading { pct, line, old } => {
            let figure = format!("{:>FIG$}", format!("{:.0}", pct.clamp(0.0, 999.0)));
            let mut spans = vec![Span::styled(
                figure,
                fuel_style(tank, *pct, *line, *old, false),
            )];
            if gauge > 0 {
                spans.push(Span::raw(" "));
                match spent.filter(|s| grapheme_cells(s) <= gauge) {
                    Some(text) => spans.extend(word_in(text, gauge, theme::spent())),
                    None => spans.extend(gauge_spans(
                        *pct,
                        *line,
                        gauge,
                        fuel_style(tank, *pct, *line, *old, true),
                    )),
                }
            }
            spans
        }
        Fuel::NoLimit => {
            let text = ["no 5h limit", "no limit"]
                .into_iter()
                .find(|t| t.len() <= width)
                .unwrap_or("  ∞");
            word(text, theme::muted())
        }
        Fuel::Text(text) => word(text, theme::secondary()),
        Fuel::Empty => word(&format!("{:>FIG$}", "—"), theme::muted()),
    }
}

/// `text` left in `cells`, padded.
fn word_in(text: &str, cells: usize, style: Style) -> Vec<Span<'static>> {
    let pad = cells.saturating_sub(grapheme_cells(text));
    vec![
        Span::styled(text.to_owned(), style),
        Span::raw(" ".repeat(pad)),
    ]
}

/// One table row at `width` cells.
fn tank_line(tank: &Tank, cols: Columns, width: usize, selected: bool) -> Line<'static> {
    let mut spans = vec![tank.mark.clone(), Span::raw(" ")];
    if cols.num > 0 {
        let num = tank.num.map(|n| n.to_string()).unwrap_or_default();
        spans.push(Span::styled(
            format!("{num:>w$}  ", w = cols.num),
            theme::muted(),
        ));
    }
    let name_style = if tank.feeding {
        theme::feed()
    } else if tank.quiet {
        theme::secondary()
    } else {
        theme::primary()
    };
    let name_style = if selected {
        name_style.bold()
    } else {
        name_style
    };
    let (name, pad) = fixed_split(&tank.name, cols.name);
    spans.push(Span::styled(name, name_style));
    spans.push(Span::raw(format!("{pad}  ")));
    spans.extend(fuel_spans(tank, &tank.five, cols.gauge, None));
    if cols.reset > 0 {
        let reset = tank.reset.as_deref().unwrap_or("");
        spans.push(Span::styled(
            format!(" {reset:<w$}", w = cols.reset),
            theme::secondary(),
        ));
    }
    spans.push(Span::raw("  "));
    let spent = tank.spent.as_deref();
    spans.extend(fuel_spans(tank, &tank.seven, cols.gauge, spent));
    // The note column: a spent week the gauge could not hold, else the note.
    let spent_in_gauge = spent.is_some_and(|s| cols.gauge > 0 && grapheme_cells(s) <= cols.gauge);
    let note = match spent {
        Some(text) if !spent_in_gauge => Some((text.to_owned(), theme::spent())),
        _ => tank.note.clone(),
    };
    let room = width.saturating_sub(cols.note_at());
    if let Some((text, style)) = note
        && room >= NOTE_MIN
    {
        spans.push(Span::raw("  "));
        spans.push(Span::styled(truncate(&text, room), style));
    }
    Line::from(spans)
}

/// The line under the table: the walk's next pick (and how soon, while the
/// feeding account's burn reaches its line before it refills), the feeding
/// account's switch lines, and the reserve. Pieces drop from the right to
/// fit `width`; the next pick stays.
fn feed_line(
    app: &App,
    cfg: &AppConfig,
    readings: &ReadingsSnapshot,
    reads: &Reads,
    members: usize,
    reserve: f64,
    width: usize,
) -> Line<'static> {
    if members == 0 {
        return Line::from(Span::styled(
            "no fallback chain · add one on the fallback tab",
            theme::muted(),
        ));
    }
    let mut pieces: Vec<Vec<Span<'static>>> = Vec::new();
    let eta = reads
        .eta
        .map(|s| format!(" in {}", span_label(s)))
        .unwrap_or_default();
    match (
        &reads.next,
        soonest_resume(cfg, &reads.key_rejected, &readings.usage),
    ) {
        (Some(SwitchAction::To(name)), _) => pieces.push(vec![
            Span::styled("next ", theme::muted()),
            Span::styled(name.clone(), theme::primary()),
            Span::styled(eta, theme::muted()),
        ]),
        (Some(SwitchAction::Off), _) => pieces.push(vec![
            Span::styled("next ", theme::muted()),
            Span::styled("sign out", theme::spent()),
            Span::styled(eta, theme::muted()),
        ]),
        (None, Some((name, secs))) => pieces.push(vec![
            Span::styled("all spent · ", theme::spent()),
            Span::styled(name, theme::primary()),
            Span::styled(format!(" refills in {}", span_label(secs)), theme::muted()),
        ]),
        (None, None) => {}
    }
    let active = cfg.state.active_profile.as_ref().and_then(|n| cfg.find(n));
    let soft = cfg.state.weekly_switch_threshold_pct();
    let (five_line, week_line) = active.map_or((crate::fallback::DEFAULT_THRESHOLD, soft), |p| {
        (threshold_for(p), member_weekly_line(p, soft))
    });
    pieces.push(vec![Span::styled(
        format!("switch at 5h {five_line:.0} · 7d {week_line:.0}"),
        theme::muted(),
    )]);
    pieces.push(vec![Span::styled(
        format!("reserve {reserve:.1} wk"),
        theme::muted(),
    )]);
    // A wallet-billed active's runway: its funded balance against its burn.
    if let Some(active) = active
        && active.usage_cache_is_third_party()
        && let Some(rate) = app.wallet_rate_for(&active.name, readings.stats_of(&active.name))
    {
        let secs = (rate.amount / rate.per_day * 86_400.0) as i64;
        pieces.push(vec![Span::styled(
            format!("{} lasts {}", rate.label, span_label(secs)),
            theme::muted(),
        )]);
    }
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut used = 0;
    for piece in pieces {
        let w: usize = piece.iter().map(Span::width).sum();
        let sep = if spans.is_empty() { 0 } else { 3 };
        if used + sep + w > width && !spans.is_empty() {
            break;
        }
        if sep > 0 {
            spans.push(Span::styled(" · ", theme::muted()));
        }
        spans.extend(piece);
        used += sep + w;
    }
    Line::from(spans)
}

/// The walk's next pick, and how soon the feeding account's burn reaches its
/// 5h line when that lands before the window refills.
fn next_pick(
    app: &App,
    key_rejected: &HashSet<ProfileName>,
) -> (Option<SwitchAction>, Option<i64>) {
    let projection = app.auto_switch_projection(key_rejected);
    let eta = projection
        .active_usage
        .as_ref()
        .and_then(|u| u.five_hour.as_ref())
        .and_then(|w| {
            let eta = burn_rate_eta(
                projection.active_rate,
                w.utilization,
                projection.active_threshold,
            )?;
            reset_in_secs(w)
                .is_none_or(|reset| eta < reset)
                .then_some(eta)
        });
    (projection.action, eta)
}

// ── Shared with the Usage tab and the help legend ─────────────────────────

/// A pool account's window as the bracketed bar renders it: shunt reports a
/// 0-1 fraction for every family and an epoch-seconds reset, the claude row's
/// bar model reads a 0-100 utilization and an ISO reset stamp. The one
/// conversion both the width band, [`render_pool_row`] and the Usage pool pane
/// use.
pub(super) fn pool_window(utilization: Option<f64>, reset: Option<u64>) -> Option<UsageWindow> {
    utilization.map(|fraction| UsageWindow {
        utilization: fraction * 100.0,
        resets_at: reset.map(|secs| crate::usage::epoch_secs_to_iso(secs as i64)),
    })
}

/// Whether the profile's PROVIDER is on peak-rate hours right now, sampled off
/// the price table's store rows (the same schedule the Usage tab's `pricing`
/// row uses). Profiles with no store-backed provider (flat-rate, OAuth,
/// generic endpoints, OpenRouter) answer `false` — the marker column stays as
/// it was.
fn peak_live(app: &App, profile: &Profile) -> bool {
    app.peak_state_for(profile).is_some_and(|s| s.peak)
}

/// The dead-login fingerprints the usage probe landed, per account
/// ([`App::third_party_broken`]). Taken before the config guard, which the
/// store ranks below.
pub(super) fn dead_logins(app: &App) -> HashMap<String, u64> {
    app.third_party_broken.lock().map_or_default(|m| m.clone())
}

/// Whether the usage probe found the account's setup token refused: the
/// dead-login fingerprint it landed is this login's own.
fn setup_token_refused(profile: &Profile, dead_logins: &HashMap<String, u64>) -> bool {
    crate::usage::dead_login_is_setup_token(profile)
        && crate::usage::dead_login_fingerprint(profile)
            .is_some_and(|fp| dead_logins.get(profile.name.as_str()) == Some(&fp))
}

/// Whether a claude row's marker column draws `⊘` at `now` (epoch seconds):
/// its long-lived token is expired or mis-filled, read off the
/// per-frame-free [`App::session_tokens`] cache, or the usage probe found its
/// setup token refused. Either way the next switch signs its sessions out.
fn token_danger(
    app: &App,
    profile: &Profile,
    dead_logins: &HashMap<String, u64>,
    now: i64,
) -> bool {
    setup_token_refused(profile, dead_logins)
        || app
            .session_tokens
            .get(profile.name.as_str())
            .is_some_and(|s| s.is_danger(now.saturating_mul(1000)))
}

/// Whether a claude row's marker column draws a dead login at `now` (epoch
/// seconds): `×` (a broken login) or `⊘` ([`token_danger`]). The login half
/// of the working-account gate [`plan_chip`] takes.
pub(super) fn login_dead(
    app: &App,
    cfg: &AppConfig,
    profile: &Profile,
    dead_logins: &HashMap<String, u64>,
    now: i64,
) -> bool {
    cfg.is_auth_broken(&profile.name) || token_danger(app, profile, dead_logins, now)
}

/// [`plan_chip`] for an Overview row, its login read off [`login_dead`].
fn overview_plan_chip(
    app: &App,
    cfg: &AppConfig,
    profile: &Profile,
    readings: &ReadingsSnapshot,
    dead_logins: &HashMap<String, u64>,
    now: i64,
) -> Option<String> {
    let dead = login_dead(app, cfg, profile, dead_logins, now);
    plan_chip(profile, readings, dead, now)
}

/// The plan chip a claude row carries in its chip slot at `now` (epoch
/// seconds, the frame's clock): `renews in 3d` / `renews today` off
/// `plan_renews`, `ends in 3d` / `ends today` off `plan_ends`, while the
/// plan's day starts before the account's 7d window resets
/// ([`crate::usage::PlanDates::end_before_reset`]), so the plan bills or
/// ends with this week's allowance still running. No 7d reading, no chip.
/// Only a working account carries one: enabled, its login sound
/// (`login_dead` false) and its plan still serving (no `⊖`). The one
/// predicate the Overview's sizing, its rows and the Usage tab's `plan` tail
/// all read.
pub(super) fn plan_chip(
    profile: &Profile,
    readings: &ReadingsSnapshot,
    login_dead: bool,
    now: i64,
) -> Option<String> {
    if profile.is_disabled()
        || login_dead
        || crate::fallback::refuses_service_from_info(readings.usage_of(&profile.name))
    {
        return None;
    }
    let end = profile
        .plan_dates()
        .end_before_reset(now, week_reset(profile, readings)?)?;
    let today = crate::format::local_day(now)?;
    let verb = end.verb(today);
    Some(match end.days_left(today) {
        0 => format!("{verb} today"),
        days => format!("{verb} in {days}d"),
    })
}

/// The epoch second the account's aggregate 7d window resets: `usage.seven_day`
/// off a reading, else the `7d` stats bar. Never a per-model week or a monthly
/// quota; `None` with no such window or no parseable reset.
fn week_reset(profile: &Profile, readings: &ReadingsSnapshot) -> Option<i64> {
    let resets_at = match readings.usage_of(&profile.name) {
        Some(usage) => usage.seven_day.as_ref()?.resets_at.as_deref(),
        None => readings
            .stats_of(&profile.name)?
            .bars
            .iter()
            .find(|b| b.label == LABEL_7D)?
            .resets_at
            .as_deref(),
    };
    iso_to_epoch_secs(resets_at?)
}

/// DeepSeek balance total strings (e.g. `"1.71 USD"`, `"100.00 CNY"`) to show
/// in the overview cell, sorted by numeric amount descending. All funded
/// wallets are included; when none are funded, only the highest one is
/// returned — an account with no funds is still a real account, and a blank
/// cell would read as no-data. Empty when there is no cached snapshot or no
/// balance row. The wallet set is the shared
/// [`crate::providers::funded_wallets`] selection, so this column and the MCP
/// roster's rank drop the same zero-amount wallets.
fn deepseek_balances_to_show(stats: &crate::providers::ThirdPartyStats) -> Vec<String> {
    let mut wallets = crate::providers::funded_wallets(&stats.rows);
    let no_funded = wallets.is_empty();
    if no_funded {
        wallets = crate::providers::balance_wallets(&stats.rows);
    }
    wallets.sort_by(|a, b| b.amount.total_cmp(&a.amount));
    if no_funded {
        wallets.truncate(1);
    }
    wallets.into_iter().map(|w| w.value).collect()
}

/// The overview's long-window slot: the window, plus whether it is the monthly
/// one (so the cell prefixes `30d ` — the header stays `7d` — and the reset
/// drain reads the monthly pace).
struct OverviewLong {
    window: UsageWindow,
    monthly: bool,
}

/// The `(5h, long)` windows to show in the overview row. OAuth profiles use
/// their live `UsageInfo`; an api-key/provider profile carries one only when it
/// was seeded from its provider windows, so each missing slot is synthesized
/// from the third-party bar whose label matches (`5h` / `7d`) — the same
/// labels `zai` decodes from its window codes. The second slot is the account's
/// LONG window: the 7d window when present, else the provider-marked monthly
/// quota (an OAuth reading has no monthly, so its 7d-else-first-scoped
/// fallback stays byte-identical). `None` per slot when no source exists
/// (renders `—`), and in the 5h slot of a plan with no 5h limit: that cell
/// reads `no limit`, so a 5h window its stored body still carries neither
/// draws nor sizes the column, as the Usage tab hides it.
fn overview_windows(
    profile: &Profile,
    readings: &ReadingsSnapshot,
) -> (Option<UsageWindow>, Option<OverviewLong>) {
    if let Some(usage) = readings.usage_of(&profile.name) {
        let long = if profile.usage_cache_is_third_party() {
            usage.long_window().map(|(label, w)| OverviewLong {
                window: w.clone(),
                monthly: label == LABEL_30D,
            })
        } else {
            usage.weekly_window().map(|w| OverviewLong {
                window: w.clone(),
                monthly: false,
            })
        };
        let five = usage
            .five_hour
            .clone()
            .filter(|_| !usage.no_five_hour_limit);
        return (five, long);
    }
    let Some(bars) = readings.stats_of(&profile.name).map(|s| &s.bars) else {
        return (None, None);
    };
    let window_for = |label: &str| {
        bars.iter().find(|b| b.label == label).map(|b| UsageWindow {
            utilization: b.pct,
            resets_at: b.resets_at.clone(),
        })
    };
    (
        window_for(LABEL_5H),
        window_for(LABEL_7D).map(|window| OverviewLong {
            window,
            monthly: false,
        }),
    )
}

/// The projected-switch mark a target member's chain row leads its eta with.
/// One source for the row and the help modal's glyph legend, so the legend
/// cannot drift from the glyph or the hue the chain renders.
pub(super) fn switch_mark() -> Span<'static> {
    Span::styled("\u{21b2}", theme::faint())
}

/// Seconds until `current` crosses `threshold` at the given 5h-window burn
/// `rate` (%/h, from [`App::active_burn_rate`]). Returns `None` when there's no
/// rate yet, the rate is flat/negative, or utilization is already at/above the
/// threshold.
fn burn_rate_eta(rate: Option<f64>, current: f64, threshold: f64) -> Option<i64> {
    if current >= threshold {
        return None;
    }
    let rate = rate?;
    if rate <= 0.0 {
        return None;
    }
    let hours = (threshold - current) / rate;
    if hours <= 0.0 {
        return None;
    }
    Some((hours * 3600.0) as i64)
}

#[cfg(test)]
#[path = "../../../tests/inline/tui_render_overview.rs"]
mod tests;
