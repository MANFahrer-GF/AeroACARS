//! Die Regeln, die mit der Generation ausgeliefert werden.
//!
//! Eine Regel braucht einen Beleg (Messung, Herstellerdatei, HubHop) im
//! Kommentar und einen Test in `tests/modul.rs`.

use sim_core::apu_laeuft;

use crate::bau::*;

pub static ALLE: &[Regel] = &[INIBUILDS_APU, A220_APU, PMDG737_RAUCHZEICHEN];

/// Dauer, die ein Wert halten bzw. fehlen darf, bevor er etwas belegt.
const WARTEN_MS: i64 = 15_000;

/// iniBuilds: `APU PCT RPM` steht dauernd auf 100 (alle 128 Fluege mit
/// eingeschalteter APU, 02.-23.12.2026), „laeuft“ gilt dort also schon beim
/// Einschalten. `INI_APU_N1` ist die Drehzahl aus HubHop, an echten Fluegen
/// noch nicht gesehen: Bewegt sie sich, gilt sie; bleibt sie nach dem
/// Einschalten 15 s auf 0, gibt es sie in diesem Muster nicht, und es bleibt
/// bei der eingebauten Logik.
const INIBUILDS_APU: Regel = Regel {
    name: "iniBuilds APU",
    passt: |e| ["ini_a330", "ini_a340", "ini_a350", "ini_a380"].contains(&e.flugzeug.profil.as_str()),
    quellen: || vec![lvar("L:INI_APU_N1")],
    braucht: &["apu_switch"],
    anzeigen: keine_anzeigen,
    rechnen: |t| {
        let n1 = t.nach_einmal_an("L:INI_APU_N1").filter(|v| (0.0..=120.0).contains(v)).map(|v| v as f32);
        if t.feld_an("apu_switch") != Some(true) {
            t.seit("an", false);
            return;
        }
        let lief = t.war_einmal("lief", n1.is_some_and(|n| n >= 95.0));
        let lange_still = n1.is_none() && t.seit("an", true) >= WARTEN_MS;
        if !t.war_einmal("rueckfall", lange_still) || lief {
            t.setze("apu_pct_rpm", n1);
            t.setze("apu_running", apu_laeuft(Some(true), n1));
        } else {
            // Die eingebaute Logik hat „laeuft“ schon gemeldet: START kam
            // spaet. Bis die Drehzahl oben ist, kein „aus“ dazwischen.
            t.setze_wenn("apu_pct_rpm", n1);
        }
    },
};

/// Synaptic A220: `APU PCT RPM` steht auf 0; `A22X APU RPM` bewegt sich, ihre
/// Skala ist nicht dokumentiert. Als Prozent gilt sie erst, wenn sie 15 s bei
/// 95–110 stand und nie darueber lag (eine Drehzahl in 1/min liefe durch).
const A220_APU: Regel = Regel {
    name: "A220 APU",
    passt: |e| e.flugzeug.profil == "synaptic_a220",
    quellen: || vec![lvar("L:A22X APU RPM")],
    braucht: &["apu_switch"],
    anzeigen: keine_anzeigen,
    rechnen: |t| {
        let Some(n) = t.z("L:A22X APU RPM") else { return };
        let andere_skala = t.war_einmal("ueber 110", n > 110.0);
        let steht = t.seit("steht", (95.0..=110.0).contains(&n)) >= WARTEN_MS;
        if t.war_einmal("prozent", steht) && !andere_skala {
            let n = Some(n as f32);
            let schalter = t.feld_an("apu_switch");
            t.setze("apu_pct_rpm", n);
            t.setze("apu_running", apu_laeuft(schalter, n));
        }
    },
};

/// PMDG 737: `COMM_NoSmokingSelector` stand in beiden Fluegen mit 3.3.10
/// durchgehend auf 0, waehrend der Anschnallschalter daneben lief. „Aus“ gilt
/// erst, wenn der Schalter in diesem Flugzeug einmal woanders stand.
const PMDG737_RAUCHZEICHEN: Regel = Regel {
    name: "PMDG 737 Rauchzeichen",
    passt: |e| e.flugzeug.profil == "pmdg737",
    quellen: Vec::new,
    braucht: &["no_smoking_sign"],
    anzeigen: keine_anzeigen,
    rechnen: |t| {
        let stand = t.feld_z("no_smoking_sign");
        if !t.war_einmal("bewegt", stand.is_some_and(|v| v != 0.0)) {
            t.setze::<u8>("no_smoking_sign", None);
        }
    },
};
