//! Help ▸ Check for updates (issue #28), with stand-in release sources (no network).

use std::sync::Arc;

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use localpdf_ui_egui::LocalPDFApp;
use localpdf_ui_egui::updates::UpdateSource;

fn release(tag: &str) -> craft_update::Release {
    craft_update::Release {
        tag: tag.to_string(),
        version: craft_update::parse_version(tag),
        html_url: format!("https://github.com/Styx-Studios/Local-PDF/releases/tag/{tag}"),
        ..Default::default()
    }
}

/// `Ok(Some(tag))` is a newer release, `Ok(None)` is up to date.
fn source(answer: Result<Option<&str>, &str>) -> UpdateSource {
    let answer = answer.map(|tag| tag.map(release)).map_err(str::to_string);
    Arc::new(move || answer.clone())
}

fn harness(answer: Result<Option<&str>, &str>) -> Harness<'static, LocalPDFApp> {
    Harness::builder().with_size(egui::vec2(1200.0, 800.0)).build_eframe(move |_cc| {
        let mut app = LocalPDFApp::new();
        app.set_option("language", "en").unwrap();
        app.set_update_source(source(answer));
        app
    })
}

/// Run frames until the background check has reported. By what the dialog shows, with the
/// same 30-second deadline as `support::wait_until`, not for a fixed second: under load the
/// check's thread can take longer (#1277).
fn settle(h: &mut Harness<'static, LocalPDFApp>) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        h.run_steps(2);
        if h.query_by_label_contains("Checking for a newer version").is_none() {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "timed out waiting for the update check");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    h.run_steps(2);
}

#[test]
fn a_newer_release_is_offered_for_download() {
    let mut h = harness(Ok(Some("v99.0.0")));
    h.state_mut().execute("help.check_updates");
    settle(&mut h);
    h.get_by_label_contains("Local PDF 99.0.0 is available");
    h.get_by_label("DOWNLOAD");
    h.get_by_label("LATER").click();
    h.run_steps(3);
    assert!(h.query_by_label_contains("is available").is_none(), "Later closes the dialog");
}

#[test]
fn an_up_to_date_or_failed_check_says_so() {
    let mut h = harness(Ok(None));
    h.state_mut().execute("help.check_updates");
    settle(&mut h);
    h.get_by_label_contains("is up to date");
    assert!(h.query_by_label("Download").is_none());

    let mut h = harness(Err("couldn't reach GitHub"));
    h.state_mut().execute("help.check_updates");
    settle(&mut h);
    h.get_by_label_contains("Couldn't check for updates: couldn't reach GitHub");
}

#[test]
fn nothing_is_asked_until_the_user_checks() {
    // The desktop app turns the check at start on, but the saved preference has it off: the source is
    // only called from the command.
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = calls.clone();
    let mut h = Harness::builder().with_size(egui::vec2(1200.0, 800.0)).build_eframe(move |_cc| {
        let mut app = LocalPDFApp::new();
        app.set_option("language", "en").unwrap();
        app.restore(r#"{"check_updates_at_startup": false}"#);
        assert!(!app.check_updates_at_startup, "the saved preference is read back");
        app.set_startup_update_check(true);
        let counted = counted.clone();
        app.set_update_source(Arc::new(move || {
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(Some(release("v99.0.0")))
        }));
        app
    });
    settle(&mut h);
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert!(h.query_by_label_contains("is available").is_none());
    h.state_mut().execute("help.check_updates");
    settle(&mut h);
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    h.get_by_label_contains("Local PDF 99.0.0 is available");
}

#[test]
fn the_check_at_start_offers_the_prompt_and_later_dismisses_it() {
    let mut h = Harness::builder().with_size(egui::vec2(1200.0, 800.0)).build_eframe(|_cc| {
        let mut app = LocalPDFApp::new();
        app.set_option("language", "en").unwrap();
        app.set_update_source(source(Ok(Some("v99.0.0"))));
        app.set_startup_update_check(true);
        app
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while h.query_by_label_contains("is available").is_none() {
        h.run_steps(2);
        assert!(std::time::Instant::now() < deadline, "timed out waiting for the startup prompt");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    h.get_by_label("LATER").click();
    h.run_steps(3);
    assert!(h.query_by_label_contains("is available").is_none(), "Later closes the prompt");
}

#[test]
fn the_check_at_start_is_on_by_default_and_follows_the_preference() {
    let app = LocalPDFApp::new();
    assert!(app.check_updates_at_startup, "checking at start is on by default");
    assert!(localpdf_ui_egui::updates::check_at_start_enabled(&app));
    let mut off = LocalPDFApp::new();
    off.check_updates_at_startup = false;
    assert!(!localpdf_ui_egui::updates::check_at_start_enabled(&off), "the preference off stops the check at start");
}

#[test]
fn settings_from_before_the_option_still_check_at_start() {
    let mut app = LocalPDFApp::new();
    // A settings file written before the option existed has no key for it.
    app.restore(r#"{"language":"de","reload_changed_files":false}"#);
    assert!(app.check_updates_at_startup, "an old settings file keeps the default");
}

#[test]
fn the_option_off_survives_saving_and_restoring() {
    let mut app = LocalPDFApp::new();
    app.check_updates_at_startup = false;
    let saved = app.persist();
    let value: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(value["check_updates_at_startup"], serde_json::json!(false));
    let mut later = LocalPDFApp::new();
    later.restore(&saved);
    assert!(!later.check_updates_at_startup, "the preference comes back off");
}

#[test]
fn preferences_turn_the_check_at_start_off() {
    let mut h = Harness::builder().with_size(egui::vec2(1200.0, 900.0)).build_eframe(|_cc| {
        let mut app = LocalPDFApp::new();
        app.set_option("language", "en").unwrap();
        app
    });
    h.run_steps(4);
    h.state_mut().dialog = Some(localpdf_ui_egui::Dialog::Preferences);
    h.run_steps(4);
    let check = h.get_by_role_and_label(egui::accesskit::Role::CheckBox, "Check for updates at startup");
    check.scroll_to_me();
    h.run_steps(4);
    let check = h.get_by_role_and_label(egui::accesskit::Role::CheckBox, "Check for updates at startup");
    assert_eq!(check.accesskit_node().toggled(), Some(egui::accesskit::Toggled::True), "the box shows the preference on");
    check.click();
    h.run_steps(3);
    h.get_by_label("OK").click();
    h.run_steps(3);
    assert!(h.state().dialog.is_none(), "OK closes Preferences");
    assert!(!h.state().check_updates_at_startup, "unchecking the box turns the check at start off");
}
