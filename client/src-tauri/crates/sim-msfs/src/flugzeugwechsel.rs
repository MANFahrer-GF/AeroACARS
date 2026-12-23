//! Wann der `aircraft.cfg`-Pfad neu abzufragen ist.
//!
//! Bis 3.3.10 fragte der Adapter nur beim Verbinden und bei `SimStart`.
//! Wechselt das Flugzeug erst danach, blieb der Ordner des vorigen stehen:
//! vier Fluege „Airbus A330-900neo Condor“ liefen bis zur Landung mit einem
//! Fenix- bzw. CJ4-Ordner und wurden darum nicht erkannt (23.12.2026).

use std::time::{Duration, Instant};

/// Zweite Abfrage nach dem Titelwechsel, falls der Simulator auf die erste
/// noch mit dem vorigen Flugzeug geantwortet hat.
const NACHFRAGE: Duration = Duration::from_secs(10);

#[derive(Debug, Default)]
pub struct TitelWaechter {
    titel: Option<String>,
    nachfrage: Option<Instant>,
}

/// Was der Adapter jetzt tun soll.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Schritt {
    Nichts,
    /// Neuer Titel: alten Pfad verwerfen und neu abfragen.
    Gewechselt,
    /// Noch einmal abfragen, den Pfad behalten.
    Nachfragen,
}

impl TitelWaechter {
    /// Je Snapshot mit dem gemeldeten Titel aufrufen.
    pub fn melden(&mut self, titel: Option<&str>, jetzt: Instant) -> Schritt {
        if let Some(t) = titel.map(str::trim).filter(|t| !t.is_empty()) {
            let vorher = self.titel.replace(t.to_string());
            if vorher.is_some_and(|v| v != t) {
                self.nachfrage = Some(jetzt + NACHFRAGE);
                return Schritt::Gewechselt;
            }
        }
        if self.nachfrage.is_some_and(|n| jetzt >= n) {
            self.nachfrage = None;
            return Schritt::Nachfragen;
        }
        Schritt::Nichts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titelwechsel_fragt_zweimal_neu() {
        let t0 = Instant::now();
        let s = |n| t0 + Duration::from_secs(n);
        let mut w = TitelWaechter::default();
        assert_eq!(w.melden(Some("FenixA321 CFM SL"), t0), Schritt::Nichts, "erster Titel: beim Verbinden schon gefragt");
        assert_eq!(w.melden(Some("FenixA321 CFM SL"), s(60)), Schritt::Nichts);
        assert_eq!(w.melden(None, s(61)), Schritt::Nichts, "Ladebildschirm ist kein Wechsel");
        assert_eq!(w.melden(Some("Airbus A330-900neo Condor"), s(62)), Schritt::Gewechselt);
        assert_eq!(w.melden(Some("Airbus A330-900neo Condor"), s(63)), Schritt::Nichts);
        assert_eq!(w.melden(Some("Airbus A330-900neo Condor"), s(72)), Schritt::Nachfragen);
        assert_eq!(w.melden(Some("Airbus A330-900neo Condor"), s(200)), Schritt::Nichts);
    }
}
