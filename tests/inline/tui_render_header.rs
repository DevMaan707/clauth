//! The one-row header: brand, the account feeding now, the live count and
//! rate, then the tab and the status dot on the right edge; narrow widths
//! shed the rate, the live count and the tab name before the feeding name.

use super::*;
use crate::profile::{AppConfig, AppState, ProfileName};
use crate::testutil::{HomeSandbox, TierSandbox, buffer_rows};

fn app(active: Option<&str>) -> App {
    let profiles = vec![crate::testutil::blank_profile(&ProfileName::from("sneha"))];
    App::new(AppConfig {
        state: AppState {
            active_profile: active.map(Into::into),
            profiles: profiles.iter().map(|p| p.name.clone()).collect(),
            ..AppState::default()
        },
        profiles,
    })
}

fn render(app: &App, width: u16) -> ratatui::buffer::Buffer {
    let mut term =
        ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, 1)).expect("terminal");
    term.draw(|f| draw(f, f.area(), app)).expect("draw");
    term.backend().buffer().clone()
}

#[test]
fn the_header_names_the_feeding_account_and_ends_on_the_status_dot() {
    let _home = HomeSandbox::new();
    let _tier = TierSandbox::new(theme::Tier::Full);
    let app = app(Some("sneha"));
    let buf = render(&app, 60);
    let row = &buffer_rows(&buf)[0];
    assert!(row.starts_with("clauth  feeding sneha · "), "{row}");
    assert!(row.contains(" live · ") && row.contains(" t/s"), "{row}");
    assert!(row.trim_end().ends_with("overview ●"), "{row}");
    assert_eq!(buf[(16, 0)].symbol(), "s");
    assert_eq!(buf[(16, 0)].fg, theme::accent_2_color(), "the name is clay");
}

#[test]
fn a_narrow_header_keeps_the_brand_the_name_and_the_dot() {
    let _home = HomeSandbox::new();
    let app = app(Some("sneha"));
    let row = buffer_rows(&render(&app, 26))[0].clone();
    assert!(row.starts_with("clauth  feeding sneha"), "{row}");
    assert!(row.trim_end().ends_with('●'), "{row}");
    assert!(!row.contains("t/s") && !row.contains("live") && !row.contains("overview"));
}

#[test]
fn no_active_account_reads_idle() {
    let _home = HomeSandbox::new();
    let row = buffer_rows(&render(&app(None), 50))[0].clone();
    assert!(row.starts_with("clauth  idle · "), "{row}");
}
