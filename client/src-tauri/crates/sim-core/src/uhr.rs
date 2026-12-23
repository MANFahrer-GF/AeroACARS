//! Zeitstempel fuer Code, der auch als WASM-Modul der Generation laeuft
//! (`regeln-wasm`): Dort gibt es keine Systemuhr, das Modul bekommt die Zeit
//! mit jedem Takt.

use chrono::{DateTime, Utc};

#[cfg(not(target_arch = "wasm32"))]
pub fn jetzt() -> DateTime<Utc> {
    Utc::now()
}

#[cfg(target_arch = "wasm32")]
static JETZT_MS: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

#[cfg(target_arch = "wasm32")]
pub fn stellen(ms: i64) {
    JETZT_MS.store(ms, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(target_arch = "wasm32")]
pub fn jetzt() -> DateTime<Utc> {
    DateTime::from_timestamp_millis(JETZT_MS.load(std::sync::atomic::Ordering::Relaxed)).unwrap_or_default()
}
