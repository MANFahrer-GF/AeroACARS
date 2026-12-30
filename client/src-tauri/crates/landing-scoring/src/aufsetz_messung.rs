//! Aufsetz-Messung im Paketmodul (DLH9901, 11.11.2026).
//!
//! # Warum hier und nicht mehr im Kern
//!
//! Bis Client 3.0.1 rechnete der Kern (`lib_landeanalyse.rs`) die Sinkrate
//! am Aufsetzpunkt selbst aus und gab dem Modul nur die fertige Zahl. Eine
//! Fehlmessung liess sich deshalb nur mit einem neuen Client beheben; im
//! Paket lagen bloss Grenzwerte, und die veraendern Tausende Landungen mit
//! (DLH9901: ein Ruckler vor dem 310-ms-Fenster las −661 statt −204 fpm).
//! Hier steht jetzt die ganze Messung: Hoehengerade mit ihren Riegeln, die
//! ungefilterte Gerade der Unfall-Erkennung, das Instrument am Aufsetzpunkt,
//! die Wahl zwischen beiden, die Gelaende-Aufteilung und die Abfang-
//! Endpunkte. Der Client ruft sie ueber den Export `messe` des Pakets auf;
//! fehlt der Export (aeltere Pakete), rechnet er dieselbe Funktion nativ.
//! Damit geht jede kuenftige Aenderung der Messung mit einer Generation raus.
//!
//! # Vertrag
//!
//! - Zeiten in Millisekunden relativ zum Aufsetzen (`at.timestamp_millis()`
//!   minus Kante, wie bisher im Kern).
//! - Die Proben tragen alle Kanaele des Aufsetzfensters; was diese Fassung
//!   nicht liest, wird ignoriert (kein `deny_unknown_fields`), damit eine
//!   spaetere Fassung weitere Kanaele nutzen kann, ohne dass der Client sich
//!   aendert.
//! - Die Grenzwerte kommen in der Anfrage aus dem Paket
//!   (`grenzwerte/landung.json`, `aufsetzen.json`). Ein NEUER Parameter
//!   bekommt hier einen `serde(default)` und steht nur im Modul — der Client
//!   liest die Grenzwert-Dateien mit `deny_unknown_fields` und wuerde an einem
//!   neuen Feld scheitern.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// Fassung der Messregeln. 1 = unveraenderter Umzug aus Client 3.0.1;
/// 2 = Ruckler vor dem Fenster zaehlt (siehe [`REGELN_FASSUNG_2`]);
/// 3 = Instrumentenpaar an der Kante (siehe [`REGELN_FASSUNG_3`]);
/// 4 = Zeit aus der geflogenen Strecke (siehe [`REGELN`]).
pub const MESS_FASSUNG: u32 = 4;

/// Eine Probe des Aufsetzfensters.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Default)]
pub struct Probe {
    /// Millisekunden relativ zum Aufsetzen (negativ = davor).
    pub t_ms: i64,
    #[serde(deserialize_with = "nan_bei_null")]
    pub vs_fpm: f32,
    #[serde(deserialize_with = "nan_bei_null")]
    pub g_force: f32,
    pub on_ground: bool,
    #[serde(deserialize_with = "nan_bei_null")]
    pub agl_ft: f32,
    #[serde(default)]
    pub msl_ft: Option<f32>,
    #[serde(deserialize_with = "nan_bei_null")]
    pub pitch_deg: f32,
    /// Position und Tempo ueber Grund (Fassung 4). Der Client schickt sie seit
    /// 3.0.2 in jeder Probe mit; fehlen sie, gilt die Empfangszeit.
    #[serde(default)]
    pub lat: Option<f64>,
    #[serde(default)]
    pub lon: Option<f64>,
    #[serde(default)]
    pub groundspeed_kt: Option<f32>,
}

/// JSON kennt kein NaN/Inf: `serde_json` schreibt einen nicht-endlichen
/// Messwert als `null`. Das Modul liest ihn wieder als NaN, damit es genau
/// wie die native Rechnung entscheidet (die Riegel verwerfen nicht-endliche
/// Werte, wie seit jeher im Kern). Vorher scheiterte die ganze Anfrage an
/// einer einzigen solchen Probe (Pruefer-Fund 1, 11.11.2026).
fn nan_bei_null<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
    Ok(Option::<f32>::deserialize(d)?.unwrap_or(f32::NAN))
}

/// Grenzwerte der Messung (Werte aus dem Paket).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Parameter {
    /// `aufsetzen.luecken_fenster_vor_ms` (310).
    pub fenster_ms: i64,
    pub agl_min_samples: usize,
    pub agl_min_verschiedene: usize,
    pub agl_max_stillstand_ms: i64,
    pub agl_min_spanne_s: f64,
    pub agl_max_plausibel_fpm: f32,
    pub probe_toleranz_fpm: f32,
    pub td_agl_max_at_window_start_ft: f32,
    pub msfs_flare_agl_fit_half_window_ms: i64,
    pub msfs_flare_agl_fit_min_samples: usize,
    pub msfs_flare_min_distinct_agl: usize,
    pub msfs_flare_max_median_dt_ms: i64,
    pub msfs_flare_min_end_fit_distinct_agl: usize,
    pub msfs_flare_min_end_agl_span_ft: f32,
    pub msfs_flare_balloon_tol_ft: f32,
    pub msfs_flare_pitch_nosedown_veto_deg: f32,
    pub msfs_flare_detect_floor_fpm: f64,
}

/// Anfrage an den Export `messe`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Anfrage {
    /// `Msfs2020`, `Msfs2024`, `XPlane11`, `XPlane12`, `Other`.
    pub simulator: String,
    pub proben: Vec<Probe>,
    pub parameter: Parameter,
    /// Die Kante in Epoch-Millisekunden. Nur die Zeitbasis der Gelaende-
    /// Geraden braucht sie: Client 3.0.1 rechnete dort in Epoch-Sekunden,
    /// und erst damit ist Fassung 1 bitgenau (Pruefer-Fund 4). Fehlt sie,
    /// rechnet die Gerade relativ zur Kante.
    #[serde(default)]
    pub kante_ms: i64,
}

/// Herkunft der Abfang-Endpunkte, nur bei MSFS (die Schluessel fehlen bei
/// X-Plane und Other ganz, wie bisher).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MsfsAbfangHerkunft {
    pub flare_vs_source: String,
    pub peak_vs_pre_flare_fpm_raw: Option<f32>,
    pub vs_at_flare_end_fpm_raw: Option<f32>,
}

/// Ergebnis der Messung — dieselben Schluessel wie in `landing_analysis`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Messung {
    pub messung_fassung: u32,
    pub vs_at_edge_fpm: Option<f32>,
    pub vs_at_edge_quelle: String,
    pub vs_geometrie_fpm: Option<f32>,
    pub vs_geometrie_ungefiltert_fpm: Option<f32>,
    pub vs_simvar_edge_fpm: Option<f32>,
    pub vs_gelaende_fpm: Option<f32>,
    pub vs_eigensinken_fpm: Option<f32>,
    pub peak_vs_pre_flare_fpm: Option<f32>,
    pub vs_at_flare_end_fpm: Option<f32>,
    pub flare_reduction_fpm: Option<f32>,
    pub flare_dvs_dt_fpm_per_sec: Option<f32>,
    pub flare_quality_score: Option<i32>,
    pub flare_detected: Option<bool>,
    #[serde(default)]
    pub msfs: Option<MsfsAbfangHerkunft>,
    /// Bildtakt vor dem Aufsetzen, nur bei MSFS (Ruckel-Regel).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bildtakt: Option<crate::bildtakt::Bildtakt>,
}

/// JSON-Schnittstelle des Exports `messe`: Anfrage hinein, [`Messung`] oder
/// `{"fehler": …}` heraus.
pub fn messen_json(eingabe: &str) -> String {
    match serde_json::from_str::<Anfrage>(eingabe) {
        Ok(a) => match messen(&a) {
            Some(m) => serde_json::to_string(&m).unwrap_or_else(|x| fehler(&x.to_string())),
            None => fehler("keine Proben"),
        },
        Err(x) => fehler(&format!("Anfrage ungueltig: {x}")),
    }
}

fn fehler(text: &str) -> String {
    serde_json::json!({ "fehler": text }).to_string()
}

/// Wie weit ein Hoehen-Stillstand vor das Messfenster zurueck gezaehlt wird.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rueckblick {
    /// Nur innerhalb des Fensters (Fassung 1, Client 3.0.1).
    Keiner,
    /// Steht vor dem Fenster das GANZE Bild still (Hoehe, Sinkrate, G und
    /// Pitch unveraendert), zaehlt der Halt in voller Laenge (Fassung 2).
    Bild,
}

/// Die Regeln einer Fassung.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Regeln {
    /// Die Fassung, die [`Messung::messung_fassung`] meldet.
    pub fassung: u32,
    pub rueckblick: Rueckblick,
    /// Stillstands-Riegel auch im End-Fit-Fenster des Abfangens.
    pub abfang_stillstand: bool,
    /// Instrumentenpaar (letzte Probe in der Luft, erste am Boden) an DER
    /// Kante statt das erste Paar im ganzen Fenster (Fassung 3).
    pub instrument_an_kante: bool,
    /// Zeit der Bilder vor der Kante aus der geflogenen Strecke statt aus
    /// dem Empfang (Fassung 4).
    pub streckenuhr: bool,
}

/// Fassung 1 (Client 3.0.1) — fuer Gegenproben an Altdaten: dieselben
/// Regeln ergeben dort die gespeicherte Zahl.
pub const REGELN_FASSUNG_1: Regeln = Regeln { fassung: 1, rueckblick: Rueckblick::Keiner, abfang_stillstand: false, instrument_an_kante: false, streckenuhr: false };

/// Die Regeln dieser Fassung (2, DLH9901 11.11.2026).
///
/// **Der Fehler.** Der Simulator ruckelte kurz vor dem Aufsetzen: von −571
/// bis −285 ms kam dasselbe Bild (Hoehe, Sinkrate, G, Pitch, Position), danach
/// der Weg am Stueck mit Empfangs- statt Simulatorzeit. Vom Halt lagen nur
/// 20 ms im 310-ms-Fenster; der Stillstands-Riegel (120 ms) sah ihn nicht,
/// und die Gerade las −661 fpm bei −204 am Instrument und 1,21 g. Der
/// Abfang-Pfad las aus demselben Grund −632 statt −198.
///
/// **Die Regel.** Ein Halt, der vor dem Fenster beginnt, zaehlt in voller
/// Laenge — aber nur, wenn das ganze Bild stand. Bleibt nur die Hoehe stehen
/// (normale Nachfuehrung mit halber Rate, die Sinkrate laeuft weiter), gilt
/// wie bisher nur der Teil im Fenster. Derselbe Riegel gilt im End-Fit-
/// Fenster des Abfangens; verworfen wird dort auf das Instrument
/// (`simvar_agl_unreliable`), wie bei den anderen Datenqualitaets-Riegeln.
///
/// **Gemessen** an 1296 Client-Protokollen mit dieser Messart (live,
/// 11.11.2026; Fassung 1 rechnet alle 1296 auf die gespeicherte Zahl):
/// Sinkrate aendert sich bei 3 Landungen, Abfang bei 6, alle mit einem
/// Bild-Stillstand von 121–266 ms am Fenster. Eine Grenzwert-Aenderung
/// (`agl_min_verschiedene` 5 oder `agl_max_stillstand_ms` 80) haette DLH9901
/// nur zusammen mit 86–94 anderen Landungen getroffen. Die Rueckblick-Regel
/// nur ueber die Hoehe aenderte am Korpus dieselben drei, greift aber auch bei
/// normaler Nachfuehrung; die Bild-Regel ist enger und physikalisch begruendet.
pub const REGELN_FASSUNG_2: Regeln = Regeln { fassung: 2, rueckblick: Rueckblick::Bild, abfang_stillstand: true, instrument_an_kante: false, streckenuhr: false };

/// Die Regeln der Fassung 3 (Landeepisode EPWA KgJV 06.12.2026).
///
/// **Der Fehler.** Das Instrument nahm das ERSTE Luft→Boden-Paar im ganzen
/// Fenster. Beginnt das Fenster vor einem abgeprallten Erstkontakt, gehoerte
/// `vs_simvar_edge_fpm` zum ersten Kontakt (−945), die Hoehenkurve zur Kante
/// (zweiter Kontakt, −348): eine Messung, zwei Kontakte. Und eine Messung an
/// einem Wiederkontakt las immer den ersten.
///
/// **Die Regel.** Das Paar gehoert zur Kante: erste Bodenprobe ab der Kante
/// mit einer Luftprobe direkt davor. Gibt es dort kein Paar, gilt wie bisher
/// das erste Paar im Fenster. Ohne Kontakt vor der Kante (Normalfall) ist es
/// dasselbe Paar wie in Fassung 2.
pub const REGELN_FASSUNG_3: Regeln = Regeln { fassung: 3, rueckblick: Rueckblick::Bild, abfang_stillstand: true, instrument_an_kante: true, streckenuhr: false };

/// Die Regeln dieser Fassung (4, FLI 584 EKVG 30.12.2026).
///
/// **Der Fehler.** Jede Probe traegt die Zeit ihres Empfangs, nicht die des
/// Simulators. Bei ~12 Bildern/s kamen die letzten Bilder ungleichmaessig an
/// (63, 63, 83 ms bei gleich langen Wegstuecken); die Gerade ueber 310 ms las
/// −957 fpm. Ueber die Strecke gerechnet sind es −789, genau der eigene
/// Aufsetzwert des Simulators. Die Stillstands-Riegel sehen das nicht: Kein
/// Bild stand laenger als 120 ms.
///
/// **Die Regel.** Hoehe und Position stammen aus demselben Bild. Der Weg
/// zwischen zwei Bildern geteilt durch das Tempo ueber Grund ist die im
/// Simulator vergangene Zeit, egal wann das Bild ankam (siehe
/// [`zeit_aus_strecke`]). Ohne brauchbare Position gilt Fassung 3. Weil die
/// Uhr stimmt, darf das Fenster bei wenigen Bildern weiter zurueckreichen
/// ([`fenster_beginn`]) statt auf das traege Instrument zu fallen.
///
/// **Gemessen** an 743 Landungen (live, 30.12.2026, Test `korpus_messung`):
/// Abstand zum Aufsetzwert des Simulators (n = 526) im Median 14 → 11 fpm,
/// p90 52 → 41; Rueckfaelle aufs Instrument 26 → 9, bei diesen 26 Median
/// 58 → 29. 16 Landungen aendern sich um mehr als 50 fpm. DLH9901 liest mit
/// Position −338 (Simulator −360) statt −204 vom Instrument.
pub const REGELN: Regeln = Regeln { fassung: MESS_FASSUNG, rueckblick: Rueckblick::Bild, abfang_stillstand: true, instrument_an_kante: true, streckenuhr: true };

/// Unter diesem Tempo ist der Weg je Bild zu kurz fuer eine Uhr.
const STRECKENUHR_MIN_GS_KT: f32 = 30.0;
/// So weit duerfen Strecken- und Empfangszeit ueber die letzte Sekunde
/// auseinanderliegen; darueber passen Position und Tempo nicht zusammen
/// (Versetzen, eingefrorene Position).
const STRECKENUHR_MAX_VERHAELTNIS: f64 = 2.0;

/// So weit vor die Kante darf das Messfenster bei wenigen Bildern reichen.
/// Weiter zurueck laege es im Abfangen, nicht mehr im Aufsetzen.
const STRECKENUHR_FENSTER_MAX_MS: i64 = 700;

/// Fehlt laenger als so vor der Kante jedes Bild, zaehlt das Kontaktbild in
/// der Geraden mit. Sonst beschriebe sie nur den Flug vor der Luecke: UAE 159
/// las −464 fpm, bis zum Kontakt gerechnet −282, das Instrument −297. Bei
/// kleineren Luecken bleibt das Kontaktbild draussen (Fahrwerk, Hoehensprung).
const STRECKENUHR_LUECKE_MS: i64 = 250;
/// Wann in der Luecke der Kontakt war, sagt die Hoehe nicht: Sass das Flugzeug
/// schon, liest die Gerade zu weich. Ist das Instrument um mehr als so viel
/// haerter, zaehlt es (Pruefer-Befund 2, 30.12.2026).
const STRECKENUHR_LUECKE_WIDERSPRUCH_FPM: f32 = 50.0;

/// Beginn des Messfensters auf der Streckenuhr: `fenster_ms` vor der Kante;
/// liegen dort zu wenige Bilder fuer die Gerade (unter ~10 Bilder/s, Halt vor
/// dem Aufsetzen), so weit zurueck, bis es reicht. Nie ueber einen frueheren
/// Bodenkontakt hinweg und nie weiter als [`STRECKENUHR_FENSTER_MAX_MS`];
/// reicht es auch dort nicht, bleibt das feste Fenster (Rueckfall aufs
/// Instrument).
fn fenster_beginn(samples: &[Probe], p: &Parameter) -> i64 {
    let fest = -p.fenster_ms;
    let mut hoehen = BTreeSet::new();
    let (mut anzahl, mut juengste) = (0_usize, None);
    let kante = samples.iter().position(|s| s.on_ground && s.t_ms >= 0).unwrap_or(samples.len());
    for s in samples[..kante].iter().rev() {
        if s.on_ground || s.t_ms < -STRECKENUHR_FENSTER_MAX_MS {
            break;
        }
        if !s.agl_ft.is_finite() {
            continue;
        }
        anzahl += 1;
        hoehen.insert((s.agl_ft * 1000.0).round() as i64);
        let spanne_s = (*juengste.get_or_insert(s.t_ms) - s.t_ms) as f64 / 1000.0;
        if anzahl >= p.agl_min_verschiedene && hoehen.len() >= p.agl_min_verschiedene && spanne_s >= p.agl_min_spanne_s {
            return fest.min(s.t_ms);
        }
    }
    fest
}

/// Setzt die Zeit der Proben vor der Kante aus der geflogenen Strecke:
/// rueckwaerts ab der ersten Bodenprobe, je Bild Weg durch Tempo. Proben
/// desselben Bildes bekommen dieselbe Zeit. `None`, wenn Position oder Tempo
/// fehlen oder nicht zur Empfangszeit passen. `samples` zeitlich sortiert.
fn zeit_aus_strecke(samples: &[Probe]) -> Option<Vec<Probe>> {
    const KT_IN_M_S: f64 = 0.514_444;
    const M_JE_GRAD: f64 = 111_194.9;
    let ort = |s: &Probe| {
        let (lat, lon, gs) = (s.lat?, s.lon?, s.groundspeed_kt?);
        (lat.is_finite() && lon.is_finite() && gs.is_finite() && gs >= STRECKENUHR_MIN_GS_KT).then_some((lat, lon, gs as f64))
    };
    let kante = samples.iter().position(|s| s.on_ground && s.t_ms >= 0)?;
    let mut aus = samples.to_vec();
    let mut t = samples[kante].t_ms as f64;
    let (mut empfang_1s, mut strecke_1s) = (0_i64, 0.0_f64);
    for i in (0..kante).rev() {
        let (a, b) = (ort(&samples[i]), ort(&samples[i + 1]));
        let (Some(a), Some(b)) = (a, b) else {
            return None;
        };
        let nord = (b.0 - a.0) * M_JE_GRAD;
        // Kuerzester Weg auch ueber die Datumsgrenze.
        let ost = ((b.1 - a.1 + 540.0).rem_euclid(360.0) - 180.0) * M_JE_GRAD * a.0.to_radians().cos();
        t -= nord.hypot(ost) / ((a.2 + b.2) / 2.0 * KT_IN_M_S) * 1000.0;
        aus[i].t_ms = t.round() as i64;
        if samples[i].t_ms >= -1000 {
            empfang_1s = samples[kante].t_ms - samples[i].t_ms;
            strecke_1s = samples[kante].t_ms as f64 - t;
        }
    }
    let verhaeltnis = strecke_1s / empfang_1s as f64;
    if empfang_1s <= 0 || !(1.0 / STRECKENUHR_MAX_VERHAELTNIS..=STRECKENUHR_MAX_VERHAELTNIS).contains(&verhaeltnis) {
        return None;
    }
    // Ein Bild, eine Stimme: Der Abtaster liest ein stehendes Bild mehrfach,
    // in der Geraden zoege es sonst mit jeder Lesung staerker.
    let nach_kante = aus.split_off(kante);
    aus.dedup_by(|b, a| a.t_ms == b.t_ms && a.on_ground == b.on_ground && a.agl_ft == b.agl_ft);
    aus.extend(nach_kante);
    Some(aus)
}

/// Beginn des Stillstands, in dem `erste` steht, vor ihr zurueck gesucht.
fn lauf_beginn(samples: &[Probe], erste: &Probe, regel: Rueckblick) -> i64 {
    let mut beginn = erste.t_ms;
    if regel == Rueckblick::Keiner {
        return beginn;
    }
    // Zeitlich rueckwaerts, auch wenn `samples` nicht sortiert ist.
    let mut davor: Vec<&Probe> = samples.iter().filter(|s| s.t_ms < erste.t_ms).collect();
    davor.sort_by_key(|s| std::cmp::Reverse(s.t_ms));
    for s in davor {
        let gleiche_hoehe = s.agl_ft.is_finite() && ((s.agl_ft - erste.agl_ft).abs() * 1000.0).round() as i64 == 0;
        if s.on_ground || !gleiche_hoehe {
            break;
        }
        // Rueckblick::Bild: nur ein ganz stehendes Bild zaehlt mit.
        if !(s.vs_fpm == erste.vs_fpm && s.g_force == erste.g_force && s.pitch_deg == erste.pitch_deg) {
            break;
        }
        beginn = s.t_ms;
    }
    beginn
}

/// Laengster Stillstand der Hoehe in ms ueber `fenster` (zeitlich sortiert);
/// der erste Lauf beginnt bei `vorlauf_beginn` (gleiche Zeitstempel = 0 ms).
fn laengster_stillstand_ms(fenster: &[&Probe], vorlauf_beginn: i64) -> i64 {
    let Some(erste) = fenster.first() else {
        return 0;
    };
    let mut best = erste.t_ms - vorlauf_beginn;
    let mut start_t = vorlauf_beginn;
    for i in 1..fenster.len() {
        let gleich = ((fenster[i].agl_ft - fenster[i - 1].agl_ft).abs() * 1000.0).round() as i64 == 0;
        if gleich {
            best = best.max(fenster[i].t_ms - start_t);
        } else {
            start_t = fenster[i].t_ms;
        }
    }
    best
}

/// Die Messung. `None` ohne Proben (der Kern meldet dann `empty_buffer`).
pub fn messen(a: &Anfrage) -> Option<Messung> {
    messen_mit(a, REGELN)
}

/// Die Messung mit den Regeln `r` (Korpus-Vergleich).
pub fn messen_mit(a: &Anfrage, r: Regeln) -> Option<Messung> {
    if a.proben.is_empty() {
        return None;
    }
    // Alle Pfade rechnen zeitlich sortiert (stabil: eine schon sortierte
    // Aufzeichnung bleibt Probe fuer Probe gleich).
    // Nicht-endliche Werte wie nach dem Weg ueber JSON (`null`): NaN, die
    // Meeres-Hoehe fehlt. So rechnet der native Rueckfall genau wie das Modul
    // (±Inf verhielte sich sonst in Minimum und Vergleich anders als NaN).
    let nan = |x: f32| if x.is_finite() { x } else { f32::NAN };
    let mut sortiert: Vec<Probe> = a
        .proben
        .iter()
        .map(|s| Probe {
            vs_fpm: nan(s.vs_fpm),
            g_force: nan(s.g_force),
            agl_ft: nan(s.agl_ft),
            pitch_deg: nan(s.pitch_deg),
            msl_ft: s.msl_ft.filter(|m| m.is_finite()),
            ..*s
        })
        .collect();
    sortiert.sort_by_key(|s| s.t_ms);
    // Auf der Empfangszeit, vor der Streckenuhr.
    let bildtakt = a.simulator.starts_with("Msfs").then(|| crate::bildtakt::messen(&sortiert)).flatten();
    let empfang = sortiert.clone();
    let p = &a.parameter;
    let edge_ms = 0_i64;
    let mut fenster_lo = edge_ms - p.fenster_ms;
    // Mit der Streckenuhr zaehlen Bilder statt Lesungen: drei genuegen. An 490
    // ausgeduennten Landungen (30.12.2026) lag die Gerade bei 5 Bildern/s im
    // Median 15 fpm neben dem Vollbild, das Instrument 60 fpm.
    let mut min_proben = p.agl_min_samples;
    let mut kontaktbild: Option<usize> = None;
    if r.streckenuhr {
        if let Some(neu) = zeit_aus_strecke(&sortiert) {
            fenster_lo = fenster_beginn(&neu, p);
            min_proben = p.agl_min_verschiedene;
            sortiert = neu;
            let kante = sortiert.iter().position(|s| s.on_ground && s.t_ms >= edge_ms);
            kontaktbild = kante.filter(|&k| k > 0 && sortiert[k].t_ms - sortiert[k - 1].t_ms > STRECKENUHR_LUECKE_MS);
        }
    }
    let samples = &sortiert[..];
    // Die Proben der Hoehengeraden: Bilder in der Luft im Messfenster, nach
    // einer Luecke auch das Kontaktbild.
    let kurvenproben = || {
        samples
            .iter()
            .enumerate()
            .filter(move |(i, s)| (s.t_ms >= fenster_lo && s.t_ms <= edge_ms && !s.on_ground) || kontaktbild == Some(*i))
            .map(|(_, s)| s)
    };

    // --- Hoehenkurve (die gescorte Quelle, v1.6.3; Begruendung im Kern-
    // Kommentar von `compute_landing_analysis`). `auch_bei_stillstand`
    // schaltet den Stillstands-Riegel ab (Unfall-Erkennung). ---
    let vs_aus_hoehenkurve_mit = |auch_bei_stillstand: bool| -> Option<f32> {
        // Ohne den Kontakt-Frame: er traegt schon die Fahrwerks-
        // kompression und bei MSFS einen AGL-Sprung.
        let fenster: Vec<&Probe> = kurvenproben().filter(|s| s.agl_ft.is_finite()).collect();
        if fenster.len() < min_proben {
            return None;
        }
        let verschieden = fenster
            .iter()
            .map(|s| (s.agl_ft * 1000.0).round() as i64)
            .collect::<BTreeSet<_>>()
            .len();
        if verschieden < p.agl_min_verschiedene {
            return None;
        }
        // Laengster Stillstand der Hoehe in ms (gleiche Zeitstempel = 0 ms).
        let stillstand = laengster_stillstand_ms(&fenster, lauf_beginn(samples, fenster[0], r.rueckblick));
        let eingefroren = stillstand > p.agl_max_stillstand_ms;
        if eingefroren && !auch_bei_stillstand {
            return None;
        }
        let t0 = fenster.first()?.t_ms;
        let spanne = (fenster.last()?.t_ms - t0) as f64 / 1000.0;
        if spanne < p.agl_min_spanne_s {
            return None;
        }
        // Ausgleichsgerade, nicht Endpunkt-Differenz.
        let n = fenster.len() as f64;
        let ts: Vec<f64> = fenster.iter().map(|s| (s.t_ms - t0) as f64 / 1000.0).collect();
        let ys: Vec<f64> = fenster.iter().map(|s| s.agl_ft as f64).collect();
        let t_mittel = ts.iter().sum::<f64>() / n;
        let y_mittel = ys.iter().sum::<f64>() / n;
        let zaehler: f64 = ts.iter().zip(ys.iter()).map(|(t, y)| (t - t_mittel) * (y - y_mittel)).sum();
        let nenner: f64 = ts.iter().map(|t| (t - t_mittel).powi(2)).sum();
        if nenner <= f64::EPSILON {
            return None;
        }
        let fpm = (zaehler / nenner * 60.0) as f32;
        // Nur ein SINKEN ist eine Landerate.
        if !fpm.is_finite() || !(p.agl_max_plausibel_fpm..0.0).contains(&fpm) {
            return None;
        }
        Some(fpm)
    };

    // Instrument am Aufsetzpunkt: Probenpaar (letzte in der Luft, erste am
    // Boden), lineare Interpolation auf die Kante.
    let paar_an_kante = || {
        let g = samples.iter().position(|s| s.on_ground && s.t_ms >= edge_ms)?;
        let a = samples[..g].last().filter(|a| !a.on_ground)?;
        Some((a, &samples[g]))
    };
    let erstes_paar = || {
        let mut last_air: Option<&Probe> = None;
        for s in samples {
            if !s.on_ground {
                last_air = Some(s);
            } else if let Some(a) = last_air {
                return Some((a, s));
            }
        }
        None
    };
    let paar = if r.instrument_an_kante { paar_an_kante().or_else(erstes_paar) } else { erstes_paar() };
    let (last_air, first_ground) = paar.map_or((None, None), |(a, g)| (Some(a), Some(g)));
    let vs_aus_simvar = match (last_air, first_ground) {
        (Some(a), Some(g)) => {
            let t_a = a.t_ms as f64;
            let t_g = g.t_ms as f64;
            let t_edge = edge_ms as f64;
            if (t_g - t_a).abs() < 1e-6 {
                Some(a.vs_fpm)
            } else {
                let alpha = ((t_edge - t_a) / (t_g - t_a)).clamp(0.0, 1.0);
                Some((a.vs_fpm as f64 + (g.vs_fpm as f64 - a.vs_fpm as f64) * alpha) as f32)
            }
        }
        _ => None,
    };
    let vs_geometrie = vs_aus_hoehenkurve_mit(false)
        .filter(|g| kontaktbild.is_none() || vs_aus_simvar.is_none_or(|i| g - i <= STRECKENUHR_LUECKE_WIDERSPRUCH_FPM));
    let vs_geometrie_ungefiltert = vs_aus_hoehenkurve_mit(true);
    // Hoehenkurve fuehrt, das Instrument ist Rueckfall.
    let vs_at_edge = vs_geometrie.or(vs_aus_simvar);

    // --- Gelaende-Aufteilung (v1.6.9, nur Anzeige) ---
    let steigung_ueber_fenster = |wert: &dyn Fn(&Probe) -> Option<f32>, bewegung_pruefen: bool| -> Option<f32> {
        let punkte: Vec<(f64, f64)> = kurvenproben()
            .filter_map(|s| {
                let y = wert(s)?;
                if !y.is_finite() {
                    return None;
                }
                Some(((s.t_ms + a.kante_ms) as f64 / 1000.0, y as f64))
            })
            .collect();
        if punkte.len() < min_proben {
            return None;
        }
        let spanne = punkte.last()?.0 - punkte.first()?.0;
        if spanne < p.agl_min_spanne_s {
            return None;
        }
        let verschiedene = punkte.iter().map(|q| (q.1 * 1000.0).round() as i64).collect::<BTreeSet<_>>().len();
        if bewegung_pruefen && verschiedene < p.agl_min_verschiedene {
            return None;
        }
        let mut laengster_stillstand_ms = 0_i64;
        let mut lauf_start = punkte[0].0;
        for paar in punkte.windows(2) {
            if (paar[1].1 - paar[0].1).abs() < 1e-4 {
                let dauer = ((paar[1].0 - lauf_start) * 1000.0).round() as i64;
                laengster_stillstand_ms = laengster_stillstand_ms.max(dauer);
            } else {
                lauf_start = paar[1].0;
            }
        }
        if bewegung_pruefen && laengster_stillstand_ms > p.agl_max_stillstand_ms {
            return None;
        }
        let n = punkte.len() as f64;
        let mx = punkte.iter().map(|q| q.0).sum::<f64>() / n;
        let my = punkte.iter().map(|q| q.1).sum::<f64>() / n;
        let sxx: f64 = punkte.iter().map(|q| (q.0 - mx).powi(2)).sum();
        if sxx < 1e-9 {
            return None;
        }
        let sxy: f64 = punkte.iter().map(|q| (q.0 - mx) * (q.1 - my)).sum();
        let fpm = (sxy / sxx) * 60.0;
        if fpm.is_finite() {
            Some(fpm as f32)
        } else {
            None
        }
    };
    let (vs_gelaende, vs_eigensinken) = if let Some(gemessen) = vs_geometrie {
        let boden_bewegung = steigung_ueber_fenster(&|s: &Probe| s.msl_ft.map(|m| m - s.agl_ft), false);
        let msl = steigung_ueber_fenster(&|s: &Probe| s.msl_ft, true);
        match (boden_bewegung, msl) {
            (Some(boden), Some(eigen)) => {
                let gelaende = -boden + 0.0;
                // Die Probe: die Aufschluesselung MUSS die gemessene Zahl ergeben.
                if (gemessen - (eigen + gelaende)).abs() > p.probe_toleranz_fpm
                    || gelaende.abs() > p.agl_max_plausibel_fpm.abs()
                    || eigen.abs() > p.agl_max_plausibel_fpm.abs()
                {
                    (None, None)
                } else {
                    (Some(gelaende), Some(eigen))
                }
            }
            _ => (None, None),
        }
    } else {
        (None, None)
    };

    // --- Abfangen: Fenster [-2000, -100] ms ---
    // Auf den Lesungen mit Empfangszeit, wie vor der Streckenuhr: Die Riegel
    // (Median-Abstand, Bild-Stillstand) sind darauf geeicht. Auf entdoppelten
    // Bildern maessen sie die Bildrate (Pruefer-Befund 1, 30.12.2026: 31 von
    // 602 MSFS-Landungen kippten auf `simvar_agl_unreliable`).
    let samples = &empfang[..];
    let flare_lo = edge_ms - 2000;
    let flare_hi = edge_ms - 100;
    let mut peak_vs_pre_simvar: Option<f32> = None;
    let mut vs_at_flare_end_simvar: Option<f32> = None;
    let mut min_dist_to_end = i64::MAX;
    let mut earliest_in_window: Option<&Probe> = None;
    for s in samples {
        let ts = s.t_ms;
        if ts >= flare_lo && ts <= flare_hi && !s.on_ground {
            let pitch_rad = (s.pitch_deg as f64) * std::f64::consts::PI / 180.0;
            let vs_corrected = (s.vs_fpm as f64 * pitch_rad.cos()) as f32;
            if peak_vs_pre_simvar.map(|q| vs_corrected < q).unwrap_or(true) {
                peak_vs_pre_simvar = Some(vs_corrected);
            }
            let dist_to_end = (flare_hi - ts).abs();
            if dist_to_end < min_dist_to_end {
                min_dist_to_end = dist_to_end;
                vs_at_flare_end_simvar = Some(vs_corrected);
            }
            if earliest_in_window.map(|e| ts < e.t_ms).unwrap_or(true) {
                earliest_in_window = Some(s);
            }
        }
    }
    let is_msfs = matches!(a.simulator.as_str(), "Msfs2020" | "Msfs2024");
    // Fassung 2: Bild-Stillstaende sperren die Fit-Punkte, die sie
    // beruehren (Pruefer-Fund 8b), wie der Riegel am End-Fit-Fenster.
    let sperren = if r.abfang_stillstand { bild_stillstaende(samples, p) } else { Vec::new() };
    let (peak_vs_pre_agl, vs_at_flare_end_agl) =
        if is_msfs { endpunkte_mit(samples, p, flare_lo, flare_hi, &sperren) } else { (None, None) };
    let mut flare_gates = if is_msfs {
        flare_gates_mit(samples, p, flare_lo, flare_hi, r)
    } else {
        MsfsFlareGates { agl_reliable: true, unreliable_source: false, pitch_nose_down: false }
    };
    // Beruehrt ein Bild-Stillstand das Fit-Fenster des Endpunkts, gilt das
    // Ende als unzuverlaessig (wie der End-Riegel), statt auf einen
    // frueheren Punkt zu rutschen.
    let half = p.msfs_flare_agl_fit_half_window_ms;
    if is_msfs && sperren.iter().any(|&(von, bis)| von <= flare_hi + 100 && bis >= flare_hi - half) {
        flare_gates.agl_reliable = false;
        flare_gates.unreliable_source = true;
    }
    let use_agl = is_msfs && peak_vs_pre_agl.is_some() && vs_at_flare_end_agl.is_some() && flare_gates.agl_reliable;
    let (peak_vs_pre, vs_at_flare_end, flare_vs_source) = if use_agl {
        (peak_vs_pre_agl, vs_at_flare_end_agl, "msfs_agl")
    } else if is_msfs && flare_gates.unreliable_source {
        (peak_vs_pre_simvar, vs_at_flare_end_simvar, "simvar_agl_unreliable")
    } else {
        (peak_vs_pre_simvar, vs_at_flare_end_simvar, "simvar")
    };
    let flare_reduction = match (peak_vs_pre, vs_at_flare_end) {
        (Some(pk), Some(v)) => Some(v - pk),
        _ => None,
    };
    let flare_dvs_dt = match earliest_in_window {
        Some(start) => {
            let dt_sec = (flare_hi - start.t_ms) as f64 / 1000.0;
            if dt_sec > 0.1 {
                let endpoints = if use_agl {
                    let (fit_lo, fit_hi) = (start.t_ms - p.msfs_flare_agl_fit_half_window_ms, start.t_ms + p.msfs_flare_agl_fit_half_window_ms);
                    let gesperrt = sperren.iter().any(|&(von, bis)| von <= fit_hi && bis >= fit_lo);
                    let start_vs = if gesperrt { None } else { agl_geometric_vs_fpm_at(samples, p, start.t_ms, start.pitch_deg, Some(flare_hi + 100)) };
                    match (start_vs, vs_at_flare_end) {
                        (Some(sv), Some(ev)) => Some((sv, ev)),
                        _ => None,
                    }
                } else {
                    let pitch_rad = (start.pitch_deg as f64) * std::f64::consts::PI / 180.0;
                    let start_vs = (start.vs_fpm as f64 * pitch_rad.cos()) as f32;
                    vs_at_flare_end_simvar.map(|ev| (start_vs, ev))
                };
                endpoints.map(|(start_vs, end_vs)| ((end_vs - start_vs) as f64 / dt_sec) as f32)
            } else {
                None
            }
        }
        None => None,
    };
    // Endpunkt-Wertung + Reduktions-Bonus (v0.5.41), gedeckelt 0..100.
    let (flare_score, flare_detected) = match (flare_reduction, vs_at_flare_end) {
        (Some(red), Some(final_vs)) => {
            let red = red as f64;
            let final_vs = final_vs as f64;
            let endpoint: f64 = if final_vs > -75.0 {
                100.0
            } else if final_vs > -150.0 {
                80.0
            } else if final_vs > -300.0 {
                60.0
            } else if final_vs > -500.0 {
                40.0
            } else {
                20.0
            };
            let bonus: f64 = if red > 400.0 {
                20.0
            } else if red > 200.0 {
                15.0
            } else if red > 100.0 {
                10.0
            } else if red > 50.0 {
                5.0
            } else {
                0.0
            };
            let score = (endpoint + bonus).max(0.0).min(100.0) as i32;
            let mut detected = red > p.msfs_flare_detect_floor_fpm;
            if is_msfs && use_agl && flare_gates.pitch_nose_down {
                detected = false;
            }
            (Some(score), Some(detected))
        }
        _ => (None, None),
    };

    Some(Messung {
        messung_fassung: r.fassung,
        vs_at_edge_fpm: endlich(vs_at_edge),
        vs_at_edge_quelle: if vs_geometrie.is_some() { "hoehenkurve" } else { "simvar_fallback" }.into(),
        vs_geometrie_fpm: endlich(vs_geometrie),
        vs_geometrie_ungefiltert_fpm: endlich(vs_geometrie_ungefiltert),
        vs_simvar_edge_fpm: endlich(vs_aus_simvar),
        vs_gelaende_fpm: endlich(vs_gelaende),
        vs_eigensinken_fpm: endlich(vs_eigensinken),
        peak_vs_pre_flare_fpm: endlich(peak_vs_pre),
        vs_at_flare_end_fpm: endlich(vs_at_flare_end),
        flare_reduction_fpm: endlich(flare_reduction),
        flare_dvs_dt_fpm_per_sec: endlich(flare_dvs_dt),
        flare_quality_score: flare_score,
        flare_detected,
        msfs: is_msfs.then(|| MsfsAbfangHerkunft {
            flare_vs_source: flare_vs_source.into(),
            peak_vs_pre_flare_fpm_raw: endlich(peak_vs_pre_simvar),
            vs_at_flare_end_fpm_raw: endlich(vs_at_flare_end_simvar),
        }),
        bildtakt,
    })
}

/// Ein nicht-endliches Ergebnis ist keine Messung. Ueber JSON (Export
/// `messe`) kaeme es ohnehin als `null` an; so rechnen Modul und nativer
/// Rueckfall Feld fuer Feld gleich (Pruefer-Fund 1).
fn endlich(x: Option<f32>) -> Option<f32> {
    x.filter(|v| v.is_finite())
}

/// Lagfreie Sinkrate aus der Hoehenspur am Zeitpunkt `t_ms`: Ausgleichs-
/// gerade ueber die Luftproben in `t_ms ± msfs_flare_agl_fit_half_window_ms`,
/// nie ueber `fit_hi_cap` hinaus (ein Hopser nach der Kante wuerde die
/// End-Steigung verfaelschen). Pitch-korrigiert wie der Instrumentenpfad.
pub fn agl_geometric_vs_fpm_at(
    samples: &[Probe],
    p: &Parameter,
    t_ms: i64,
    pitch_deg_at_t: f32,
    fit_hi_cap: Option<i64>,
) -> Option<f32> {
    let lo = t_ms - p.msfs_flare_agl_fit_half_window_ms;
    let hi = t_ms + p.msfs_flare_agl_fit_half_window_ms;
    let mut n = 0_usize;
    let mut sx = 0.0_f64;
    let mut sy = 0.0_f64;
    let mut sxx = 0.0_f64;
    let mut sxy = 0.0_f64;
    // Laufzeit (die Messung laeuft im Abtaster unter der Flugsperre): bei
    // zeitlich sortierten Proben (Normalfall) nur der Ausschnitt [lo, hi] —
    // dieselben Proben in derselben Reihenfolge, also dasselbe Ergebnis.
    let ausschnitt = if samples.windows(2).all(|w| w[0].t_ms <= w[1].t_ms) {
        &samples[samples.partition_point(|s| s.t_ms < lo)..samples.partition_point(|s| s.t_ms <= hi)]
    } else {
        samples
    };
    for s in ausschnitt {
        let ts = s.t_ms;
        if ts < lo || ts > hi || s.on_ground {
            continue;
        }
        if let Some(cap) = fit_hi_cap {
            if ts >= cap {
                continue;
            }
        }
        if s.agl_ft > p.td_agl_max_at_window_start_ft || !s.agl_ft.is_finite() {
            continue;
        }
        let x = (ts - t_ms) as f64;
        let y = s.agl_ft as f64;
        n += 1;
        sx += x;
        sy += y;
        sxx += x * x;
        sxy += x * y;
    }
    if n < p.msfs_flare_agl_fit_min_samples {
        return None;
    }
    let nf = n as f64;
    let denom = nf * sxx - sx * sx;
    if denom.abs() < 1e-9 {
        return None;
    }
    let slope_ft_per_ms = (nf * sxy - sx * sy) / denom;
    let fpm = slope_ft_per_ms * 1000.0 * 60.0;
    if !fpm.is_finite() {
        return None;
    }
    let pitch_rad = (pitch_deg_at_t as f64) * std::f64::consts::PI / 180.0;
    Some((fpm * pitch_rad.cos()) as f32)
}

/// Steilste Hoehen-Sinkrate in `[flare_lo, flare_hi]` und die am Punkt
/// naechst `flare_hi`; alle Fits an der Kante gedeckelt.
pub fn msfs_agl_flare_endpoints(samples: &[Probe], p: &Parameter, flare_lo: i64, flare_hi: i64) -> (Option<f32>, Option<f32>) {
    endpunkte_mit(samples, p, flare_lo, flare_hi, &[])
}

/// Zeitraeume `[von, bis]` in ms, in denen in der Luft das GANZE Bild
/// (Hoehe, Sinkrate, G, Pitch) laenger als `agl_max_stillstand_ms` stand;
/// `bis` ist die naechste neue Probe (dort kommt der Weg am Stueck).
/// `samples` zeitlich sortiert.
fn bild_stillstaende(samples: &[Probe], p: &Parameter) -> Vec<(i64, i64)> {
    let gleich = |a: &Probe, b: &Probe| {
        !a.on_ground && !b.on_ground && a.agl_ft == b.agl_ft && a.vs_fpm == b.vs_fpm && a.g_force == b.g_force && a.pitch_deg == b.pitch_deg
    };
    let mut aus = Vec::new();
    let mut i = 0;
    while i < samples.len() {
        let mut j = i;
        while j + 1 < samples.len() && gleich(&samples[i], &samples[j + 1]) {
            j += 1;
        }
        if samples[j].t_ms - samples[i].t_ms > p.agl_max_stillstand_ms {
            let bis = samples.get(j + 1).map_or(samples[j].t_ms, |n| n.t_ms);
            aus.push((samples[i].t_ms, bis));
        }
        i = j + 1;
    }
    aus
}

/// Wie [`msfs_agl_flare_endpoints`]; ein Fit-Punkt, dessen Fenster einen
/// der Zeitraeume `sperren` beruehrt, faellt weg (Pruefer-Fund 8b: ein
/// Ruckler MITTEN im Abfangen las z. B. −1066 statt rund −560 fpm).
fn endpunkte_mit(samples: &[Probe], p: &Parameter, flare_lo: i64, flare_hi: i64, sperren: &[(i64, i64)]) -> (Option<f32>, Option<f32>) {
    let mut peak_vs_pre: Option<f32> = None;
    let mut vs_at_flare_end: Option<f32> = None;
    let mut min_dist_to_end = i64::MAX;
    let edge_cap = flare_hi + 100;
    for s in samples {
        let ts = s.t_ms;
        if ts < flare_lo || ts > flare_hi || s.on_ground {
            continue;
        }
        let (fit_lo, fit_hi) = (ts - p.msfs_flare_agl_fit_half_window_ms, (ts + p.msfs_flare_agl_fit_half_window_ms).min(edge_cap));
        if sperren.iter().any(|&(von, bis)| von <= fit_hi && bis >= fit_lo) {
            continue;
        }
        let vs_agl = match agl_geometric_vs_fpm_at(samples, p, ts, s.pitch_deg, Some(edge_cap)) {
            Some(v) => v,
            None => continue,
        };
        if peak_vs_pre.map(|q| vs_agl < q).unwrap_or(true) {
            peak_vs_pre = Some(vs_agl);
        }
        let dist_to_end = (flare_hi - ts).abs();
        if dist_to_end < min_dist_to_end {
            min_dist_to_end = dist_to_end;
            vs_at_flare_end = Some(vs_agl);
        }
    }
    (peak_vs_pre, vs_at_flare_end)
}

/// Ergebnis der Phantom-Flare-Riegel.
pub struct MsfsFlareGates {
    /// Weder Datenqualitaet (1) noch Hopser (2) haben verworfen.
    pub agl_reliable: bool,
    /// Ein Datenqualitaets-Riegel hat verworfen.
    pub unreliable_source: bool,
    /// Nase-runter-Veto (3).
    pub pitch_nose_down: bool,
}

/// Phantom-Flare-Riegel (v0.16.22): Datenqualitaet (1a/1b/1c), Hopser (2),
/// Nase-runter-Veto (3). Begruendung der Schwellen im Kern-Kommentar.
pub fn msfs_flare_gates(samples: &[Probe], p: &Parameter, flare_lo: i64, flare_hi: i64) -> MsfsFlareGates {
    flare_gates_mit(samples, p, flare_lo, flare_hi, REGELN)
}

fn flare_gates_mit(samples: &[Probe], p: &Parameter, flare_lo: i64, flare_hi: i64, r: Regeln) -> MsfsFlareGates {
    let mut in_window: Vec<&Probe> = samples.iter().filter(|s| s.t_ms >= flare_lo && s.t_ms <= flare_hi).collect();
    in_window.sort_by_key(|s| s.t_ms);
    let any_on_ground = in_window.iter().any(|s| s.on_ground);
    let half = p.msfs_flare_agl_fit_half_window_ms;
    let max_ft = p.td_agl_max_at_window_start_ft;
    let bounce_scan_hi = flare_hi + half;
    let air: Vec<&Probe> =
        in_window.iter().copied().filter(|s| !s.on_ground && s.agl_ft.is_finite() && s.agl_ft <= max_ft).collect();
    let mut air_bounce: Vec<&Probe> = samples
        .iter()
        .filter(|s| s.t_ms >= flare_lo && s.t_ms <= bounce_scan_hi && !s.on_ground && s.agl_ft.is_finite() && s.agl_ft <= max_ft)
        .collect();
    air_bounce.sort_by_key(|s| s.t_ms);

    let mut distinct: Vec<i64> = air.iter().map(|s| (s.agl_ft as f64 * 100.0).round() as i64).collect();
    distinct.sort_unstable();
    distinct.dedup();
    let n_distinct = distinct.len();

    let end_lo = flare_hi - half;
    let end_hi = flare_hi + half;
    let end_agls: Vec<f32> = air.iter().filter(|s| s.t_ms >= end_lo && s.t_ms <= end_hi).map(|s| s.agl_ft).collect();
    let mut end_distinct: Vec<i64> = end_agls.iter().map(|a| (*a as f64 * 100.0).round() as i64).collect();
    end_distinct.sort_unstable();
    end_distinct.dedup();
    let n_end_distinct = end_distinct.len();
    let end_agl_span = if end_agls.len() >= 2 {
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        for &a in &end_agls {
            if a < lo {
                lo = a;
            }
            if a > hi {
                hi = a;
            }
        }
        Some(hi - lo)
    } else {
        None
    };

    let mut dts: Vec<i64> = in_window.windows(2).map(|w| w[1].t_ms - w[0].t_ms).filter(|&d| d >= 0).collect();
    let median_dt = if dts.is_empty() {
        0
    } else {
        dts.sort_unstable();
        dts[dts.len() / 2]
    };

    let mut balloon_ft = 0.0_f32;
    let mut running_min = f32::INFINITY;
    for s in &air_bounce {
        if s.agl_ft < running_min {
            running_min = s.agl_ft;
        } else {
            let rise = s.agl_ft - running_min;
            if rise > balloon_ft {
                balloon_ft = rise;
            }
        }
    }

    let end_span_flat = end_agl_span.map(|sp| sp < p.msfs_flare_min_end_agl_span_ft).unwrap_or(false);
    // Stillstand im End-Fit-Fenster (mit derselben Rueckblick-Regel wie die
    // Hoehenkurve): ein gehaltenes Bild, nach dem der Weg am Stueck kommt,
    // macht die End-Steigung genauso falsch wie die Aufsetz-Steigung.
    let end_still = r.abfang_stillstand && {
        let end_air: Vec<&Probe> = air.iter().copied().filter(|s| s.t_ms >= end_lo && s.t_ms <= end_hi).collect();
        match end_air.first() {
            Some(erste) => laengster_stillstand_ms(&end_air, lauf_beginn(samples, erste, r.rueckblick)) > p.agl_max_stillstand_ms,
            None => false,
        }
    };
    let end_frozen = (n_end_distinct > 0 && n_end_distinct < p.msfs_flare_min_end_fit_distinct_agl) || end_span_flat || end_still;
    let dq_reject = n_distinct < p.msfs_flare_min_distinct_agl || median_dt > p.msfs_flare_max_median_dt_ms || end_frozen;
    let bounce_reject = any_on_ground || balloon_ft > p.msfs_flare_balloon_tol_ft;

    let pitch_nose_down = if air.len() >= 2 {
        let first_t = air.first().map(|s| s.t_ms).unwrap_or(0);
        let last_t = air.last().map(|s| s.t_ms).unwrap_or(0);
        let mean_pitch = |pred: &dyn Fn(i64) -> bool| -> Option<f32> {
            let vals: Vec<f32> = air.iter().filter(|s| pred(s.t_ms)).map(|s| s.pitch_deg).collect();
            if vals.is_empty() {
                None
            } else {
                Some(vals.iter().sum::<f32>() / vals.len() as f32)
            }
        };
        let p_start = mean_pitch(&|t| t <= first_t + 300);
        let p_end = mean_pitch(&|t| t >= last_t - 300);
        match (p_start, p_end) {
            (Some(x), Some(y)) => (y - x) <= p.msfs_flare_pitch_nosedown_veto_deg,
            _ => false,
        }
    } else {
        false
    };

    MsfsFlareGates { agl_reliable: !(dq_reject || bounce_reject), unreliable_source: dq_reject, pitch_nose_down }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn parameter() -> Parameter {
        Parameter {
            fenster_ms: 310,
            agl_min_samples: 4,
            agl_min_verschiedene: 3,
            agl_max_stillstand_ms: 120,
            agl_min_spanne_s: 0.15,
            agl_max_plausibel_fpm: -3000.0,
            probe_toleranz_fpm: 20.0,
            td_agl_max_at_window_start_ft: 250.0,
            msfs_flare_agl_fit_half_window_ms: 300,
            msfs_flare_agl_fit_min_samples: 4,
            msfs_flare_min_distinct_agl: 8,
            msfs_flare_max_median_dt_ms: 60,
            msfs_flare_min_end_fit_distinct_agl: 4,
            msfs_flare_min_end_agl_span_ft: 0.3,
            msfs_flare_balloon_tol_ft: 1.5,
            msfs_flare_pitch_nosedown_veto_deg: -1.0,
            msfs_flare_detect_floor_fpm: 50.0,
        }
    }

    fn sinkflug(vs_fpm: f32) -> Vec<Probe> {
        (-2500..=500)
            .step_by(20)
            .map(|t: i64| {
                let luft = t < 0;
                Probe {
                    t_ms: t,
                    vs_fpm,
                    g_force: 1.0,
                    on_ground: !luft,
                    agl_ft: if luft { (vs_fpm / 60_000.0) * t as f32 } else { 0.0 },
                    pitch_deg: 2.0,
                    ..Default::default()
                }
            })
            .collect()
    }

    #[test]
    fn gleichmaessiger_sinkflug_liest_die_sinkrate() {
        let m = messen(&Anfrage { simulator: "Msfs2024".into(), proben: sinkflug(-240.0), parameter: parameter(), kante_ms: 0 }).unwrap();
        assert_eq!(m.vs_at_edge_quelle, "hoehenkurve");
        let vs = m.vs_at_edge_fpm.unwrap();
        assert!((vs + 240.0).abs() < 1.0, "{vs}");
        assert!(m.msfs.is_some(), "MSFS traegt die Abfang-Herkunft");
        let x = messen(&Anfrage { simulator: "XPlane12".into(), proben: sinkflug(-240.0), parameter: parameter(), kante_ms: 0 }).unwrap();
        assert!(x.msfs.is_none(), "X-Plane ohne MSFS-Schluessel");
    }

    #[test]
    fn json_wie_nativ_und_unbekannte_felder_erlaubt() {
        let a = Anfrage { simulator: "Msfs2024".into(), proben: sinkflug(-300.0), parameter: parameter(), kante_ms: 0 };
        let mut v = serde_json::to_value(&a).unwrap();
        // Spaetere Kanaele und Parameter duerfen in der Anfrage stehen.
        v["proben"][0]["lat"] = serde_json::json!(48.1);
        v["parameter"]["neu_in_spaeterer_fassung"] = serde_json::json!(1);
        let ueber_json: Messung = serde_json::from_str(&messen_json(&v.to_string())).unwrap();
        assert_eq!(ueber_json, messen(&a).unwrap());
    }

    /// Die echten Sim-Bilder von DLH9901 (Wertwechsel aus dem Protokoll),
    /// mit 20-ms-Takt gehalten wie im Aufsetzfenster. `vs_laeuft`: die
    /// Sinkrate aendert sich in jeder Probe (nur die Hoehe steht — normale
    /// Nachfuehrung, kein Ruckler).
    fn dlh9901(vs_laeuft: bool) -> Vec<Probe> {
        // (ab ms, Hoehe ft, Sinkrate fpm, G, am Boden)
        let bilder: [(i64, f32, f32, f32, bool); 10] = [
            (-1080, 22.927, 13.67, 0.898, false),
            (-1019, 22.717, 1.06, 0.893, false),
            (-898, 21.575, -55.39, 0.885, false),
            (-836, 21.088, -75.93, 0.886, false),
            (-755, 20.854, -85.33, 0.887, false),
            (-571, 20.5, -98.99, 0.888, false),
            (-285, 19.573, -132.47, 0.894, false),
            (-184, 18.002, -182.31, 0.913, false),
            (-102, 17.446, -198.01, 0.920, false),
            (0, 17.007, -204.49, 1.128, true),
        ];
        (-1080..=300)
            .step_by(20)
            .map(|t: i64| {
                let b = bilder.iter().rev().find(|x| x.0 <= t).unwrap();
                Probe {
                    t_ms: t,
                    vs_fpm: if vs_laeuft { b.2 - (t - b.0) as f32 * 0.01 } else { b.2 },
                    g_force: b.3,
                    on_ground: b.4,
                    agl_ft: b.1,
                    pitch_deg: 3.4,
                    ..Default::default()
                }
            })
            .collect()
    }

    fn anfrage(proben: Vec<Probe>) -> Anfrage {
        Anfrage { simulator: "Msfs2024".into(), proben, parameter: parameter(), kante_ms: 0 }
    }

    /// Fassung 3 (Landeepisode, EPWA KgJV): Liegt im Fenster ein abgeprallter
    /// Erstkontakt vor der Kante, gehoert das Instrumentenpaar zur Kante, nicht
    /// zum ersten Luft→Boden-Wechsel. Fassung 2 las das erste Paar.
    #[test]
    fn instrumentenpaar_gehoert_zur_kante() {
        let mut proben = sinkflug(-300.0);
        for p in proben.iter_mut() {
            // Erstkontakt bei −2000 ms mit −1300 fpm, danach bis −40 ms in der Luft.
            if (-2000..-1940).contains(&p.t_ms) {
                p.on_ground = true;
                p.vs_fpm = -1300.0;
            } else if p.t_ms == -2020 {
                p.vs_fpm = -1300.0;
            }
        }
        let neu = messen(&anfrage(proben.clone())).unwrap();
        let alt = messen_mit(&anfrage(proben), REGELN_FASSUNG_2).unwrap();
        assert_eq!(neu.messung_fassung, MESS_FASSUNG);
        assert!((neu.vs_simvar_edge_fpm.unwrap() + 300.0).abs() < 1.0, "Kante: {:?}", neu.vs_simvar_edge_fpm);
        assert!(alt.vs_simvar_edge_fpm.unwrap() < -1000.0, "Fassung 2 las den Erstkontakt: {:?}", alt.vs_simvar_edge_fpm);
    }

    /// DLH9901: Der Ruckler beginnt vor dem 310-ms-Fenster. Fassung 2 liest
    /// das Instrument (−204), Fassung 1 las −661; die ungefilterte Gerade
    /// der Unfall-Erkennung bleibt hart (nie weichspuelen). Der Abfang-Pfad
    /// faellt aus demselben Grund aufs Instrument zurueck.
    #[test]
    fn ruckler_vor_dem_fenster_liest_das_instrument() {
        let m = messen(&anfrage(dlh9901(false))).unwrap();
        assert_eq!(m.messung_fassung, MESS_FASSUNG);
        assert_eq!(m.vs_at_edge_quelle, "simvar_fallback");
        let vs = m.vs_at_edge_fpm.unwrap();
        assert!((-215.0..=-190.0).contains(&vs), "{vs}");
        assert!(m.vs_geometrie_ungefiltert_fpm.unwrap() < -550.0);
        let h = m.msfs.as_ref().unwrap();
        assert_eq!(h.flare_vs_source, "simvar_agl_unreliable");
        let ende = m.vs_at_flare_end_fpm.unwrap();
        assert!((-215.0..=-180.0).contains(&ende), "Abfang-Ende {ende}");

        let alt = messen_mit(&anfrage(dlh9901(false)), REGELN_FASSUNG_1).unwrap();
        assert_eq!(alt.vs_at_edge_quelle, "hoehenkurve");
        assert!(alt.vs_at_edge_fpm.unwrap() < -550.0, "Gegenprobe: Fassung 1 las hart");
        assert_eq!(alt.msfs.unwrap().flare_vs_source, "msfs_agl");
    }

    /// Steht nur die Hoehe (die Sinkrate laeuft weiter), ist es kein
    /// Ruckler: Fassung 2 rechnet wie Fassung 1.
    #[test]
    fn nur_die_hoehe_steht_kein_rueckblick() {
        let neu = messen(&anfrage(dlh9901(true))).unwrap();
        let alt = messen_mit(&anfrage(dlh9901(true)), REGELN_FASSUNG_1).unwrap();
        assert_eq!(neu.vs_at_edge_fpm, alt.vs_at_edge_fpm);
        assert_eq!(neu.vs_at_edge_quelle, "hoehenkurve");
    }

    /// Kante des Riegels mit Rueckblick: 120 ms Halt bleibt, 121 ms verwirft.
    #[test]
    fn rueckblick_kante_120_121() {
        let mit_pause = |pause: i64| {
            let p = |t: i64, agl: f32, boden: bool| Probe { t_ms: t, vs_fpm: -200.0, g_force: 1.0, on_ground: boden, agl_ft: agl, pitch_deg: 2.0, ..Default::default() };
            vec![p(-340, 15.0, false), p(-340 + pause, 15.0, false), p(-180, 13.0, false), p(-140, 11.0, false), p(-60, 9.0, false), p(-20, 8.0, false), p(0, 0.0, true), p(20, 0.0, true)]
        };
        assert_eq!(messen(&anfrage(mit_pause(120))).unwrap().vs_at_edge_quelle, "hoehenkurve");
        assert_eq!(messen(&anfrage(mit_pause(121))).unwrap().vs_at_edge_quelle, "simvar_fallback");
        // Gegenprobe: ohne Rueckblick (Fassung 1) bleibt beides auf der
        // Hoehenkurve — der Umschlag kommt allein von der Rueckblick-Regel.
        for pause in [120, 121] {
            assert_eq!(messen_mit(&anfrage(mit_pause(pause)), REGELN_FASSUNG_1).unwrap().vs_at_edge_quelle, "hoehenkurve", "{pause}");
        }
    }

    /// Pruefer-Fund 1: Eine nicht-endliche Probe (Hoehe oder Sinkrate)
    /// wird ueber JSON zu `null`. Das Modul muss sie annehmen und genau wie
    /// die native Rechnung behandeln, statt die ganze Anfrage abzulehnen.
    #[test]
    fn nicht_endliche_probe_rechnet_ueber_json_wie_nativ() {
        let mut proben = sinkflug(-240.0);
        proben[100].agl_ft = f32::NAN;
        proben[110].vs_fpm = f32::NAN;
        proben[115].vs_fpm = f32::INFINITY;
        proben[120].g_force = f32::NAN;
        proben[121].pitch_deg = f32::NAN;
        let a = anfrage(proben);
        let json = serde_json::to_string(&a).unwrap();
        assert!(json.contains("null"), "serde_json schreibt NaN als null");
        let aus = messen_json(&json);
        assert!(!aus.contains("fehler"), "{aus}");
        let nativ = messen(&a).unwrap();
        assert_eq!(serde_json::from_str::<Messung>(&aus).unwrap(), nativ);
        assert_eq!(nativ.vs_at_edge_quelle, "hoehenkurve", "eine kaputte Hoehe kippt die Gerade nicht");
    }

    /// Dasselbe an der Kante (letzte Luftprobe, erste Bodenprobe) und in
    /// den Abfang-Proben: kein Feld darf nicht-endlich sein, und Modul und
    /// Rueckfall rechnen gleich (Advisor 12.11.).
    #[test]
    fn nicht_endlich_an_der_kante_und_im_abfangen() {
        // sinkflug: Index 124 = −20 ms (letzte Luft), 125 = 0 ms (Boden).
        for (i, feld) in [(124, 0), (124, 1), (125, 1), (125, 2), (30, 1), (60, 3), (119, 0), (120, 1)] {
            for wert in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                let mut proben = sinkflug(-240.0);
                let s = &mut proben[i];
                match feld {
                    0 => s.agl_ft = wert,
                    1 => s.vs_fpm = wert,
                    2 => s.g_force = wert,
                    _ => s.pitch_deg = wert,
                }
                for sim in ["Msfs2024", "XPlane12"] {
                    let a = Anfrage { simulator: sim.into(), ..anfrage(proben.clone()) };
                    let nativ = messen(&a).unwrap();
                    let aus = messen_json(&serde_json::to_string(&a).unwrap());
                    assert_eq!(serde_json::from_str::<Messung>(&aus).unwrap(), nativ, "{i}/{feld}/{wert}/{sim}");
                    let v = serde_json::to_value(&nativ).unwrap();
                    let alle_endlich = v.as_object().unwrap().values().chain(v["msfs"].as_object().into_iter().flat_map(|o| o.values())).all(|x| x.as_f64().map_or(true, f64::is_finite));
                    assert!(alle_endlich, "{i}/{feld}/{wert}/{sim}: {v}");
                }
            }
        }
    }

    /// Pruefer-Fund 8b: Ein Ruckler MITTEN im Abfangen (ganzes Bild steht
    /// −1200…−900 ms, danach der Weg am Stueck) machte die Spitze steiler,
    /// als geflogen wurde. Fassung 2 laesst die Fit-Punkte weg, die ihn
    /// beruehren; Fassung 1 (Gegenprobe) las die Spitze zu steil.
    #[test]
    fn ruckler_mitten_im_abfangen_macht_die_spitze_nicht_steiler() {
        let mut proben = sinkflug(-240.0);
        let halt = proben.iter().find(|s| s.t_ms == -1200).copied().unwrap();
        for s in proben.iter_mut().filter(|s| (-1200..-900).contains(&s.t_ms)) {
            *s = Probe { t_ms: s.t_ms, ..halt };
        }
        let neu = messen(&anfrage(proben.clone())).unwrap();
        let alt = messen_mit(&anfrage(proben), REGELN_FASSUNG_1).unwrap();
        let (pn, pa) = (neu.peak_vs_pre_flare_fpm.unwrap(), alt.peak_vs_pre_flare_fpm.unwrap());
        assert!(pa < -300.0, "Gegenprobe: Fassung 1 las die Spitze zu steil ({pa})");
        assert!((-250.0..=-230.0).contains(&pn), "Fassung 2 liest die geflogene Sinkrate ({pn})");
        assert_eq!(neu.vs_at_edge_fpm, alt.vs_at_edge_fpm, "die Sinkrate am Aufsetzpunkt bleibt");
        assert_eq!(neu.msfs.unwrap().flare_vs_source, "msfs_agl", "das Ende ist nicht beruehrt");
    }

    /// Pruefer-Fund 6: Die Fassung haengt an den Regeln.
    #[test]
    fn fassung_kommt_aus_den_regeln() {
        assert_eq!(messen_mit(&anfrage(sinkflug(-240.0)), REGELN_FASSUNG_1).unwrap().messung_fassung, 1);
        assert_eq!(messen(&anfrage(sinkflug(-240.0))).unwrap().messung_fassung, MESS_FASSUNG);
    }

    /// Pruefer-Fund 8: Die Reihenfolge der Proben aendert nichts.
    #[test]
    fn unsortierte_proben_rechnen_wie_sortierte() {
        for proben in [sinkflug(-240.0), dlh9901(false), dlh9901(true)] {
            let mut gemischt = proben.clone();
            gemischt.reverse();
            gemischt.swap(3, 40);
            for r in [REGELN, REGELN_FASSUNG_1] {
                assert_eq!(messen_mit(&anfrage(gemischt.clone()), r), messen_mit(&anfrage(proben.clone()), r));
            }
        }
    }

    /// Pruefer-Fund 4: Die Kantenzeit verschiebt nur die Zeitbasis der
    /// Gelaende-Geraden (Epoch-Sekunden wie in 3.0.1), nie die Sinkrate.
    #[test]
    fn kante_aendert_nur_die_zeitbasis_der_gelaendegeraden() {
        let mit_msl = |kante_ms: i64| {
            let proben = sinkflug(-240.0)
                .into_iter()
                .map(|mut s| {
                    s.msl_ft = Some(1500.0 + s.agl_ft + s.t_ms as f32 * 0.0005);
                    s
                })
                .collect();
            Anfrage { kante_ms, ..anfrage(proben) }
        };
        let relativ = messen(&mit_msl(0)).unwrap();
        let epoch = messen(&mit_msl(1_762_870_000_123)).unwrap();
        assert_eq!(relativ.vs_at_edge_fpm, epoch.vs_at_edge_fpm);
        let (a, b) = (relativ.vs_gelaende_fpm.unwrap(), epoch.vs_gelaende_fpm.unwrap());
        assert!((a - b).abs() < 0.5, "{a} {b}");
    }

    #[test]
    fn leere_oder_kaputte_anfrage_gibt_fehler() {
        let v: serde_json::Value = serde_json::from_str(&messen_json("{}")).unwrap();
        assert!(v["fehler"].as_str().unwrap().contains("ungueltig"));
        let leer = Anfrage { simulator: "Msfs2024".into(), proben: vec![], parameter: parameter(), kante_ms: 0 };
        let v: serde_json::Value = serde_json::from_str(&messen_json(&serde_json::to_string(&leer).unwrap())).unwrap();
        assert_eq!(v["fehler"], "keine Proben");
    }

    /// FLI 584 (EKVG 30, MSFS, 30.12.2026), echte Proben: Zeit, AGL, MSL,
    /// Sinkrate, Tempo, Breite − 62, Laenge + 7, am Boden.
    #[rustfmt::skip]
    const FLI584: &[(i64, f32, f32, f32, f32, f64, f64, bool)] = &[
        (-1288, 29.7161, 259.1674, -541.7, 131.867, 0.059503231, -0.260865490, false),
        (-1267, 28.6913, 258.4637, -541.8, 131.825, 0.059525344, -0.260955491, false),
        (-1247, 28.6913, 258.4637, -541.8, 131.825, 0.059525344, -0.260955491, false),
        (-1226, 28.6913, 258.4637, -541.8, 131.825, 0.059525344, -0.260955491, false),
        (-1206, 27.6531, 257.7667, -541.9, 131.784, 0.059547267, -0.261044689, false),
        (-1185, 27.6531, 257.7667, -541.9, 131.784, 0.059547267, -0.261044689, false),
        (-1164, 27.6531, 257.7667, -541.9, 131.784, 0.059547267, -0.261044689, false),
        (-1143, 27.6531, 257.7667, -541.9, 131.784, 0.059547267, -0.261044689, false),
        (-1123, 26.4760, 256.9896, -541.9, 131.737, 0.059571737, -0.261144213, false),
        (-1102, 26.4760, 256.9896, -541.9, 131.737, 0.059571737, -0.261144213, false),
        (-1081, 26.4760, 256.9896, -541.9, 131.737, 0.059571737, -0.261144213, false),
        (-1061, 26.4760, 256.9896, -541.9, 131.737, 0.059571737, -0.261144213, false),
        (-1040, 25.5729, 256.3940, -541.9, 131.701, 0.059590511, -0.261220537, false),
        (-1019, 25.5729, 256.3940, -541.9, 131.701, 0.059590511, -0.261220537, false),
        (-998, 25.5729, 256.3940, -541.9, 131.701, 0.059590511, -0.261220537, false),
        (-977, 24.6825, 255.8048, -541.9, 131.665, 0.059609106, -0.261296095, false),
        (-957, 24.6825, 255.8048, -541.9, 131.665, 0.059609106, -0.261296095, false),
        (-936, 24.6825, 255.8048, -541.9, 131.665, 0.059609106, -0.261296095, false),
        (-915, 24.6825, 255.8048, -541.9, 131.665, 0.059609106, -0.261296095, false),
        (-895, 23.4928, 255.0242, -541.9, 131.618, 0.059633787, -0.261396323, false),
        (-873, 23.4928, 255.0242, -541.9, 131.618, 0.059633787, -0.261396323, false),
        (-853, 23.4928, 255.0242, -541.9, 131.618, 0.059633787, -0.261396323, false),
        (-832, 23.4928, 255.0242, -541.9, 131.618, 0.059633787, -0.261396323, false),
        (-811, 22.5343, 254.3965, -541.9, 131.579, 0.059653675, -0.261477031, false),
        (-790, 22.5343, 254.3965, -541.9, 131.579, 0.059653675, -0.261477031, false),
        (-769, 22.5343, 254.3965, -541.9, 131.579, 0.059653675, -0.261477031, false),
        (-749, 21.4458, 253.6820, -541.8, 131.534, 0.059676364, -0.261569043, false),
        (-728, 21.4458, 253.6820, -541.8, 131.534, 0.059676364, -0.261569043, false),
        (-707, 21.4458, 253.6820, -541.8, 131.534, 0.059676364, -0.261569043, false),
        (-687, 21.4458, 253.6820, -541.8, 131.534, 0.059676364, -0.261569043, false),
        (-666, 21.4458, 253.6820, -541.8, 131.534, 0.059676364, -0.261569043, false),
        (-645, 19.9236, 252.6908, -541.6, 131.473, 0.059707950, -0.261697015, false),
        (-624, 19.9236, 252.6908, -541.6, 131.473, 0.059707950, -0.261697015, false),
        (-603, 19.9236, 252.6908, -541.6, 131.473, 0.059707950, -0.261697015, false),
        (-583, 19.9236, 252.6908, -541.6, 131.473, 0.059707950, -0.261697015, false),
        (-562, 19.9236, 252.6908, -541.6, 131.473, 0.059707950, -0.261697015, false),
        (-541, 18.8971, 252.0157, -541.5, 131.429, 0.059729555, -0.261784463, false),
        (-520, 18.8971, 252.0157, -541.5, 131.429, 0.059729555, -0.261784463, false),
        (-499, 18.8971, 252.0157, -541.5, 131.429, 0.059729555, -0.261784463, false),
        (-479, 18.8971, 252.0157, -541.5, 131.429, 0.059729555, -0.261784463, false),
        (-458, 17.6804, 251.2241, -541.3, 131.378, 0.059754963, -0.261887216, false),
        (-437, 17.6804, 251.2241, -541.3, 131.378, 0.059754963, -0.261887216, false),
        (-416, 17.6804, 251.2241, -541.3, 131.378, 0.059754963, -0.261887216, false),
        (-395, 16.7310, 250.5974, -541.2, 131.337, 0.059775146, -0.261968766, false),
        (-375, 16.7310, 250.5974, -541.2, 131.337, 0.059775146, -0.261968766, false),
        (-354, 16.7310, 250.5974, -541.2, 131.337, 0.059775146, -0.261968766, false),
        (-333, 16.7310, 250.5974, -541.2, 131.337, 0.059775146, -0.261968766, false),
        (-312, 15.8323, 250.0098, -541.2, 131.298, 0.059794147, -0.262045479, false),
        (-292, 15.8323, 250.0098, -541.2, 131.298, 0.059794147, -0.262045479, false),
        (-271, 15.8323, 250.0098, -541.2, 131.298, 0.059794147, -0.262045479, false),
        (-250, 15.8323, 250.0098, -541.2, 131.298, 0.059794147, -0.262045479, false),
        (-229, 15.8323, 250.0098, -541.2, 131.298, 0.059794147, -0.262045479, false),
        (-208, 14.7581, 249.3098, -541.0, 131.251, 0.059816895, -0.262137249, false),
        (-187, 14.7581, 249.3098, -541.0, 131.251, 0.059816895, -0.262137249, false),
        (-167, 14.7581, 249.3098, -541.0, 131.251, 0.059816895, -0.262137249, false),
        (-145, 13.4701, 248.4585, -540.7, 131.193, 0.059844756, -0.262249536, false),
        (-125, 13.4701, 248.4585, -540.7, 131.193, 0.059844756, -0.262249536, false),
        (-104, 13.4701, 248.4585, -540.7, 131.193, 0.059844756, -0.262249536, false),
        (-83, 12.3423, 247.7223, -540.1, 131.140, 0.059869108, -0.262347578, false),
        (-62, 12.3423, 247.7223, -540.1, 131.140, 0.059869108, -0.262347578, false),
        (-41, 12.3423, 247.7223, -540.1, 131.140, 0.059869108, -0.262347578, false),
        (-21, 12.3423, 247.7223, -540.1, 131.140, 0.059869108, -0.262347578, false),
        (0, 11.5300, 247.1752, -539.4, 131.092, 0.059887428, -0.262421269, true),
        (21, 11.5300, 247.1752, -539.4, 131.092, 0.059887428, -0.262421269, true),
        (42, 11.5300, 247.1752, -539.4, 131.092, 0.059887428, -0.262421269, true),
        (63, 10.6958, 246.6462, -532.9, 130.951, 0.059908110, -0.262503862, true),
        (84, 10.6958, 246.6462, -532.9, 130.951, 0.059908110, -0.262503862, true),
        (105, 10.6958, 246.6462, -532.9, 130.951, 0.059908110, -0.262503862, true),
    ];

    fn fli584() -> Vec<Probe> {
        FLI584
            .iter()
            .map(|&(t_ms, agl_ft, msl, vs_fpm, gs, lat, lon, on_ground)| Probe {
                t_ms,
                vs_fpm,
                g_force: 1.0,
                on_ground,
                agl_ft,
                msl_ft: Some(msl),
                pitch_deg: 5.0,
                lat: Some(lat + 62.0),
                lon: Some(lon - 7.0),
                groundspeed_kt: Some(gs),
            })
            .collect()
    }

    /// Der Simulator meldete fuer diese Landung selbst −789 fpm.
    #[test]
    fn ungleichmaessig_empfangene_bilder_fli584() {
        let alt = messen_mit(&anfrage(fli584()), REGELN_FASSUNG_3).unwrap();
        assert!((-960.0..=-950.0).contains(&alt.vs_at_edge_fpm.unwrap()), "Gegenprobe: Fassung 3 las {:?}", alt.vs_at_edge_fpm);
        let neu = messen(&anfrage(fli584())).unwrap();
        assert!((neu.vs_at_edge_fpm.unwrap() + 789.0).abs() < 8.0, "{:?}", neu.vs_at_edge_fpm);
        assert_eq!(neu.vs_at_edge_quelle, "hoehenkurve");
        let (g, e) = (neu.vs_gelaende_fpm.unwrap(), neu.vs_eigensinken_fpm.unwrap());
        assert!((g + e - neu.vs_at_edge_fpm.unwrap()).abs() < 1.0, "die Aufteilung ergibt die Summe");
        assert!((-300.0..=-240.0).contains(&g), "2 % Bahnsteigung bei 131 kt sind rund −270 fpm ({g})");
    }

    /// Sinkflug mit `fpm` nach Osten mit 130 kt, ein Bild alle `bild_ms`,
    /// abgefragt alle 20 ms; jedes Bild kommt um `verspaetung(nr)` spaeter an.
    fn mit_weg(fpm: f32, bild_ms: i64, lon0: f64, verspaetung: impl Fn(i64) -> i64) -> Vec<Probe> {
        let bild = |t: i64| {
            let m = 130.0 * 0.514_444 * t as f64 / 1000.0;
            let lon = lon0 + m / (111_194.9 * 48.0_f64.to_radians().cos());
            Probe {
                vs_fpm: fpm,
                g_force: 1.0,
                on_ground: t >= 0,
                agl_ft: (fpm as f64 / 60_000.0 * t.min(0) as f64) as f32,
                pitch_deg: 2.0,
                lat: Some(48.0),
                lon: Some((lon + 540.0).rem_euclid(360.0) - 180.0),
                groundspeed_kt: Some(130.0),
                ..Default::default()
            }
        };
        (-125_i64..=20)
            .map(|k| {
                let t_ms = k * 20;
                let mut nr = t_ms.div_euclid(bild_ms);
                while nr * bild_ms + verspaetung(nr) > t_ms {
                    nr -= 1;
                }
                Probe { t_ms, ..bild(nr * bild_ms) }
            })
            .collect()
    }

    #[test]
    fn streckenuhr_liest_bei_ruckelndem_empfang_die_geflogene_sinkrate() {
        // Vier Bilder kommen zu spaet, das letzte vor der Kante puenktlich.
        for lon0 in [11.0, 180.0] {
            let proben = mit_weg(-400.0, 80, lon0, |nr| match nr {
                -5 | -2 => 40,
                -4 | -3 => 60,
                _ => 0,
            });
            let alt = messen_mit(&anfrage(proben.clone()), REGELN_FASSUNG_3).unwrap().vs_at_edge_fpm.unwrap();
            assert!((alt + 400.0).abs() > 40.0, "Gegenprobe: Empfangszeit liest falsch ({alt})");
            let neu = messen(&anfrage(proben)).unwrap().vs_at_edge_fpm.unwrap();
            assert!((neu + 400.0).abs() < 5.0, "Laenge {lon0}: {neu}");
        }
    }

    #[test]
    fn wenige_bilder_verlaengern_das_fenster_bis_zur_grenze() {
        // 5 Bilder/s: nur eines im festen Fenster.
        let proben = mit_weg(-400.0, 200, 11.0, |_| 0);
        assert_eq!(messen_mit(&anfrage(proben.clone()), REGELN_FASSUNG_3).unwrap().vs_at_edge_quelle, "simvar_fallback");
        let neu = messen(&anfrage(proben)).unwrap();
        assert_eq!(neu.vs_at_edge_quelle, "hoehenkurve");
        assert!((neu.vs_at_edge_fpm.unwrap() + 400.0).abs() < 5.0, "{:?}", neu.vs_at_edge_fpm);
        // 2 Bilder/s: auch bis 700 ms reicht es nicht, das Instrument bleibt.
        let zu_wenig = messen(&anfrage(mit_weg(-400.0, 500, 11.0, |_| 0))).unwrap();
        assert_eq!(zu_wenig.vs_at_edge_quelle, "simvar_fallback");
    }

    #[test]
    fn verlaengertes_fenster_endet_am_frueheren_bodenkontakt() {
        let mut proben = mit_weg(-400.0, 200, 11.0, |_| 0);
        for s in proben.iter_mut().filter(|s| (-420..-380).contains(&s.t_ms)) {
            s.on_ground = true;
        }
        assert_eq!(messen(&anfrage(proben)).unwrap().vs_at_edge_quelle, "simvar_fallback");
    }

    /// Ohne brauchbare Position rechnet Fassung 4 genau wie Fassung 3.
    #[test]
    fn ohne_brauchbare_position_gilt_die_empfangszeit() {
        let mut kaputt: Vec<Vec<Probe>> = vec![fli584(); 5];
        kaputt[0].iter_mut().for_each(|s| s.lat = None);
        kaputt[1].iter_mut().for_each(|s| s.lon = Some(f64::NAN));
        kaputt[2].iter_mut().for_each(|s| s.groundspeed_kt = Some(10.0));
        let ort = (kaputt[3][0].lat, kaputt[3][0].lon);
        kaputt[3].iter_mut().for_each(|s| (s.lat, s.lon) = ort); // Position steht
        kaputt[4].iter_mut().filter(|s| s.t_ms < -200).for_each(|s| s.lat = s.lat.map(|x| x + 0.01)); // Versatz 1,1 km
        for (i, proben) in kaputt.into_iter().enumerate() {
            let neu = messen(&anfrage(proben.clone())).unwrap();
            let alt = messen_mit(&anfrage(proben), REGELN_FASSUNG_3).unwrap();
            assert_eq!(Messung { messung_fassung: 3, ..neu }, alt, "Fall {i}");
        }
    }

    /// So kommt die Probe vom Client (alle Kanaele des Aufsetzfensters).
    #[test]
    fn position_kommt_ueber_die_json_schnittstelle_an() {
        let a = anfrage(fli584());
        let v: Messung = serde_json::from_str(&messen_json(&serde_json::to_string(&a).unwrap())).unwrap();
        assert!((v.vs_at_edge_fpm.unwrap() + 789.0).abs() < 8.0, "{:?}", v.vs_at_edge_fpm);
    }

    /// Landung mit bekannter Wahrheit: `v0` fpm am Kontakt, `dv` fpm/s davor,
    /// ein Sim-Bild alle `bild_ms`. `empfang` macht aus Sim-Zeit Empfangszeit;
    /// der Abtaster liest alle 20 ms das zuletzt empfangene Bild.
    fn fallstrick(v0: f64, dv: f64, bild_ms: i64, empfang: impl Fn(i64) -> i64) -> Vec<Probe> {
        let bilder: Vec<(i64, Probe)> = (-4000 / bild_ms..=800 / bild_ms)
            .map(|k| {
                let sim = k * bild_ms;
                let t = sim as f64 / 1000.0;
                let v = v0 + dv * t;
                let agl = if sim < 0 { 12.0 + (v0 * t + dv * t * t / 2.0) / 60.0 } else { 12.0 };
                (empfang(sim), Probe {
                    vs_fpm: v as f32, g_force: 1.0, on_ground: sim >= 0, agl_ft: agl as f32, pitch_deg: 4.0,
                    lat: Some(50.0 + 70.0 * t / 111_194.9), lon: Some(8.0), groundspeed_kt: Some((70.0 / 0.514_444) as f32),
                    ..Default::default()
                })
            })
            .collect();
        let kante = bilder.iter().find(|b| b.1.on_ground).unwrap().0;
        (-3500_i64..=700)
            .step_by(20)
            .filter_map(|t| bilder.iter().rev().find(|b| b.0 - kante <= t).map(|b| Probe { t_ms: t, ..b.1 }))
            .collect()
    }

    /// Jeder bekannte Stoerfall gegen die geflogene Sinkrate (FLI 584,
    /// DLH 9901, vrNEVnl). Die Gerade liest die Mitte ihres Fensters, daher
    /// der Spielraum fuer `dv`.
    #[test]
    fn fallstricke_lesen_die_geflogene_sinkrate() {
        let zufall = |sim: i64, bis: i64| (sim.wrapping_mul(7_919).wrapping_add(104_729)).rem_euclid(bis.max(1));
        for v0 in [-90.0, -240.0, -420.0, -780.0] {
            for dv in [-60.0, 0.0, 90.0] {
                for bild_ms in [16, 33, 50, 80, 125, 200] {
                    let faelle: Vec<(&str, Vec<Probe>)> = vec![
                        ("glatt", fallstrick(v0, dv, bild_ms, |s| s)),
                        ("Empfang zittert", fallstrick(v0, dv, bild_ms, |s| s + zufall(s, 90))),
                        ("Bild steht vor dem Kontakt", fallstrick(v0, dv, bild_ms, |s| if (-450..-20).contains(&s) { s.max(-20) } else { s })),
                        ("Stau, dann Schwall", fallstrick(v0, dv, bild_ms, |s| if (-900..-300).contains(&s) { -300 } else { s })),
                        ("Simulator laeuft langsamer", fallstrick(v0, dv, bild_ms, |s| s * 14 / 10)),
                        ("Simulator holt auf", fallstrick(v0, dv, bild_ms, |s| s * 7 / 10)),
                    ];
                    for (name, proben) in faelle {
                        let m = messen(&anfrage(proben)).unwrap();
                        let vs = m.vs_at_edge_fpm.unwrap() as f64;
                        let spielraum = 12.0 + dv.abs() * 0.5;
                        assert!((vs - v0).abs() <= spielraum, "{name}: v0 {v0}, dv {dv}, Bild {bild_ms} ms: {vs}");
                        // Steht das Bild, bleiben ab 125 ms Bildabstand teils
                        // nur zwei Bilder: Dann traegt das Instrument.
                        let zu_wenig = matches!(name, "Bild steht vor dem Kontakt" | "Stau, dann Schwall") && bild_ms >= 125;
                        assert!(zu_wenig || m.vs_at_edge_quelle == "hoehenkurve", "{name}, {bild_ms} ms: {}", m.vs_at_edge_quelle);
                    }
                }
            }
        }
    }

    /// Steht nur die Hoehe, waehrend das Flugzeug weiterfliegt, ist der
    /// Hoehenkanal kaputt: Dann traegt das Instrument, nie die zu weiche Kurve.
    #[test]
    fn stehende_hoehe_bei_laufender_position_liest_das_instrument() {
        let mut proben = fallstrick(-420.0, 0.0, 20, |s| s);
        let stand = proben.iter().find(|p| p.t_ms == -260).unwrap().agl_ft;
        proben.iter_mut().filter(|p| (-260..0).contains(&p.t_ms)).for_each(|p| p.agl_ft = stand);
        let m = messen(&anfrage(proben)).unwrap();
        assert_eq!(m.vs_at_edge_quelle, "simvar_fallback");
        assert!((m.vs_at_edge_fpm.unwrap() + 420.0).abs() < 2.0);
    }

    /// Ein Versetzen im Simulator (Sprung um 5 km) macht die Strecke
    /// unbrauchbar: Es gilt die Empfangszeit wie in Fassung 3.
    #[test]
    fn versetzen_schaltet_die_streckenuhr_ab() {
        let mut proben = fallstrick(-300.0, 0.0, 33, |s| s);
        proben.iter_mut().filter(|p| p.t_ms < -200).for_each(|p| p.lat = p.lat.map(|l| l + 0.05));
        let a = anfrage(proben);
        let (neu, alt) = (messen(&a).unwrap(), messen_mit(&a, REGELN_FASSUNG_3).unwrap());
        assert_eq!(neu.vs_at_edge_fpm, alt.vs_at_edge_fpm);
    }

    /// UAE 159: Faengt der Pilot in der Bildluecke ab, zaehlt der Kontakt mit.
    #[test]
    fn luecke_vor_dem_kontakt_rechnet_bis_zum_kontakt() {
        // Der letzte Weg kam erst mit dem Kontaktbild an.
        let mut proben = fallstrick(-200.0, 550.0, 40, |s| s);
        let stand = *proben.iter().find(|p| p.t_ms == -400).unwrap();
        proben.iter_mut().filter(|p| (-400..0).contains(&p.t_ms)).for_each(|p| *p = Probe { t_ms: p.t_ms, ..stand });
        let m = messen(&anfrage(proben)).unwrap();
        // Beginn der Luecke −420 fpm, Kontakt −200; davor noch steiler.
        let vs = m.vs_at_edge_fpm.unwrap();
        assert_eq!(m.vs_at_edge_quelle, "hoehenkurve");
        assert!((-420.0..=-200.0).contains(&vs), "{vs}");
    }

    /// Pruefer-Befund 2: 600 fpm bis zuletzt, in der Luecke aufgesetzt. Die
    /// Gerade bis zum Kontaktbild laese rund −280.
    #[test]
    fn kontakt_mitten_in_der_luecke_liest_das_instrument() {
        let mut proben = fallstrick(-600.0, 0.0, 100, |t| t);
        proben.retain(|s| s.on_ground || s.t_ms < -200);
        for s in proben.iter_mut().filter(|s| !s.on_ground) {
            s.agl_ft -= 2.5;
        }
        let m = messen(&anfrage(proben)).unwrap();
        assert_eq!(m.vs_at_edge_quelle, "simvar_fallback", "{m:?}");
        assert!(m.vs_at_edge_fpm.unwrap() < -550.0, "{m:?}");
    }

    /// Pruefer-Befund 1: Das Abfang-Ende rechnet auf den Lesungen, die
    /// Streckenuhr aendert daran nichts.
    #[test]
    fn abfangen_unveraendert_durch_die_streckenuhr() {
        let abfang = |m: Messung| (m.peak_vs_pre_flare_fpm, m.vs_at_flare_end_fpm, m.flare_reduction_fpm, m.flare_dvs_dt_fpm_per_sec, m.flare_quality_score, m.flare_detected, m.msfs);
        for bild_ms in [30, 60, 80, 100] {
            let a = anfrage(fallstrick(-300.0, 100.0, bild_ms, |t| t));
            let (neu, alt) = (messen(&a).unwrap(), messen_mit(&a, REGELN_FASSUNG_3).unwrap());
            assert_eq!(abfang(neu), abfang(alt), "{bild_ms} ms");
        }
    }

    /// Ein stehendes Bild wird vielfach gelesen und zaehlt trotzdem einmal.
    #[test]
    fn ein_bild_eine_stimme() {
        let einmal = fallstrick(-300.0, 90.0, 50, |s| s);
        let mut vielfach = Vec::new();
        for p in &einmal {
            vielfach.push(*p);
            if (-300..-240).contains(&p.t_ms) {
                vielfach.extend(std::iter::repeat_n(*p, 30));
            }
        }
        let (a, b) = (messen(&anfrage(einmal)).unwrap(), messen(&anfrage(vielfach)).unwrap());
        assert_eq!(a.vs_at_edge_fpm, b.vs_at_edge_fpm);
    }
}
