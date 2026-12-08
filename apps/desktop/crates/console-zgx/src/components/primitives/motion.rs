//! Shared pulse clock for the repeating loaders.
//!
//! A repeating loader must not pin the window at display rate. Loaders read
//! their phase from one shared clock: it ticks at ~30 fps, drives only the
//! signals that asked for it, and parks itself once the last lease lapses —
//! quiescence needs no unsubscribe step.

use std::{
    cell::RefCell,
    time::{Duration, Instant},
};

use zgx::{
    compose::{Context, View, prelude::*},
    reactive::Signal,
};

use crate::icons::{IconName, app_icon};

/// Repeat-tick interval (~30 fps): visually equivalent for these chunky
/// pulses and spins at a quarter of a ProMotion display's redraws.
const PULSE_TICK: Duration = Duration::from_millis(33);

/// How long a lease stays on the tick list after it last renewed. One lease
/// outlives a few missed frames; an unmounted loader's component drops its
/// task and its lease, letting the clock park.
const PULSE_LEASE: Duration = Duration::from_millis(300);

/// The rotating `loader-circle` spinners' period.
const SPINNER_PERIOD: Duration = Duration::from_millis(900);

struct Lease {
    until: Instant,
    period: Duration,
    stride: u32,
    ticks: u64,
    phase: Signal<f32>,
}

#[derive(Default)]
struct PulseClock {
    leases: Vec<Lease>,
    running: bool,
}

thread_local! {
    static CLOCK: RefCell<PulseClock> = RefCell::new(PulseClock::default());
    static PULSE_EPOCH: Instant = Instant::now();
}

/// A signal riding the shared pulse clock: it advances through 0..1 once per
/// `period`, ticking every `stride`-th 30 fps tick, for as long as the
/// component that asked for it stays mounted.
///
/// This replaces GPUI's `Pulse` element and its `Entity`-per-loader trick:
/// zgx redraws exactly what reads the signal, so no per-loader isolation is
/// needed.
pub fn pulse_signal(cx: &mut Context, period: Duration, stride: u32) -> Signal<f32> {
    let phase = cx.state(0.0_f32);
    CLOCK.with_borrow_mut(|clock| {
        clock.leases.push(Lease {
            until: Instant::now() + PULSE_LEASE,
            period,
            stride: stride.max(1),
            ticks: 0,
            phase: phase.clone(),
        });
    });
    start_pulse_clock(cx);
    phase
}

fn start_pulse_clock(cx: &mut Context) {
    let already = CLOCK.with_borrow(|clock| clock.running);
    if already {
        return;
    }
    CLOCK.with_borrow_mut(|clock| clock.running = true);
    cx.tasks().spawn(async move {
        loop {
            zgx::timer::sleep(PULSE_TICK).await;
            let parked = CLOCK.with_borrow_mut(|clock| {
                let now = Instant::now();
                clock.leases.retain(|lease| lease.until > now);
                if clock.leases.is_empty() {
                    clock.running = false;
                    return true;
                }
                for lease in &mut clock.leases {
                    lease.ticks += 1;
                    if lease.ticks % lease.stride.max(1) as u64 != 0 {
                        continue;
                    }
                    let elapsed = now.duration_since(PULSE_EPOCH.with(|epoch| *epoch));
                    let phase = (elapsed.as_secs_f32() / lease.period.as_secs_f32()).fract();
                    lease.phase.set(phase);
                }
                false
            });
            if parked {
                break;
            }
        }
    });
}

/// A rotating loader icon riding the shared clock.
pub fn spin(icon: IconName, size: f32) -> View {
    spinner(icon, size, 1)
}

/// A rotating loader at every second tick (~15 fps).
pub fn spin_slow(icon: IconName, size: f32) -> View {
    spinner(icon, size, 2)
}

fn spinner(icon: IconName, size: f32, stride: u32) -> View {
    component(move |cx| {
        let phase = pulse_signal(cx, SPINNER_PERIOD, stride);
        let rotation = phase.clone();
        div()
            .child(app_icon(icon, size))
            .reactive_style(move || Styles::new().rotate(rotation.get() * std::f32::consts::TAU))
    })
}
