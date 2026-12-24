//! The system's "no animations" setting, which Preferences ▸ Animation effects follows unless it is
//! set to On or Off (`localpdf_ui_egui::motion`).
//!
//! Windows: Settings ▸ Accessibility ▸ Visual effects ▸ Animation effects (in the Control Panel,
//! "Show animations in Windows"), read through WinRT's `UISettings.AnimationsEnabled`. Other
//! systems aren't asked yet: there the window animates as before.

use localpdf_ui_egui::motion::MotionSource;

/// Asks the system each time, and logs the answer when it changes.
pub fn source() -> MotionSource {
    source_of(animations_enabled)
}

/// [`source`] with the system passed in.
fn source_of<E: std::fmt::Display>(enabled: impl Fn() -> Result<bool, E> + 'static) -> MotionSource {
    let last = std::cell::Cell::new(None);
    Box::new(move || {
        let reduced = reduced(enabled());
        if reduced.is_some() && last.replace(reduced) != reduced {
            log::info!("system animation effects: {}", if reduced == Some(true) { "off" } else { "on" });
        }
        reduced
    })
}

/// Whether the system asks for no animations; `None` when it can't be asked.
fn reduced<E: std::fmt::Display>(enabled: Result<bool, E>) -> Option<bool> {
    match enabled {
        Ok(enabled) => Some(!enabled),
        Err(e) => {
            log::debug!("system animation effects: {e}");
            None
        }
    }
}

fn animations_enabled() -> windows::core::Result<bool> {
    windows::UI::ViewManagement::UISettings::new()?.AnimationsEnabled()
}

#[cfg(test)]
mod tests {
    /// The setting is asked each time, so a change while the app is open is seen; a system that can't be asked leaves
    /// the window animating as before. The system's own answer is not read here: it is the person's.
    #[test]
    fn the_answer_is_the_systems_animation_effects_setting() {
        let answers = std::cell::RefCell::new(vec![Err("not here"), Ok(true), Ok(false), Ok(false)]);
        let source = super::source_of(move || answers.borrow_mut().pop().unwrap_or(Err("asked too often")));
        assert_eq!([source(), source(), source(), source()], [Some(true), Some(true), Some(false), None]);
    }
}
