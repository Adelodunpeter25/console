//! First-run setup components ported from GPUI `console-ui/src/onboarding/`.
//!
//! Takes over the entire main window — no title bar, no sidebar, no
//! workspace — the way the mobile connect screen does.

mod panel;

pub use panel::{OnboardingPanel, SetupStatus, onboarding_panel};
