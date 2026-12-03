//! Per-phase wall-clock timing of the client frame, for `zh-app --profile`.
//!
//! Presentation only: nothing in the simulation reads it. Off by default; a [`scope`] then costs
//! one atomic load. Scopes may nest (a phase and its parts); the report lists them by name in
//! the order they were first seen, with the mean milliseconds per call and the calls.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Instant;

static ENABLED: AtomicBool = AtomicBool::new(false);
static TOTALS: Mutex<Vec<(&'static str, u64, u64)>> = Mutex::new(Vec::new()); // determinism-ok: presentation timing, never read by the simulation

/// Turns the timing on or off.
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

/// Whether the timing is on.
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Times from its creation to its drop, under `name`.
pub struct Scope(Option<(&'static str, Instant)>);

/// Starts timing `name` (nothing when the timing is off).
pub fn scope(name: &'static str) -> Scope {
    Scope(enabled().then(|| (name, Instant::now())))
}

impl Drop for Scope {
    fn drop(&mut self) {
        if let Some((name, t)) = self.0.take() {
            let ns = t.elapsed().as_nanos() as u64;
            let mut totals = TOTALS.lock().unwrap_or_else(|e| e.into_inner());
            match totals.iter_mut().find(|e| e.0 == name) {
                Some(e) => {
                    e.1 += ns;
                    e.2 += 1;
                }
                None => totals.push((name, ns, 1)),
            }
        }
    }
}

/// The totals so far as one line, `name ms/call (calls)` for each phase, and the totals cleared.
pub fn take_report() -> String {
    let mut totals = TOTALS.lock().unwrap_or_else(|e| e.into_inner());
    let line = totals
        .iter()
        .map(|&(n, ns, c)| format!("{n} {:.2}ms x{c}", ns as f64 / 1e6 / c.max(1) as f64))
        .collect::<Vec<_>>()
        .join(" | ");
    for e in totals.iter_mut() {
        e.1 = 0;
        e.2 = 0;
    }
    line
}
