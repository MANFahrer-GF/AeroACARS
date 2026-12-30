//! Ruckelt der Simulator beim Aufsetzen? (Adrian, 30.12.2026, FLI 584)
//!
//! Bei MSFS heissen fehlende Bilder auch verzoegerte Eingaben: Das Flugzeug
//! ist nicht mehr steuerbar, die Landung sagt nichts ueber den Piloten.
//! Gemessen an 602 MSFS-Landungen: unter 5 Bildern/s setzte derselbe Pilot im
//! Median mit 478 fpm auf, zwischen 5 und 10 mit 287, darueber mit rund 200.
//! Deshalb: unter [`KEINE_NOTE_UNTER`] keine Note, darueber hoechstens ein
//! Hinweis. Die Grenzen stehen im Modul und sind ohne neuen Client aenderbar.

use serde::{Deserialize, Serialize};

use crate::aufsetz_messung::Probe;
use crate::SubScoreEntry;

/// Unter so vielen Bildern je Sekunde gibt es keine Note.
pub const KEINE_NOTE_UNTER: f32 = 5.0;
/// Unter so vielen Bildern je Sekunde bekommt die Note einen Hinweis.
pub const HINWEIS_UNTER: f32 = 10.0;
/// Ab dieser Dauer bekommt auch ein einzelner Haenger den Hinweis.
pub const HINWEIS_HAENGER_MS: i64 = 500;

/// Kennung in `reason` (keine Note) und `warning` (Hinweis).
pub const SIMULATOR_RUCKELT: &str = "simulator_ruckelt";

/// Teile, die der letzte Augenblick vor dem Aufsetzen bestimmt. Anflug und
/// Ausrollen bleiben bewertet.
const AUFSETZ_TEILE: [&str; 6] = ["landing_rate", "g_force", "bounces", "abfangen", "touchdown_point", "alignment"];

const FENSTER_MS: i64 = 3500;
/// Kuerzere Aufzeichnungen sagen nichts ueber den Takt.
const FENSTER_MIN_MS: i64 = 2000;
/// Groessere Luecken zwischen den Lesungen sind unsere eigenen (Bestand:
/// hoechstens 29 ms), nicht die des Simulators.
const LESELUECKE_MAX_MS: i64 = 200;
/// Ab dieser Dauer wird ein stehendes Bild auf Stillstand geprueft: Nach
/// einem Ruckler ist das Flugzeug weitergeflogen, nach einer Pause nicht.
const STILLSTAND_AB_MS: i64 = 200;
/// Hoechstens dieser Anteil der Zeit geflogen = Stillstand, zaehlt nicht mit.
const STILLSTAND_ANTEIL: f64 = 0.25;
const MIN_GS_KT: f32 = 30.0;

/// Takt der angekommenen Sim-Bilder in den letzten Sekunden vor dem Aufsetzen.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Bildtakt {
    pub bilder_pro_s: f32,
    /// Laengstes stehendes Bild, ohne Stillstaende.
    pub haenger_ms: i64,
}

/// Misst den Takt. `None` ohne Position, bei zu kurzer Aufzeichnung oder
/// ohne Fahrt und wenn die eigene Abtastung stockte. `samples` zeitlich sortiert.
pub fn messen(samples: &[Probe]) -> Option<Bildtakt> {
    let fenster: Vec<&Probe> = samples.iter().filter(|s| (-FENSTER_MS..=0).contains(&s.t_ms)).collect();
    let dauer = -fenster.first()?.t_ms;
    let lesungen = fenster.iter().map(|s| s.t_ms).chain([0]);
    if dauer < FENSTER_MIN_MS || lesungen.clone().zip(lesungen.skip(1)).any(|(a, b)| b - a > LESELUECKE_MAX_MS) {
        return None;
    }
    let mut bilder: Vec<&Probe> = Vec::new();
    for s in &fenster {
        if !s.groundspeed_kt.is_some_and(|g| g.is_finite() && g >= MIN_GS_KT) || s.lat.is_none() || s.lon.is_none() {
            return None;
        }
        if bilder.last().is_none_or(|b| (b.lat, b.lon, b.agl_ft, b.vs_fpm) != (s.lat, s.lon, s.agl_ft, s.vs_fpm)) {
            bilder.push(s);
        }
    }
    let mut stillstand = 0.0_f64;
    let mut haenger = -bilder.last()?.t_ms;
    for (a, b) in bilder.iter().zip(&bilder[1..]) {
        let dt = b.t_ms - a.t_ms;
        let geflogen = flugzeit_ms(a, b)?;
        if dt >= STILLSTAND_AB_MS && geflogen < dt as f64 * STILLSTAND_ANTEIL {
            stillstand += dt as f64 - geflogen;
        } else {
            haenger = haenger.max(dt);
        }
    }
    let rate = bilder.len() as f64 * 1000.0 / (dauer as f64 - stillstand).max(1.0);
    Some(Bildtakt { bilder_pro_s: ((rate * 10.0).round() / 10.0) as f32, haenger_ms: haenger })
}

/// Zeit, die der Weg von `a` nach `b` beim Tempo von `a` braucht.
fn flugzeit_ms(a: &Probe, b: &Probe) -> Option<f64> {
    let nord = (b.lat? - a.lat?) * 111_194.9;
    let ost = ((b.lon? - a.lon? + 540.0).rem_euclid(360.0) - 180.0) * 111_194.9 * a.lat?.to_radians().cos();
    Some(nord.hypot(ost) / (f64::from(a.groundspeed_kt?) * 0.514_444) * 1000.0)
}

/// Wendet die Regel auf die fertigen Teilnoten an. Ohne Sinkrate-Teilnote
/// gibt es keine Gesamtnote (`gewichtetes_mittel`).
pub fn anwenden(takt: Option<&Bildtakt>, subs: &mut [SubScoreEntry]) {
    let Some(t) = takt else { return };
    if t.bilder_pro_s < KEINE_NOTE_UNTER {
        for s in subs.iter_mut().filter(|s| !s.skipped && AUFSETZ_TEILE.contains(&s.key.as_str())) {
            let rate = crate::zahl_text(t.bilder_pro_s, 1);
            // Literal: `SkipGruende.test.ts` liest die Gruende aus dem Quelltext.
            *s = SubScoreEntry::skipped(&s.key, &s.label_key, "simulator_ruckelt")
                .mit_wert_text("landing.ruckler.wert", &[("rate", rate), ("haenger", t.haenger_ms.to_string())]);
        }
    } else if t.bilder_pro_s < HINWEIS_UNTER || t.haenger_ms >= HINWEIS_HAENGER_MS {
        if let Some(s) = subs.iter_mut().find(|s| s.key == "landing_rate" && !s.skipped) {
            s.warning = Some(SIMULATOR_RUCKELT.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{aggregate_master_score, compute_sub_scores, LandingScoringInput};

    /// 140 kt, Abtaster alle 20 ms, Bildwechsel zu den Zeiten `bilder`.
    /// `ort` macht aus der Bildzeit die Flugzeit.
    fn landung(bilder: &[i64], ort: impl Fn(i64) -> i64) -> Vec<Probe> {
        (-200..=0)
            .map(|k| {
                let t_ms = k * 20;
                let bild = bilder.iter().copied().filter(|b| *b <= t_ms).max().unwrap_or(-5000);
                let s = ort(bild) as f64 / 1000.0;
                Probe {
                    t_ms,
                    vs_fpm: -300.0,
                    agl_ft: (-s * 5.0) as f32,
                    lat: Some(50.0 + s * 140.0 * 0.514_444 / 111_194.9),
                    lon: Some(8.0),
                    groundspeed_kt: Some(140.0),
                    ..Default::default()
                }
            })
            .collect()
    }

    fn takt(ms: i64) -> Vec<i64> {
        (-5000 / ms..=0).map(|k| k * ms).collect()
    }

    fn eingabe(bildtakt: Option<Bildtakt>) -> LandingScoringInput {
        LandingScoringInput {
            vs_fpm: Some(-250.0),
            scored_g_load: Some(1.2),
            bounce_count: Some(0),
            approach_vs_stddev_fpm: Some(80.0),
            approach_bank_stddev_deg: Some(1.0),
            bildtakt,
            ..Default::default()
        }
    }

    #[test]
    fn misst_bilder_je_sekunde_und_haenger() {
        for (ms, soll) in [(40, 25.0), (100, 10.0), (240, 4.3)] {
            let m = messen(&landung(&takt(ms), |t| t)).unwrap();
            assert!((m.bilder_pro_s - soll).abs() < 0.8, "{ms}: {m:?}");
            assert!((m.haenger_ms - ms).abs() <= 20, "{ms}: {m:?}");
        }
    }

    /// Ein Haenger, nach dem das Flugzeug weitergeflogen ist, zaehlt; eine
    /// Pause (kein Weg) nicht. Sonst liesse sich eine Note wegpausieren.
    #[test]
    fn pause_ist_kein_ruckeln() {
        let bilder: Vec<i64> = takt(40).into_iter().filter(|t| !(-2800..-200).contains(t)).collect();
        let haenger = messen(&landung(&bilder, |t| t)).unwrap();
        assert!(haenger.haenger_ms >= 2600, "{haenger:?}");
        let pause = messen(&landung(&bilder, |t| if t < -200 { t + 2600 } else { t })).unwrap();
        assert!(pause.haenger_ms < 100 && pause.bilder_pro_s > 15.0, "{pause:?}");
    }

    #[test]
    fn ohne_verlaessliche_grundlage_keine_messung() {
        let gut = landung(&takt(300), |t| t);
        assert!(messen(&gut).is_some());
        let kurz: Vec<Probe> = gut.iter().copied().filter(|s| s.t_ms > -1900).collect();
        let ohne_ort: Vec<Probe> = gut.iter().map(|s| Probe { lat: None, ..*s }).collect();
        let langsam: Vec<Probe> = gut.iter().map(|s| Probe { groundspeed_kt: Some(10.0), ..*s }).collect();
        // Stockt unser Abtaster, sagt das nichts ueber den Simulator.
        let eigene_luecke: Vec<Probe> = landung(&takt(20), |t| t).into_iter().filter(|s| !(-3000..-100).contains(&s.t_ms)).collect();
        for p in [vec![], kurz, ohne_ort, langsam, eigene_luecke] {
            assert_eq!(messen(&p), None);
        }
    }

    #[test]
    fn unter_fuenf_keine_note_darueber_nur_hinweis() {
        let mit = |rate, haenger_ms| compute_sub_scores(&eingabe(Some(Bildtakt { bilder_pro_s: rate, haenger_ms })));
        let ohne = compute_sub_scores(&eingabe(None));
        let note = aggregate_master_score(&ohne);
        assert!(note.is_some());

        let gesperrt = mit(4.9, 300);
        assert_eq!(aggregate_master_score(&gesperrt), None);
        for s in &gesperrt {
            let aufsetzen = AUFSETZ_TEILE.contains(&s.key.as_str());
            assert_eq!(s.reason.as_deref() == Some(SIMULATOR_RUCKELT), aufsetzen, "{}", s.key);
        }
        assert!(gesperrt.iter().any(|s| s.key == "stability" && !s.skipped));

        for (rate, haenger, hinweis) in [(5.0, 300, true), (9.9, 100, true), (10.0, 499, false), (30.0, 500, true), (30.0, 40, false)] {
            let subs = mit(rate, haenger);
            assert_eq!(aggregate_master_score(&subs), note, "{rate}/{haenger}");
            let w = subs.iter().find(|s| s.key == "landing_rate").unwrap().warning.as_deref();
            assert_eq!(w == Some(SIMULATOR_RUCKELT), hinweis, "{rate}/{haenger}");
        }
    }
}
