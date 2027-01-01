//! Die Regeln, die mit der Generation ausgeliefert werden.
//!
//! Eine Regel braucht einen Beleg (Messung, Herstellerdatei, HubHop) im
//! Kommentar und einen Test in `tests/modul.rs`.

use sim_core::apu_laeuft;

use crate::bau::*;
use crate::dash8::DASH8;
use crate::dc10::DC10;

pub static ALLE: &[Regel] = &[
    INIBUILDS_APU,
    A220_APU,
    FENIX_STANDARD,
    FESTES_FAHRWERK,
    AVIONIK,
    PITOT_XPLANE,
    PITOT_A330,
    PITOT_MD11,
    ENTEISUNG_FSS,
    B787_SENKRECHT,
    PMDG737_KLAPPEN,
    DASH8,
    DC10,
];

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

/// Fenix: `S_FCU_EFIS1_BARO_STD` ist der Knopf, nicht die Anzeige; in 15 von 64
/// Fluegen stand sie im Reiseflug falsch. Der Druck ist eindeutig (65 Fluege,
/// Dezember 2026): Standard ist 1013,25, von Hand sind es ganze hPa oder
/// Hundertstel inHg (29,92 = 1013,19). Am Boden steht 1013,25 auch nach dem
/// Laden und ohne Strom: unbekannt.
const FENIX_STANDARD: Regel = Regel {
    name: "Fenix Standardhoehe",
    passt: |e| e.flugzeug.profil.starts_with("fenix_"),
    quellen: Vec::new,
    braucht: &["qnh_hpa", "on_ground"],
    anzeigen: keine_anzeigen,
    rechnen: |t| {
        let Some(druck) = t.feld_z("qnh_hpa") else { return };
        let standard = (druck - 1013.25).abs() < 0.03;
        let am_boden = t.feld_an("on_ground") != Some(false);
        t.setze("baro_std", (!(standard && am_boden)).then_some(standard));
    },
};

/// Schalterfeld, das dieses Muster nie oder erst spaet bedient: „aus“ gilt
/// erst, wenn es einmal „an“ war.
fn aus_erst_nach_an(t: &mut Takt, feld: &str) {
    let an = t.feld_an(feld);
    if !t.war_einmal(feld, an == Some(true)) && an == Some(false) {
        t.setze(feld, None::<bool>);
    }
}

/// Dauer, die eine selbsttaetige Heizung „an“ bleibt, wenn der Simulator sie
/// taktet.
const HALTEN_MS: i64 = 60_000;

/// Getaktete Heizung: „aus“ gilt erst nach einer Minute ohne „an“.
fn an_halten(t: &mut Takt, feld: &str) {
    let an = t.feld_an(feld);
    let war_an = t.war_einmal(feld, an == Some(true));
    let aus_seit = t.seit(feld, an == Some(false));
    if war_an && an == Some(false) && aus_seit < HALTEN_MS {
        t.setze(feld, Some(true));
    }
}

/// Festes Fahrwerk steht in `GEAR POSITION` auf 0, sobald der (wirkungslose)
/// Hebel oben ist: An-2 in 3 von 3, eine Skyhawk in 25 Fluegen, DA40 mitten
/// am Boden von 1 auf 0. Die Anflugbewertung hielt das fuer eingefahren.
/// `IS GEAR RETRACTABLE` entscheidet; faehrt trotzdem etwas (Zwischenwerte),
/// bleibt es beim Messwert.
const FESTES_FAHRWERK: Regel = Regel {
    name: "Festes Fahrwerk",
    passt: |e| ist_msfs(e) && e.flugzeug.profil == "default",
    quellen: || vec![var("fahrwerk_einziehbar", "IS GEAR RETRACTABLE", "Bool")],
    braucht: &["gear_position"],
    anzeigen: keine_anzeigen,
    rechnen: |t| {
        let Some(stellung) = t.feld_z("gear_position") else { return };
        let faehrt = t.war_einmal("faehrt", (0.02..=0.98).contains(&stellung));
        if t.an("fahrwerk_einziehbar") == Some(false) && !faehrt {
            t.setze("gear_position", Some(1.0));
        }
    },
};

/// `AVIONICS MASTER SWITCH` steht hier den ganzen Flug auf 0: A330 24 von 25
/// Fluegen, BlueBird 757 27 von 27, FSS E-Jets 52 von 54, dazu A220, FBW A380
/// und A400M (alle Fluege bis 24.12.2026). Beim A346 nur in einem Teil der
/// Fluege. A32NX und A339 teilen das Profil des A380, melden aber richtig.
const AVIONIK: Regel = Regel {
    name: "Avionik",
    passt: |e| {
        ist_msfs(e)
            && (["ini_a330", "blue_bird757", "fss_ejet", "synaptic_a220", "aerosoft_a346"]
                .contains(&e.flugzeug.profil.as_str())
                || (e.flugzeug.profil == "fbw_a32nx" && pfad_hat(&e.flugzeug, "a380"))
                || titel_hat(&e.flugzeug, &["a400m"]))
    },
    quellen: Vec::new,
    braucht: &["avionics_master"],
    anzeigen: keine_anzeigen,
    rechnen: |t| aus_erst_nach_an(t, "avionics_master"),
};

/// Boeing 777 und Falcon 8X in X-Plane: Pitotheizung in 51 von 51 und 8 von 8
/// Fluegen durchgehend „aus“. Die 777 heizt selbsttaetig und hat keinen
/// Schalter; bei der Falcon kam die OFF-Lampe nie an.
const PITOT_XPLANE: Regel = Regel {
    name: "Pitotheizung",
    passt: |e| ist_xplane(e) && (titel_hat(&e.flugzeug, &["777"]) || titel_hat(&e.flugzeug, &["falcon 8x"])),
    quellen: Vec::new,
    braucht: &["pitot_heat"],
    anzeigen: keine_anzeigen,
    rechnen: |t| aus_erst_nach_an(t, "pitot_heat"),
};

/// iniBuilds A330: `PITOT HEAT` springt im Flug bis zu 2583-mal zwischen an und
/// aus (25 von 25 Fluegen). PROBE/WINDOW HEAT steht auf AUTO und heizt, sobald
/// ein Triebwerk laeuft, wie eingebaut bei A350 und Fenix.
const PITOT_A330: Regel = Regel {
    name: "A330 Pitotheizung",
    passt: |e| e.flugzeug.profil == "ini_a330",
    quellen: Vec::new,
    braucht: &["pitot_heat", "engines_running"],
    anzeigen: keine_anzeigen,
    rechnen: |t| {
        if t.feld_z("engines_running").is_some_and(|n| n > 0.0) {
            t.setze("pitot_heat", Some(true));
        }
    },
};

/// TFDi MD-11: `PITOT HEAT` taktet (20 von 20 Fluegen, bis 962 Wechsel; die
/// Pausen dauern meist 3 s, neun von zehn unter 8 s).
const PITOT_MD11: Regel = Regel {
    name: "MD-11 Pitotheizung",
    passt: |e| e.flugzeug.profil == "tfdi_md11",
    quellen: Vec::new,
    braucht: &["pitot_heat"],
    anzeigen: keine_anzeigen,
    rechnen: |t| an_halten(t, "pitot_heat"),
};

/// FSS E-Jets: `PITOT HEAT` laeuft im Gleichtakt mit der Fluegelenteisung, sagt
/// also nichts ueber die Pitotrohre. Die Eisautomatik taktet beide Enteisungen
/// (bis 299 Wechsel in einem Flug).
const ENTEISUNG_FSS: Regel = Regel {
    name: "E-Jet Enteisung",
    passt: |e| e.flugzeug.profil == "fss_ejet",
    quellen: Vec::new,
    braucht: &["wing_anti_ice", "engine_anti_ice"],
    anzeigen: keine_anzeigen,
    rechnen: |t| {
        t.setze("pitot_heat", None::<bool>);
        an_halten(t, "wing_anti_ice");
        an_halten(t, "engine_anti_ice");
    },
};

/// Boeing 787: `AP_VS_ACTIVE` bleibt nach dem Aufsetzen an, obwohl der
/// Autopilot aus ist (Flug vom 24.12.2026).
const B787_SENKRECHT: Regel = Regel {
    name: "787 Betriebsart am Boden",
    passt: |e| ist_msfs(e) && titel_hat(&e.flugzeug, &["787-"]),
    quellen: Vec::new,
    braucht: &["fma_vertical_mode", "autopilot_master", "on_ground"],
    anzeigen: keine_anzeigen,
    rechnen: |t| {
        let vs = t.feld("fma_vertical_mode").and_then(|v| v.as_str()) == Some("V/S");
        if vs && t.feld_an("on_ground") == Some(true) && t.feld_an("autopilot_master") == Some(false) {
            t.setze("fma_vertical_mode", None::<String>);
        }
    },
};

/// PMDG 737: `FLAPS HANDLE INDEX` springt bei einem Piloten auf 8 (= 40),
/// obwohl die Klappen auf 1 bis 25 stehen, in 3 von 3 Fluegen, bis 9 Minuten
/// lang. Der Klappenzeiger aus dem SDK stimmt; bei den fuenf anderen Piloten
/// deckt er sich in Ruhe immer mit der Stufe und folgt ihr in hoechstens 3 s
/// (28 Fluege, Dezember 2026). Ohne SDK-Daten bleibt die gemeldete Stufe.
const PMDG737_KLAPPEN: Regel = Regel {
    name: "PMDG 737 Klappenstufe",
    passt: |e| e.flugzeug.profil == "pmdg737",
    quellen: Vec::new,
    braucht: &["pmdg.flap_handle_label"],
    anzeigen: keine_anzeigen,
    rechnen: |t| {
        const STUFEN: [&str; 9] = ["UP", "1", "2", "5", "10", "15", "25", "30", "40"];
        let zeiger = t.feld("pmdg.flap_handle_label").and_then(|v| v.as_str());
        let Some(stufe) = zeiger.and_then(|z| STUFEN.iter().position(|s| *s == z)) else { return };
        t.setze("flap_handle_index", Some(stufe as u64));
        t.setze("flaps_position", Some(stufe as f64 / 8.0));
    },
};
