//! Vref beim Aufsetzen — gemessen, wo das Flugzeug sie hergibt, sonst
//! aus dem Landegewicht gerechnet, und nur mit Urteil, wo die Rechnung
//! belegt ist.
//!
//! # Warum es dieses Modul gibt
//!
//! Bis 2.0.5 nahm der Client für jedes Muster **einen festen Wert** an
//! (`typical_vref_kt`, A380 = 145 kt), unabhängig vom Gewicht. Gemessen am
//! 06.10.2026: 94 % aller Vref-Abweichungen kamen aus diesem Pauschalwert.
//! Eine A380 mit 348 t (AIB 427) bekam „−20 kt“ in Rot, obwohl sie bei ihrem
//! Gewicht passend schnell aufsetzte. Thomas: „nichts annehmen, was wir nicht
//! können“.
//!
//! # Rangfolge
//!
//! 1. **Gemessen**: Vref (oder Airbus-VLS der Landestellung) aus dem
//!    Flugzeug — PMDG-FMC, iniBuilds, FBW, FSS E-Jets, Zibo. Zählt nur, wenn
//!    sie über 50 kt liegt und höchstens 25 kt von der Formel abweicht (ein
//!    kaputter Wert soll nicht als Messung durchgehen). Hat das Muster keine
//!    Formel (unbekannt oder ausgeschlossen, z. B. die 737-800), gilt nur die
//!    Untergrenze — sonst verlöre gerade die PMDG-737 ihre echte FMC-Vref.
//! 2. **Kalibriert**: eigener Bezugswert aus euren Messungen, für Muster, bei
//!    denen der FAA-Eintrag durchfällt.
//! 3. **FAA bestätigt**: Formel unten, an echten Messungen geprüft.
//! 4. **FAA ungeprüft**: Wert ohne Urteil (die Anzeige färbt ihn nicht).
//! 5. Sonst keine Vref.
//!
//! Die Überziehgeschwindigkeit aus dem Flugmodell (`DESIGN SPEED VS0`) wird
//! ab dieser Fassung je Landung mitgespeichert, geht aber erst in die
//! Rangfolge ein, wenn sie je Add-on an Messungen bestätigt ist.
//!
//! # Die Formel
//!
//! Die Vref ist ein fester Vielfacher der Überziehgeschwindigkeit, und die
//! wächst mit der Wurzel aus dem Gewicht:
//!
//! `Vref = V_bezug × √(Landegewicht ÷ Bezugsgewicht)`
//!
//! Bezug ist die FAA Aircraft Characteristics Database (Stand Oktober 2024):
//! `Approach_Speed_knot` beim höchsten Landegewicht `MALW_lb`.
//!
//! # Wann ein Muster als bestätigt gilt (Thomas, 06.10.2026)
//!
//! Mindestens 5 Landungen von mindestens 2 Piloten mit gemessener Vref; die
//! Formel liegt im Mittel höchstens 3 kt daneben, ohne Schieflage, und
//! 9 von 10 Landungen liegen innerhalb von 5 kt. Das Toleranzband wird um den
//! gemessenen Fehler (90-%-Wert, aufgerundet) breiter.
//!
//! # Nicht übernommene FAA-Zeilen
//!
//! Ausgeschlossen, wenn das ICAO-Kürzel mehrere Flugzeuge deckt oder das
//! FAA-Landegewicht mehr als 5 % vom höchsten Landegewicht der GSG-Flotte
//! (`phpvmsaw_icao_weights.mlw`) abweicht — dann gehört die FAA-Zahl zu
//! einem anderen Flugzeug als dem, das geflogen wird. Stand 06.10.2026:
//!
//! | Muster | Grund |
//! |---|---|
//! | B462 | FAA-Landegewicht 3674 kg, Flotte 36878 kg (−90 %) |
//! | B737 | FAA-Landegewicht 66043 kg, Flotte 58060 kg (+14 %) |
//! | B738 | an Messungen durchgefallen: 33 Landungen, 4 Piloten, Schieflage +3,3 kt (Klappen 30/40 gemischt), Kalibrierung 90 % ≤ 6,4 kt |
//! | B739 | FAA-Landegewicht 32386 kg, Flotte 71350 kg (−55 %) |
//! | B752 | FAA-Landegewicht 89811 kg, Flotte 95100 kg (−6 %) |
//! | B762 | FAA-Landegewicht 117934 kg, Flotte 129273 kg (−9 %) |
//! | B77L | Kürzel steht für 777F und 777-200LR |
//! | DA40 | FAA-Landegewicht 1092 kg, Flotte 1999 kg (−45 %) |
//! | MU2 | FAA-Landegewicht 5001 kg, Flotte 4240 kg (+18 %) |
//! | P28R | FAA-Landegewicht 1315 kg, Flotte 1247 kg (+5 %) |
//!
//! Die Tabelle kommt seit 3.0 aus dem Laufzeit-Paket (`tabellen/vref.json`,
//! P-3.54) und ändert sich ohne Release; der monatliche Prüfbericht auf live
//! schlägt Änderungen vor.

/// Wie belastbar der Bezugswert eines Musters ist.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Status {
    /// An Messungen geprüft; `fehler_kt` verbreitert das Toleranzband.
    Bestaetigt { fehler_kt: f32 },
    /// Bezugswert aus eigenen Messungen statt FAA.
    Kalibriert { fehler_kt: f32 },
    /// Nur FAA, noch nicht an Messungen geprüft — Wert ohne Urteil.
    Ungeprueft,
}

/// Vref beim Aufsetzen und wie weit man ihr trauen kann.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VrefErgebnis {
    pub vref_kt: f32,
    /// `pmdg`, `fbw`, `fmc`, `kalibriert`, `faa`, `faa_ungeprueft`.
    pub quelle: &'static str,
    /// Verbreiterung des Toleranzbands in kt. `None` = kein Urteil (Wert
    /// grau zeigen): ungeprüfte Formel oder Klappen nicht in Landestellung.
    pub toleranz_kt: Option<f32>,
    /// Was die Formel gesagt hätte — bei einer Messung der Vergleichswert
    /// für den monatlichen Prüfbericht (so braucht der Server keine eigene
    /// Tabelle).
    pub formel_kt: Option<f32>,
}

/// Untergrenze für eine gemessene Vref — darunter steht im Flugzeug noch
/// nichts drin (PMDG/Zibo melden 0, bis der Pilot die Vref wählt).
const MESSWERT_MIN_KT: f32 = 50.0;
/// Höchstabstand einer Messung zur Formel, damit sie als Messung zählt.
const MESSWERT_MAX_ABSTAND_KT: f32 = 25.0;

/// Vref aus Bezugstabelle und Landegewicht, ohne Messung.
pub fn vref_aus_gewicht(muster: Option<&str>, gewicht_kg: Option<f64>) -> Option<(f32, Status)> {
    let muster = muster?.trim().to_ascii_uppercase();
    let gewicht = gewicht_kg.filter(|w| *w > 0.0)?;
    let (_, v, w0, status) = tabelle().iter().find(|(code, ..)| *code == muster)?;
    Some(((*v * (gewicht / *w0).sqrt()) as f32, *status))
}

/// Liegen die Klappen in einer der beiden letzten Stufen (Boeing 30/40,
/// Airbus CONF 3/FULL)? `flap_num_positions` zählt die Rasten ohne UP, der
/// höchste Index ist also gleich der Anzahl. `None`, wenn der Sim es nicht
/// meldet.
pub fn landeklappen(index: Option<u8>, anzahl: Option<u8>) -> Option<bool> {
    match (index, anzahl) {
        (Some(i), Some(n)) if n >= 2 => Some(i + 1 >= n),
        _ => None,
    }
}

/// Vref nach der Rangfolge oben.
///
/// `gemessen`: Wert aus dem Flugzeug und seine Quelle (`pmdg`/`fbw`/`fmc`).
/// `klappen_in_landestellung`: `Some(false)` nimmt das Urteil weg, `None`
/// (unbekannt) lässt es stehen.
pub fn vref_bestimmen(
    muster: Option<&str>,
    gewicht_kg: Option<f64>,
    gemessen: Option<(f32, &'static str)>,
    klappen_in_landestellung: Option<bool>,
) -> Option<VrefErgebnis> {
    let formel = vref_aus_gewicht(muster, gewicht_kg);
    let messung = gemessen.filter(|(v, _)| {
        *v > MESSWERT_MIN_KT && formel.is_none_or(|(f, _)| (v - f).abs() <= MESSWERT_MAX_ABSTAND_KT)
    });
    let mut ergebnis = match (messung, formel) {
        (Some((v, quelle)), f) => VrefErgebnis {
            vref_kt: v,
            quelle,
            toleranz_kt: Some(0.0),
            formel_kt: f.map(|(f, _)| f),
        },
        (None, Some((v, Status::Bestaetigt { fehler_kt }))) => VrefErgebnis {
            vref_kt: v,
            quelle: "faa",
            toleranz_kt: Some(fehler_kt),
            formel_kt: Some(v),
        },
        (None, Some((v, Status::Kalibriert { fehler_kt }))) => VrefErgebnis {
            vref_kt: v,
            quelle: "kalibriert",
            toleranz_kt: Some(fehler_kt),
            formel_kt: Some(v),
        },
        (None, Some((v, Status::Ungeprueft))) => VrefErgebnis {
            vref_kt: v,
            quelle: "faa_ungeprueft",
            toleranz_kt: None,
            formel_kt: Some(v),
        },
        (None, None) => return None,
    };
    if klappen_in_landestellung == Some(false) {
        ergebnis.toleranz_kt = None;
    }
    Some(ergebnis)
}

/// ICAO → (Bezugsgeschwindigkeit kt, Bezugsgewicht kg, Status).
///
/// FAA Aircraft Characteristics Database, Oktober 2024, für alle Muster der
/// GSG-Flotte (`phpvmsaircraft.icao`, 06.10.2026) mit beiden Zahlen und ohne
/// Ausschlussgrund. Gewicht = `MALW_lb` × 0,45359237, gerundet.
/// Messungen: gemessene Vref aus allen Live-Landungen, Stand je Zeile in `notiz`.
/// Eine Tabellenzeile.
pub type Zeile = (&'static str, f64, f64, Status);

/// Eingebauter Stand = Datei im Paketordner (P-3.54, eine Quelle).
pub const EINGEBAUT: &str = include_str!("../../../../../bundle/tabellen/vref.json");

/// Woher die Tabelle kommt: Der Client meldet beim Start eine Quelle an, die
/// aus seinem einen Paketstand liest (P-3.02); ohne Anmeldung (Tests, Werkzeuge)
/// gilt der eingebaute Stand.
static QUELLE: std::sync::OnceLock<fn() -> &'static [Zeile]> = std::sync::OnceLock::new();

fn tabelle() -> &'static [Zeile] {
    match QUELLE.get() {
        Some(quelle) => quelle(),
        None => {
            static EIGEN: std::sync::OnceLock<&'static [Zeile]> = std::sync::OnceLock::new();
            EIGEN.get_or_init(|| lesen(EINGEBAUT).expect("eingebaute Tabelle vref.json"))
        }
    }
}

/// Meldet die Quelle an (einmal je Lauf). `false`, wenn schon eine gilt.
pub fn quelle_setzen(quelle: fn() -> &'static [Zeile]) -> bool {
    QUELLE.set(quelle).is_ok()
}

/// Prueft `tabellen/vref.json` wie [`lesen`], ohne etwas dauerhaft abzulegen.
pub fn pruefen(json: &str) -> Result<(), String> {
    datei_lesen(json).map(|_| ())
}

/// Liest `tabellen/vref.json` (fail-closed). Das Ergebnis lebt bis
/// Programmende (einmal je Lauf).
pub fn lesen(json: &str) -> Result<&'static [Zeile], String> {
    fn s(x: String) -> &'static str {
        Box::leak(x.into_boxed_str())
    }
    let zeilen: Vec<Zeile> = datei_lesen(json)?
        .muster
        .into_iter()
        .map(|m| {
            let status = match m.status {
                StatusDatei::Bestaetigt { fehler_kt } => Status::Bestaetigt { fehler_kt },
                StatusDatei::Kalibriert { fehler_kt } => Status::Kalibriert { fehler_kt },
                StatusDatei::Ungeprueft => Status::Ungeprueft,
            };
            (s(m.icao), m.vref_kt, m.gewicht_kg, status)
        })
        .collect();
    Ok(Box::leak(zeilen.into()))
}

// Dateiform von `tabellen/vref.json`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Datei {
    format: u32,
    #[serde(default)]
    #[allow(dead_code)]
    notiz: Vec<String>,
    muster: Vec<MusterDatei>,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct MusterDatei {
    icao: String,
    vref_kt: f64,
    gewicht_kg: f64,
    status: StatusDatei,
    #[serde(default)]
    #[allow(dead_code)]
    notiz: Vec<String>,
}
#[derive(serde::Deserialize)]
#[serde(tag = "art", deny_unknown_fields)]
enum StatusDatei {
    Bestaetigt { fehler_kt: f32 },
    Kalibriert { fehler_kt: f32 },
    Ungeprueft,
}

/// Liest und prueft: ein Eintrag je Muster, Kennung in Grossbuchstaben,
/// Vref und Bezugsgewicht > 0, Fehlerband >= 0.
fn datei_lesen(json: &str) -> Result<Datei, String> {
    let d: Datei = serde_json::from_str(json).map_err(|e| format!("tabellen/vref.json: {e}"))?;
    if d.format != 1 {
        return Err(format!("tabellen/vref.json: Format {} unbekannt", d.format));
    }
    let mut gesehen = std::collections::HashSet::new();
    for m in &d.muster {
        if m.icao.is_empty() || m.icao != m.icao.trim().to_ascii_uppercase() || !gesehen.insert(m.icao.as_str()) {
            return Err(format!("tabellen/vref.json: Kennung {:?} ungueltig oder doppelt", m.icao));
        }
        let fehler = match m.status {
            StatusDatei::Bestaetigt { fehler_kt } | StatusDatei::Kalibriert { fehler_kt } => fehler_kt,
            StatusDatei::Ungeprueft => 0.0,
        };
        let plausibel = m.vref_kt.is_finite()
            && m.vref_kt > 0.0
            && m.gewicht_kg.is_finite()
            && m.gewicht_kg > 0.0
            && fehler.is_finite()
            && fehler >= 0.0;
        if !plausibel {
            return Err(format!("tabellen/vref.json: {} Werte unplausibel", m.icao));
        }
    }
    Ok(d)
}

#[cfg(test)]
mod tests {
    /// Die Tabelle im Paket ist genau die Konstante `TABELLE` aus 2.1.24
    /// (Etappe 1b): Abdruck (FNV-1a) der Debug-Ausgabe, vor dem Entfernen
    /// gegen sie verglichen. Bewusste Aenderung: Abdruck mit Begruendung
    /// nachziehen.
    #[test]
    fn tabelle_wie_2_1_24() {
        let text = format!("{:?}", super::lesen(super::EINGEBAUT).unwrap());
        let mut h: u64 = 0xcbf29ce484222325;
        for b in text.bytes() {
            h = (h ^ b as u64).wrapping_mul(0x100000001b3);
        }
        // 04.12.2026: Zeile E175 (zweite Schreibweise zu E75L) ergänzt.
        // 06.12.2026: Zeile 35A (zweite Schreibweise zu LJ35) ergänzt.
        // 01.01.2027: Monatsprüfung — A388 bestätigt, A359/A35K/A339 kalibriert.
        assert_eq!((h, text.len()), (1608937600430850658, 3105));
    }

    #[test]
    fn regelverstoss_ist_ein_lesefehler() {
        let gut: serde_json::Value = serde_json::from_str(super::EINGEBAUT).unwrap();
        assert!(super::pruefen(&gut.to_string()).is_ok());
        let mut doppelt = gut.clone();
        let erste = doppelt["muster"][0].clone();
        doppelt["muster"].as_array_mut().unwrap().push(erste);
        assert!(super::pruefen(&doppelt.to_string()).is_err());
        let mut null = gut.clone();
        null["muster"][0]["vref_kt"] = 0.0.into();
        assert!(super::pruefen(&null.to_string()).is_err());
        let mut fremd = gut;
        fremd["muster"][0]["extra"] = 1.into();
        assert!(super::pruefen(&fremd.to_string()).is_err());
    }


    use super::*;

    #[test]
    fn a380_mit_348_t_rechnet_aus_dem_gewicht_statt_pauschal() {
        // AIB 427, 06.10.2026: 125 kt bei 348 525 kg. Pauschal hiess das
        // −20 kt; mit Gewicht sind es rund −5 kt. Seit 01.01.2027 an 38
        // Messungen bestätigt, also mit Urteil.
        let e = vref_bestimmen(Some("A388"), Some(348_525.0), None, Some(true)).unwrap();
        assert!((e.vref_kt - 129.8).abs() < 0.2, "{}", e.vref_kt);
        assert_eq!((e.quelle, e.toleranz_kt), ("faa", Some(1.0)));
    }

    #[test]
    fn glex_rechnet_aus_der_faa_zeile_ohne_urteil() {
        // Health-Report 28.11.2026: 9/9 Landungen ohne Vref-Abweichung.
        // FAA: 131 kt bei MALW 78 600 lb (35 652 kg); GSG-Landung 26,5 t.
        let e = vref_bestimmen(Some("GLEX"), Some(26_500.0), None, Some(true)).unwrap();
        assert!((e.vref_kt - 112.9).abs() < 0.2, "{}", e.vref_kt);
        assert_eq!((e.quelle, e.toleranz_kt), ("faa_ungeprueft", None));
    }

    #[test]
    fn e175_aus_dem_simulator_rechnet_wie_e75l() {
        // Health-Report 04.12.2026: E75L 8/8 Landungen ohne Vref-Abweichung.
        // Die FSS E-Jets melden als ATC-Modell nur „E175“ (Landung
        // ByOZDNmxEpvlO96k, 03.12.2026: landing_vref_muster E175, Quelle
        // „unknown“, Landegewicht 33 508 kg). FAA E75L: 126 kt bei 34 000 kg.
        let e175 = vref_bestimmen(Some("E175"), Some(33_507.65), None, Some(true)).unwrap();
        let e75l = vref_bestimmen(Some("E75L"), Some(33_507.65), None, Some(true)).unwrap();
        assert!((e175.vref_kt - 125.1).abs() < 0.1, "{}", e175.vref_kt);
        assert_eq!(e175.vref_kt, e75l.vref_kt);
        assert_eq!((e175.quelle, e175.toleranz_kt), ("faa_ungeprueft", None));
    }

    #[test]
    fn lj35_aus_dem_simulator_rechnet_wie_lj35() {
        // Health-Report 06.12.2026: LJ35 (MSFS) 5/5 Landungen ohne Vref-
        // Abweichung. Das Add-on meldet als ATC-Modell nur „35A“ (Landung
        // 05.12.2026 19:29, landing_vref_muster 35A, Quelle „unknown“,
        // Landegewicht 5 604 kg). FAA LJ35: 128 kt bei 6 486 kg.
        let a = vref_bestimmen(Some("35A"), Some(5_604.42), None, Some(true)).unwrap();
        let l = vref_bestimmen(Some("LJ35"), Some(5_604.42), None, Some(true)).unwrap();
        assert!(a.vref_kt > 100.0 && a.vref_kt < 128.0, "{}", a.vref_kt);
        assert_eq!(a.vref_kt, l.vref_kt);
        assert_eq!((a.quelle, a.toleranz_kt), ("faa_ungeprueft", None));
    }

    #[test]
    fn bestaetigtes_muster_bekommt_urteil_mit_breiterem_band() {
        // 777-300ER, PMDG-Messung 245 t → FMC 148 kt. Monatsprüfung
        // 01.01.2027: Ausreißer nur bei im Reiseflug gewählter Vref.
        let e = vref_bestimmen(Some("B77W"), Some(245_000.0), None, None).unwrap();
        assert!((e.vref_kt - 147.1).abs() < 0.2, "{}", e.vref_kt);
        assert_eq!((e.quelle, e.toleranz_kt), ("faa", Some(2.0)));
    }

    #[test]
    fn echte_messungen_liegen_im_band_ihres_musters() {
        // Live-Landungen bis 01.01.2027 mit Vref aus dem Flugzeug:
        // Ohne die Messung muss die Tabelle denselben Wert im Band treffen.
        for (muster, gewicht, gemessen, quelle, band) in [
            ("B77W", 217_804.0, 140.0, "faa", 2.0),
            ("B77W", 230_068.0, 143.0, "faa", 2.0),
            ("A388", 370_960.7, 133.99, "faa", 1.0),
            ("A388", 341_089.1, 129.36, "faa", 1.0),
            ("A359", 193_972.4, 132.27, "kalibriert", 1.0),
            ("A359", 188_755.8, 131.07, "kalibriert", 1.0),
            ("A35K", 190_132.6, 129.76, "kalibriert", 1.0),
            ("A35K", 230_288.0, 142.18, "kalibriert", 1.0),
            ("A339", 171_686.3, 138.09, "kalibriert", 3.0),
            ("A339", 171_910.2, 138.11, "kalibriert", 3.0),
        ] {
            let e = vref_bestimmen(Some(muster), Some(gewicht), None, Some(true)).unwrap();
            assert_eq!((e.quelle, e.toleranz_kt), (quelle, Some(band)), "{muster}");
            assert!((e.vref_kt - gemessen).abs() <= band, "{muster} {gewicht}: {}", e.vref_kt);
        }
    }

    #[test]
    fn messung_geht_vor_und_hat_kein_zusatzband() {
        let e = vref_bestimmen(
            Some("A388"),
            Some(348_525.0),
            Some((131.0, "fmc")),
            Some(true),
        )
        .unwrap();
        assert_eq!(
            (e.vref_kt, e.quelle, e.toleranz_kt),
            (131.0, "fmc", Some(0.0))
        );
        // Die Formel reist für den Prüfbericht mit.
        assert!((e.formel_kt.unwrap() - 129.8).abs() < 0.2);
    }

    #[test]
    fn kaputte_messung_zaehlt_nicht() {
        // 0 = noch nicht eingegeben; 80 kt bei einer A380 = 50 kt neben der Formel.
        for falsch in [0.0, 80.0] {
            let e =
                vref_bestimmen(Some("A388"), Some(348_525.0), Some((falsch, "fmc")), None).unwrap();
            assert_eq!(e.quelle, "faa", "{falsch}");
        }
        // Ohne Formel gilt nur die Untergrenze.
        let e = vref_bestimmen(Some("ZZZZ"), Some(1.0), Some((132.0, "pmdg")), None).unwrap();
        assert_eq!(e.quelle, "pmdg");
        assert_eq!(
            vref_bestimmen(Some("ZZZZ"), Some(1.0), Some((0.0, "pmdg")), None),
            None
        );
    }

    #[test]
    fn ausgeschlossene_und_unbekannte_muster_haben_keine_vref() {
        for m in ["B738", "B77L", "B737", "B739", "ZZZZ"] {
            assert_eq!(
                vref_bestimmen(Some(m), Some(60_000.0), None, None),
                None,
                "{m}"
            );
        }
        assert_eq!(vref_bestimmen(None, Some(60_000.0), None, None), None);
        assert_eq!(vref_bestimmen(Some("A320"), None, None, None), None);
    }

    #[test]
    fn ohne_landeklappen_kein_urteil() {
        let e = vref_bestimmen(
            Some("B77W"),
            Some(245_000.0),
            Some((148.0, "pmdg")),
            Some(false),
        )
        .unwrap();
        assert_eq!((e.vref_kt, e.toleranz_kt), (148.0, None));
    }

    #[test]
    fn landeklappen_sind_die_letzten_beiden_stufen() {
        // 737: 8 Rasten ohne UP → 30 = 7, 40 = 8. Airbus: 4 → CONF 3 = 3, FULL = 4.
        assert_eq!(landeklappen(Some(7), Some(8)), Some(true));
        assert_eq!(landeklappen(Some(8), Some(8)), Some(true));
        assert_eq!(landeklappen(Some(6), Some(8)), Some(false));
        assert_eq!(landeklappen(Some(3), Some(4)), Some(true));
        assert_eq!(landeklappen(Some(2), Some(4)), Some(false));
        assert_eq!(landeklappen(None, Some(4)), None);
        assert_eq!(landeklappen(Some(1), Some(1)), None);
    }

    #[test]
    fn tabelle_hat_jedes_muster_nur_einmal_und_plausible_werte() {
        let mut gesehen = std::collections::HashSet::new();
        for (m, v, w, _) in tabelle() {
            assert!(gesehen.insert(*m), "doppelt: {m}");
            assert!((50.0..=200.0).contains(v), "{m}: {v}");
            assert!(*w > 500.0, "{m}: {w}");
        }
    }
}
