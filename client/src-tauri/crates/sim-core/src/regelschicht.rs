//! Regelschicht (Faehigkeit `flugzeugregeln-1`): Flugzeugprofile, Schalter und
//! Anzeigen kommen als Programm mit der Generation (`module/regeln.wasm`),
//! nicht mit dem Client.
//!
//! Hier steht nur die Schnittstelle: was das Modul bekommt ([`Eingabe`]), was
//! es liefert ([`Ausgabe`]), welche Quellen es lesen darf ([`Quelle`]) und wie
//! seine Korrekturen in den [`SimSnapshot`] kommen ([`anwenden`]). Das Modul
//! selbst laeuft in der App (`regelwerk.rs`), die Adapter rufen es ueber
//! [`Regelwerk`] am ENDE von `snapshot()` — also auch nach dem PMDG-SDK.
//!
//! Grenzen: Das Modul liest nur. Bewegung, Lage, Position, Aufsetzwerte und
//! Zeit sind gesperrt ([`GESPERRT`]): Was bei der Landung gemessen wird,
//! aendert keine Regel. Zustand und Art des Flugzeugs (Parkbremse,
//! Triebwerke, Muster, Fahrwerksart, Gewichte) sind mit Absicht setzbar, denn
//! genau das liest ein Profil falsch; die Flugphase und die Wahl der
//! Grenzwerte lesen diese Felder mit.
//!
//! Vertraeglichkeit: Neue Felder kommen hier nur als `#[serde(default)]`
//! dazu; Unbekanntes in der Ausgabe wird uebergangen, nie zum Fehler.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::SimSnapshot;

/// Fassung der Schnittstelle; steht in jeder [`Eingabe`].
pub const SCHNITTSTELLE: u32 = 1;

/// Hoechstens so viele Quellen je Flugzeug (SimConnect: 1000 je Definition).
pub const QUELLEN_MAX: usize = 800;
/// X-Plane: Laenge aller Texte zusammen. Ohne Plugin ist jedes Byte ein
/// eigenes Abo; mit den Quellen bleibt es unter den 8192 Namen des Plugins.
pub const TEXTLAENGE_MAX: usize = 4096;
/// Hoechstens so viele freie Anzeigen je Flugzeug.
pub const ANZEIGEN_MAX: usize = 200;
/// Groesster Block einer Hersteller-Schnittstelle (Grenze von SimConnect).
pub const KLIENTDATEN_MAX: u32 = 8192;

macro_rules! gesperrt {
    ($($feld:ident,)*) => {
        /// Felder, die eine Regel nie setzt: die Messwerte von Bewegung, Lage,
        /// Position und Aufsetzen, und was der Client selbst stempelt.
        pub const GESPERRT: &[&str] = &[$(stringify!($feld),)*];

        /// Sie bleiben Bit fuer Bit die des Adapters, auch wenn der Weg ueber
        /// JSON sie veraendern wuerde.
        fn messwerte_behalten(neu: &mut SimSnapshot, alt: SimSnapshot) {
            $(neu.$feld = alt.$feld;)*
        }
    };
}

gesperrt! {
    timestamp,
    lat,
    lon,
    altitude_msl_ft,
    altitude_agl_ft,
    altitude_indicated_ft,
    altitude_pressure_ft,
    altitude_true_ft,
    heading_deg_true,
    heading_deg_magnetic,
    pitch_deg,
    bank_deg,
    vertical_speed_fpm,
    vertical_speed_raw_fpm,
    velocity_body_x_fps,
    velocity_body_z_fps,
    groundspeed_kt,
    indicated_airspeed_kt,
    true_airspeed_kt,
    mach,
    aircraft_wind_x_kt,
    aircraft_wind_z_kt,
    wind_direction_deg,
    wind_speed_kt,
    g_force,
    g_semibody,
    on_ground,
    contact_point_on_ground,
    gear_normal_force_n,
    crashed,
    crash_source,
    paused,
    slew_mode,
    simulation_rate,
    sim_bildrate_hz,
    sim_zeit_utc,
    simulator,
    sim_version,
    touchdown_vs_fpm,
    touchdown_pitch_deg,
    touchdown_bank_deg,
    touchdown_heading_mag_deg,
    touchdown_lat,
    touchdown_lon,
    shadow_phase,
    shadow_segment,
    cockpit_rohwerte,
    freie_anzeigen,
    regelstand,
}

/// Setzbare Felder, die leer nicht im JSON stehen (`skip_serializing_if`).
const LEER_UNSICHTBAR: &[&str] = &["aircraft_ui_name", "engine_signals"];

fn einheit_zahl() -> String {
    "Number".into()
}

/// Eine Quelle, die das Modul lesen will. `id` waehlt das Modul; unter ihr
/// kommt der Wert in [`Eingabe::werte`] zurueck.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "art", rename_all = "snake_case")]
pub enum Quelle {
    /// MSFS: `L:NAME` oder Standard-SimVar (`A:` davor ist erlaubt).
    Var {
        id: String,
        name: String,
        #[serde(default = "einheit_zahl")]
        einheit: String,
        /// Text-SimVar (256 Zeichen); die Einheit entfaellt.
        #[serde(default)]
        text: bool,
    },
    /// MSFS 2024: Input-Event (`B:` davor ist erlaubt).
    Event { id: String, name: String },
    /// Hersteller-Schnittstelle ueber SimConnect-ClientData (z. B. PMDG-SDK):
    /// ein Wert an fester Stelle im Datenblock.
    Klientdaten {
        id: String,
        bereich: String,
        /// Groesse des ganzen Blocks in Byte.
        groesse: u32,
        stelle: u32,
        typ: Zahltyp,
        /// Nur `text`: Laenge in Byte.
        #[serde(default)]
        laenge: u32,
    },
    /// X-Plane-Dataref, auch `name[3]`. `text` = Laenge eines Byte-Felds.
    Dataref {
        id: String,
        name: String,
        #[serde(default)]
        text: Option<u16>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Zahltyp {
    U8,
    I8,
    U16,
    I16,
    U32,
    I32,
    F32,
    F64,
    Text,
}

impl Zahltyp {
    fn breite(self, laenge: u32) -> usize {
        match self {
            Zahltyp::U8 | Zahltyp::I8 => 1,
            Zahltyp::U16 | Zahltyp::I16 => 2,
            Zahltyp::U32 | Zahltyp::I32 | Zahltyp::F32 => 4,
            Zahltyp::F64 => 8,
            Zahltyp::Text => laenge as usize,
        }
    }

    /// Wert an `stelle`; ausserhalb des Blocks oder nicht endlich = keiner.
    pub fn lesen(self, block: &[u8], stelle: u32, laenge: u32) -> Option<Wert> {
        let ab = stelle as usize;
        let b = block.get(ab..ab.checked_add(self.breite(laenge))?)?;
        let z = match self {
            Zahltyp::U8 => f64::from(b[0]),
            Zahltyp::I8 => f64::from(b[0] as i8),
            Zahltyp::U16 => f64::from(u16::from_le_bytes(b.try_into().ok()?)),
            Zahltyp::I16 => f64::from(i16::from_le_bytes(b.try_into().ok()?)),
            Zahltyp::U32 => f64::from(u32::from_le_bytes(b.try_into().ok()?)),
            Zahltyp::I32 => f64::from(i32::from_le_bytes(b.try_into().ok()?)),
            Zahltyp::F32 => f64::from(f32::from_le_bytes(b.try_into().ok()?)),
            Zahltyp::F64 => f64::from_le_bytes(b.try_into().ok()?),
            Zahltyp::Text => return Some(Wert::Text(text_bis_null(b))),
        };
        z.is_finite().then_some(Wert::Zahl(z))
    }
}

/// Bytes bis zum ersten NUL als Text.
pub fn text_bis_null(b: &[u8]) -> String {
    let ende = b.iter().position(|c| *c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..ende]).trim().to_string()
}

impl Quelle {
    pub fn id(&self) -> &str {
        match self {
            Quelle::Var { id, .. } | Quelle::Event { id, .. } | Quelle::Klientdaten { id, .. } | Quelle::Dataref { id, .. } => id,
        }
    }

    /// Lesbar? Leere Namen, NUL-Zeichen und Bloecke ueber der Grenze nicht.
    fn gueltig(&self) -> bool {
        let name_gut = |n: &str| !n.trim().is_empty() && n.len() < 256 && !n.contains('\0');
        !self.id().is_empty()
            && match self {
                Quelle::Var { name, einheit, .. } => name_gut(name) && name_gut(einheit),
                Quelle::Event { name, .. } => name_gut(name),
                Quelle::Dataref { name, text, .. } => name_gut(name) && text.is_none_or(|n| (1..=512).contains(&n)),
                Quelle::Klientdaten { bereich, groesse, stelle, typ, laenge, .. } => {
                    name_gut(bereich)
                        && (1..=KLIENTDATEN_MAX).contains(groesse)
                        && (*typ != Zahltyp::Text || *laenge > 0)
                        && u64::from(*stelle) + typ.breite(*laenge) as u64 <= u64::from(*groesse)
                }
            }
    }
}

/// Wert einer Quelle oder einer freien Anzeige.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Wert {
    Schalter(bool),
    Zahl(f64),
    Text(String),
}

/// Woran das Modul das Flugzeug erkennt.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flugzeug {
    #[serde(default)]
    pub titel: Option<String>,
    #[serde(default)]
    pub ui_name: Option<String>,
    #[serde(default)]
    pub icao: Option<String>,
    #[serde(default)]
    pub kennzeichen: Option<String>,
    /// MSFS: `aircraft.cfg`-Pfad; X-Plane: Pfad der `.acf`.
    #[serde(default)]
    pub pfad: Option<String>,
    /// Eingebautes Profil, das der Client erkannt hat, wie im Flugprotokoll
    /// (`fenix_a320`, `ini_a350`; `default` = keins).
    #[serde(default)]
    pub profil: String,
}

/// Ein Takt fuer das Modul.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Eingabe {
    #[serde(default)]
    pub schnittstelle: u32,
    /// Erster Takt dieses Flugzeugs (frische Modulinstanz).
    #[serde(default)]
    pub neu: bool,
    /// Millisekunden seit Epoche — das Modul hat keine eigene Uhr.
    #[serde(default)]
    pub jetzt_ms: i64,
    /// Wie `SimSnapshot::simulator`.
    #[serde(default)]
    pub sim: String,
    #[serde(default)]
    pub flugzeug: Flugzeug,
    /// Flugphase, wenn ein Flug laeuft (`FlightPhase`).
    #[serde(default)]
    pub phase: Option<String>,
    /// Die mit [`Ausgabe::braucht`] bestellten Felder des Snapshots, so wie
    /// die eingebaute Logik sie liefert (vor den Regeln).
    #[serde(default)]
    pub felder: Map<String, Value>,
    /// Werte der bestellten Quellen; fehlt eine, hat der Simulator sie (noch)
    /// nicht geliefert.
    #[serde(default)]
    pub werte: BTreeMap<String, Wert>,
    /// X-Plane ohne Plugin: Diese Quellen liefern Werte, aber ob es sie
    /// gibt, ist nicht bestaetigt (ein fehlender Dataref kommt als 0).
    #[serde(default)]
    pub unbestaetigt: BTreeSet<String>,
}

/// Eine Anzeige, die der Client noch nicht kennt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Anzeige {
    pub id: String,
    /// Sprache → Name (`de`, `en`, `it`).
    #[serde(default)]
    pub name: BTreeMap<String, String>,
    /// Gruppe im Telemetrie-Monitor (`licht`, `systeme` …).
    #[serde(default)]
    pub gruppe: String,
    #[serde(default)]
    pub einheit: String,
    #[serde(default)]
    pub stellen: u8,
    #[serde(default)]
    pub art: AnzeigeArt,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnzeigeArt {
    #[default]
    Zahl,
    Schalter,
    Text,
}

/// Zeile im Flugprotokoll des Piloten.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meldung {
    pub text: String,
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(default)]
    pub warnung: bool,
    /// Textschluessel aus `texte/*.json` derselben Generation; dann sieht
    /// jeder Pilot die Zeile in seiner Sprache, `text` ist der Rueckfall.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schluessel: Option<String>,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub werte: Map<String, Value>,
}

/// Antwort des Moduls auf einen Takt. `None` bei `quellen`, `braucht`,
/// `anzeigen` und `takt_ms` heisst „wie bisher“.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Ausgabe {
    /// Name der greifenden Regeln (Diagnose, Flugprotokoll).
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "einzeln", skip_serializing_if = "Option::is_none")]
    pub quellen: Option<Vec<Quelle>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub braucht: Option<Vec<String>>,
    #[serde(default, deserialize_with = "einzeln", skip_serializing_if = "Option::is_none")]
    pub anzeigen: Option<Vec<Anzeige>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub takt_ms: Option<u32>,
    /// Snapshot-Feld → Wert; `null` = unbekannt. `pmdg.feld` greift in den
    /// PMDG-Teil. Was hier fehlt, bleibt, wie die eingebaute Logik es liest.
    #[serde(default)]
    pub felder: Map<String, Value>,
    /// Freie Anzeige → Wert; fehlt sie, ist der Wert unbekannt.
    #[serde(default)]
    pub werte: BTreeMap<String, Wert>,
    #[serde(default)]
    pub meldungen: Vec<Meldung>,
}

/// Liste, bei der ein unlesbarer Eintrag (z. B. eine Quellenart, die dieser
/// Client noch nicht kennt) nur sich selbst kostet.
fn einzeln<'de, D, T>(d: D) -> Result<Option<Vec<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let roh: Option<Vec<Value>> = Option::deserialize(d)?;
    Ok(roh.map(|l| {
        l.into_iter()
            .filter_map(|v| match serde_json::from_value(v.clone()) {
                Ok(t) => Some(t),
                Err(e) => {
                    tracing::warn!(eintrag = %v, error = %e, "Flugzeugregeln: Eintrag uebergangen");
                    None
                }
            })
            .collect()
    }))
}

/// Quellen saeubern: Unlesbares und doppelte Kennungen raus, gedeckelt.
pub fn quellen_pruefen(q: Vec<Quelle>) -> Vec<Quelle> {
    let mut ids = BTreeSet::new();
    let mut text = 0;
    q.into_iter()
        .filter(|q| {
            let laenge = if let Quelle::Dataref { text: Some(n), .. } = q { usize::from(*n) } else { 0 };
            let gut = q.gueltig() && text + laenge <= TEXTLAENGE_MAX && ids.insert(q.id().to_string());
            if gut {
                text += laenge;
            }
            if !gut {
                tracing::warn!(quelle = ?q, "Flugzeugregeln: Quelle uebergangen");
            }
            gut
        })
        .take(QUELLEN_MAX)
        .collect()
}

/// Was die Regeln zum Snapshot beitragen: fuer Monitor und Flug-Log.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Regelstand {
    #[serde(default)]
    pub name: Option<String>,
    /// `paket` oder `eingebaut`.
    #[serde(default)]
    pub weg: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub anzeigen: Vec<Anzeige>,
}

/// Was der Adapter einem Snapshot mitgibt.
#[derive(Debug, Clone, Default)]
pub struct Umfeld {
    pub pfad: Option<String>,
    /// Zaehlt jedes Laden eines Flugzeugs und jede Verbindung: ein neuer
    /// Stand beginnt die Regeln von vorn, auch bei gleichem Flugzeug.
    pub lauf: u64,
    pub werte: BTreeMap<String, Wert>,
    pub unbestaetigt: BTreeSet<String>,
}

/// Das laufende Regelwerk (App). `schritt` darf nie warten: Er legt den
/// Snapshot zur Berechnung ab, wendet das letzte Ergebnis an und nennt die
/// Quellen, die der Adapter jetzt lesen soll.
pub trait Regelwerk: Send + Sync {
    fn schritt(&self, snap: &mut SimSnapshot, umfeld: Umfeld) -> Arc<Vec<Quelle>>;
}

/// Naechste Laufnummer fuer [`Umfeld::lauf`]: steigt ueber alle Adapter und
/// Verbindungen des Programms.
pub fn neuer_lauf() -> u64 {
    static LAUF: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    LAUF.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
}

static REGELWERK: OnceLock<Box<dyn Regelwerk>> = OnceLock::new();

/// Beim Start genau einmal; ohne Aufruf (Tests) laeuft alles ohne Regeln.
pub fn setzen(r: Box<dyn Regelwerk>) -> bool {
    REGELWERK.set(r).is_ok()
}

pub fn regelwerk() -> Option<&'static dyn Regelwerk> {
    REGELWERK.get().map(|b| b.as_ref())
}

/// `felder` in den Snapshot uebernehmen. Liefert die Namen, die nicht gingen
/// (gesperrt, unbekannt, falscher Typ); alle anderen gelten trotzdem.
pub fn anwenden(snap: &mut SimSnapshot, felder: &Map<String, Value>) -> Vec<String> {
    let mut abgelehnt = Vec::new();
    if felder.is_empty() {
        return abgelehnt;
    }
    let Some(grund) = als_objekt(snap) else {
        return felder.keys().cloned().collect();
    };
    let mut neu = grund.clone();
    let mut gesetzt = Vec::new();
    for (name, wert) in felder {
        if einsetzen(&mut neu, name, wert) {
            gesetzt.push((name, wert));
        } else {
            abgelehnt.push(name.clone());
        }
    }
    if let Ok(s) = serde_json::from_value::<SimSnapshot>(Value::Object(neu)) {
        uebernehmen(snap, s);
        return abgelehnt;
    }
    // Ein Wert passt nicht: einzeln, damit er nur sich selbst kostet.
    let mut stand = grund;
    for (name, wert) in gesetzt {
        let mut probe = stand.clone();
        einsetzen(&mut probe, name, wert);
        match serde_json::from_value::<SimSnapshot>(Value::Object(probe.clone())) {
            Ok(_) => stand = probe,
            Err(_) => abgelehnt.push(name.clone()),
        }
    }
    if let Ok(s) = serde_json::from_value::<SimSnapshot>(Value::Object(stand)) {
        uebernehmen(snap, s);
    }
    abgelehnt
}

fn uebernehmen(snap: &mut SimSnapshot, neu: SimSnapshot) {
    let alt = std::mem::replace(snap, neu);
    messwerte_behalten(snap, alt);
}

/// Der Snapshot als JSON-Objekt. Eine nicht endliche Zahl steht dort als
/// `null`; wo das Feld nicht leer sein darf, kommt der Vorgabewert hinein,
/// sonst scheiterten an ihr alle Regeln.
pub fn als_objekt(snap: &SimSnapshot) -> Option<Map<String, Value>> {
    static VORGABE: OnceLock<Map<String, Value>> = OnceLock::new();
    let objekt = |s: &SimSnapshot| match serde_json::to_value(s) {
        Ok(Value::Object(o)) => Some(o),
        _ => None,
    };
    let mut o = objekt(snap)?;
    let vorgabe = VORGABE.get_or_init(|| objekt(&SimSnapshot::default()).unwrap_or_default());
    for (k, v) in o.iter_mut().filter(|(_, v)| v.is_null()) {
        if let Some(d) = vorgabe.get(k) {
            v.clone_from(d);
        }
    }
    Some(o)
}

fn einsetzen(ziel: &mut Map<String, Value>, name: &str, wert: &Value) -> bool {
    if GESPERRT.contains(&name) {
        return false;
    }
    let (ziel, feld) = match name.split_once('.') {
        None => (ziel, name),
        Some((teil, feld)) => match ziel.get_mut(teil).and_then(Value::as_object_mut) {
            Some(o) if !GESPERRT.contains(&teil) => (o, feld),
            _ => return false,
        },
    };
    match ziel.get_mut(feld) {
        Some(v) => {
            *v = wert.clone();
            true
        }
        None if LEER_UNSICHTBAR.contains(&name) => {
            ziel.insert(feld.to_string(), wert.clone());
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Eine nicht endliche Messung legt die Regeln nicht lahm und bleibt
    /// selbst, wie der Adapter sie liefert.
    #[test]
    fn nicht_endliche_messung_haelt_nichts_auf() {
        let mut s = SimSnapshot { pitch_deg: f32::NAN, ..Default::default() };
        assert!(anwenden(&mut s, &felder(json!({"apu_running": true}))).is_empty());
        assert_eq!(s.apu_running, Some(true));
        assert!(s.pitch_deg.is_nan());
    }
    use crate::AircraftProfile;
    use serde_json::json;

    fn felder(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn setzt_felder_und_unbekannt_statt_null() {
        let mut s = SimSnapshot { apu_pct_rpm: Some(0.0), autobrake: Some("OFF".into()), ..Default::default() };
        let ab = anwenden(&mut s, &felder(json!({"apu_pct_rpm": null, "apu_running": true, "autobrake": "MED", "engines_running": 2, "eng_n1_pct": [80.5, 81.0], "aircraft_profile": "Pmdg737"})));
        assert_eq!((s.apu_pct_rpm, s.apu_running, s.autobrake.as_deref(), s.engines_running), (None, Some(true), Some("MED"), 2));
        assert_eq!(s.eng_n1_pct, Some(vec![80.5, 81.0]));
        // Ein Profilname, den es nicht gibt, kostet nur sich selbst.
        assert_eq!(ab, vec!["aircraft_profile".to_string()]);
        assert_eq!(s.aircraft_profile, AircraftProfile::Default);
    }

    /// Jedes gesperrte Feld gibt es wirklich (sonst schuetzt die Liste nichts)
    /// und keines laesst sich setzen.
    #[test]
    fn messwerte_sind_gesperrt() {
        let grund = format!("{:?}", SimSnapshot::default());
        for f in GESPERRT.iter().chain(LEER_UNSICHTBAR) {
            assert!(grund.contains(&format!(" {f}: ")), "{f} gibt es im Snapshot nicht");
        }
        for f in GESPERRT {
            let mut s = SimSnapshot::default();
            let mut m = Map::new();
            m.insert((*f).into(), json!(1));
            assert_eq!(anwenden(&mut s, &m), vec![f.to_string()]);
        }
    }

    /// Der Weg ueber JSON aendert an Messwerten nichts, auch bei krummen
    /// Zahlen und Zeiten.
    #[test]
    fn messwerte_bleiben_bitgleich() {
        let s0 = SimSnapshot {
            timestamp: chrono::Utc::now(),
            lat: 50.033_333_333_333_33,
            lon: -8.570_456_789_012_345,
            altitude_agl_ft: 1.0 / 3.0,
            vertical_speed_fpm: -123.456_79,
            g_force: 1.234_567_9,
            on_ground: true,
            touchdown_vs_fpm: Some(-0.1),
            ..Default::default()
        };
        let mut s = s0.clone();
        assert!(anwenden(&mut s, &felder(json!({"light_nav": true}))).is_empty());
        assert_eq!(s.light_nav, Some(true));
        s.light_nav = None;
        assert_eq!(format!("{s:?}"), format!("{s0:?}"));
    }

    #[test]
    fn unbekanntes_feld_und_pmdg_teil() {
        let mut s = SimSnapshot::default();
        assert_eq!(anwenden(&mut s, &felder(json!({"gibt_es_nicht": 1, "pmdg.ap_engaged": true}))), vec!["gibt_es_nicht", "pmdg.ap_engaged"]);
        s.pmdg = Some(crate::PmdgState::default());
        assert!(anwenden(&mut s, &felder(json!({"pmdg.ap_engaged": true, "pmdg.fma_speed_mode": "MCP SPD"}))).is_empty());
        let p = s.pmdg.unwrap();
        assert!(p.ap_engaged);
        assert_eq!(p.fma_speed_mode, "MCP SPD");
    }

    /// Jedes freigegebene Feld laesst sich ansprechen, auch wenn es leer ist
    /// und deshalb im JSON fehlt — sonst braeuchte es doch einen Client.
    #[test]
    fn jedes_andere_feld_ist_ansprechbar() {
        let grund = format!("{:#?}", SimSnapshot::default());
        let namen: Vec<&str> = grund.lines().filter(|z| z.starts_with("    ") && !z.starts_with("     ")).filter_map(|z| z.trim().split_once(": ").map(|(n, _)| n)).collect();
        assert!(namen.len() > 140, "{}", namen.len());
        let json = serde_json::to_value(SimSnapshot::default()).unwrap();
        for n in namen.iter().filter(|n| !GESPERRT.contains(n)) {
            let mut m = json.as_object().unwrap().clone();
            assert!(einsetzen(&mut m, n, &Value::Null), "{n}");
        }
    }

    #[test]
    fn unbekannte_quellenart_kostet_nur_sich_selbst() {
        let a: Ausgabe = serde_json::from_value(json!({"quellen": [
            {"art": "var", "id": "a", "name": "L:X"},
            {"art": "gibt_es_noch_nicht", "id": "b"},
            {"art": "dataref", "id": "c", "name": "sim/x[1]"}
        ], "neues_feld": 1}))
        .unwrap();
        assert_eq!(a.quellen.unwrap().iter().map(Quelle::id).collect::<Vec<_>>(), vec!["a", "c"]);
    }

    #[test]
    fn quellen_werden_gesaeubert() {
        let var = |id: &str, name: &str| Quelle::Var { id: id.into(), name: name.into(), einheit: "Number".into(), text: false };
        let block = |stelle, typ| Quelle::Klientdaten { id: format!("k{stelle}"), bereich: "X".into(), groesse: 8, stelle, typ, laenge: 0 };
        let gut = quellen_pruefen(vec![var("a", "L:A"), var("a", "L:B"), var("b", " "), block(0, Zahltyp::F64), block(5, Zahltyp::U32), block(4, Zahltyp::U32)]);
        assert_eq!(gut.iter().map(Quelle::id).collect::<Vec<_>>(), vec!["a", "k0", "k4"]);
    }

    #[test]
    fn textlaenge_ist_in_der_summe_begrenzt() {
        let t = |i: usize, n| Quelle::Dataref { id: format!("t{i}"), name: format!("a/{i}"), text: Some(n) };
        let mut q: Vec<Quelle> = (0..20).map(|i| t(i, 512)).collect();
        q.push(Quelle::Dataref { id: "zahl".into(), name: "a/z".into(), text: None });
        let gut = quellen_pruefen(q);
        assert_eq!((gut.len(), gut.last().unwrap().id()), (9, "zahl"));
    }

    #[test]
    fn zahltypen_lesen() {
        let mut b = vec![0u8, 255, 1, 2];
        b.extend((-1.5f32).to_le_bytes());
        b.extend(b"VNAV\0xx");
        let l = |t: Zahltyp, s, n| t.lesen(&b, s, n);
        assert_eq!(l(Zahltyp::U8, 1, 0), Some(Wert::Zahl(255.0)));
        assert_eq!(l(Zahltyp::I8, 1, 0), Some(Wert::Zahl(-1.0)));
        assert_eq!(l(Zahltyp::U16, 2, 0), Some(Wert::Zahl(513.0)));
        assert_eq!(l(Zahltyp::F32, 4, 0), Some(Wert::Zahl(-1.5)));
        assert_eq!(l(Zahltyp::Text, 8, 7), Some(Wert::Text("VNAV".into())));
        assert_eq!(l(Zahltyp::F64, 12, 0), None, "ueber das Ende hinaus");
    }
}
