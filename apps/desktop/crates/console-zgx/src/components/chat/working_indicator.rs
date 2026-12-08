//! Ported from GPUI `console-ui/src/chat/working_indicator.rs`: the live
//! "still working" indicator below the streaming transcript. Compose has no
//! pulse clock yet, so the dots render at a fixed phase.

use zgx::{
    compose::{View, prelude::*},
    theme::token,
};

use super::{ACCENT, TEXT_TERTIARY, format_working_elapsed};

/// The live working indicator: three dots plus "Working for Ns". The GPUI
/// version animates a brightness wave on a shared pulse clock; compose has no
/// motion helper yet, so the dots render at their mid-wave brightness.
pub struct WorkingIndicator {
    /// Unix seconds when the run started streaming.
    started_at: i64,
}

impl WorkingIndicator {
    pub fn new(started_at: i64) -> Self {
        Self { started_at }
    }

    pub fn view(&self) -> View {
        let started_at = self.started_at;
        row()
            .gap(7.)
            .text_size(11.5)
            .text_color(token(TEXT_TERTIARY))
            .child(working_wave_dots())
            .child(text_signal(move || {
                let seconds = (|| {
                    let started_at = if started_at > 10_000_000_000 {
                        started_at / 1000
                    } else {
                        started_at
                    };
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|since| since.as_secs() as i64)
                        .unwrap_or(0);
                    (now - started_at).max(0) as u64
                })();
                format!("Working for {}", format_working_elapsed(seconds))
            }))
    }
}

/// Three dots chasing a brightness wave, phase-offset so the bright spot
/// travels left to right. Static until a compose motion helper exists.
fn working_wave_dots() -> View {
    row()
        .gap(3.5)
        .children((0..3).map(|index| {
            let phase = 0.5 - index as f32 * 0.18;
            let wave = ((phase * std::f32::consts::TAU).sin() + 1.0) / 2.0;
            div()
                .w(4.5)
                .h(4.5)
                .shrink_0()
                .rounded(2.25)
                .bg(token(ACCENT))
                .opacity(0.25 + 0.75 * wave)
        }))
        .into()
}
