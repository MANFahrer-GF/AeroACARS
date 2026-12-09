//! Wire format between AeroACARS and the vPilot plugin
//! (`vpilot-plugin/src/BridgeCore.cs`), plus the pure state machine that turns
//! plugin events into the VATSIM page's state.
//!
//! One JSON message per line:
//! - command  AeroACARS → plugin: `{"id":1,"cmd":"connect","args":{...}}`
//! - answer   plugin → AeroACARS: `{"id":1,"ok":true,"result":{...}}` or
//!   `{"id":1,"ok":false,"error":{"code":"...","message":"..."}}`
//! - event    plugin → AeroACARS: `{"event":"...","data":{...}}`
//!
//! Frequencies travel as whole kHz (123.725 MHz → 123725).
//! Platform independent on purpose, so all of it is tested on Mac/Linux too.

use std::collections::{BTreeMap, VecDeque};

use serde::Serialize;
use serde_json::{json, Value};

/// Protocol version both sides speak.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub const API: i64 = 1;
/// Messages kept for the page (oldest dropped first).
pub const MAX_NACHRICHTEN: usize = 300;
/// Longest line we accept from the plugin.
pub const MAX_ZEILE: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub enum Eingang {
    Antwort { id: u64, ergebnis: Result<Value, Fehler> },
    Ereignis { name: String, daten: Value },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Fehler {
    pub code: String,
    pub message: String,
}

impl Fehler {
    pub fn neu(code: &str, message: impl Into<String>) -> Self {
        Self { code: code.to_string(), message: message.into() }
    }
}

/// Parse one line from the plugin. `None` for empty lines and garbage
/// (logged by the caller, never fatal).
pub fn zeile_lesen(zeile: &str) -> Option<Eingang> {
    let zeile = zeile.trim();
    if zeile.is_empty() || zeile.len() > MAX_ZEILE {
        return None;
    }
    let v: Value = serde_json::from_str(zeile).ok()?;
    if let Some(name) = v.get("event").and_then(Value::as_str) {
        return Some(Eingang::Ereignis {
            name: name.to_string(),
            daten: v.get("data").cloned().unwrap_or(Value::Null),
        });
    }
    let id = v.get("id").and_then(Value::as_u64)?;
    let ok = v.get("ok").and_then(Value::as_bool)?;
    let ergebnis = if ok {
        Ok(v.get("result").cloned().unwrap_or(Value::Null))
    } else {
        let e = v.get("error").cloned().unwrap_or(Value::Null);
        Err(Fehler::neu(
            e.get("code").and_then(Value::as_str).unwrap_or("vpilot_error"),
            e.get("message").and_then(Value::as_str).unwrap_or(""),
        ))
    };
    Some(Eingang::Antwort { id, ergebnis })
}

/// Build one command line (without the trailing newline).
pub fn befehl_zeile(id: u64, cmd: &str, args: Value) -> String {
    json!({ "id": id, "cmd": cmd, "args": args }).to_string()
}

// ── State ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Netzwerk {
    pub cid: String,
    pub callsign: String,
    pub type_code: String,
    pub selcal: String,
    pub observer: bool,
    /// When this connection came up (ms). A repeated `state` after a plugin
    /// reconnect keeps it, so the page's online time does not start again.
    pub seit_ms: i64,
    /// The aircraft has been airborne during this connection (F13 latch):
    /// the location check against the departure only runs before that.
    pub abgehoben: bool,
    /// `seit_ms` is only our first sighting (connection came from a `state`
    /// without a prior `network_connected`, e.g. after an AeroACARS restart);
    /// the page may then use the earlier logon time from the network feed.
    pub seit_geschaetzt: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Lotse {
    pub callsign: String,
    pub frequenz_khz: i64,
    pub lat: f64,
    pub lon: f64,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NachrichtArt {
    Privat,
    Funk,
    Rundruf,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Nachricht {
    pub nr: u64,
    pub zeit_ms: i64,
    pub art: NachrichtArt,
    /// Sender (incoming) or our own callsign (outgoing).
    pub von: String,
    /// Recipient of an outgoing private message; partner for the private tab.
    pub partner: Option<String>,
    pub text: String,
    pub ausgehend: bool,
    pub frequenzen_khz: Vec<i64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Metar {
    pub station: String,
    pub roh: String,
    pub zeit_ms: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Atis {
    pub callsign: String,
    pub zeilen: Vec<String>,
    /// ATIS letter (Information B → "B") if one could be read.
    pub kennung: Option<String>,
    /// Letter changed compared to the previous fetch.
    pub neu: bool,
    pub zeit_ms: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SelcalAlarm {
    pub von: String,
    pub frequenzen_khz: Vec<i64>,
    pub zeit_ms: i64,
}

/// Everything the page shows that comes from vPilot.
#[derive(Debug, Clone, Default, Serialize)]
pub struct VpilotStand {
    pub plugin_verbunden: bool,
    pub plugin_version: Option<String>,
    pub vpilot_version: Option<String>,
    pub plugin_api: Option<i64>,
    pub netzwerk: Option<Netzwerk>,
    pub lotsen: BTreeMap<String, Lotse>,
    pub nachrichten: VecDeque<Nachricht>,
    pub metars: BTreeMap<String, Metar>,
    pub atis: BTreeMap<String, Atis>,
    pub selcal: Option<SelcalAlarm>,
    /// Start of this AeroACARS run (ms), set at the first `hello`. Messages
    /// and their `nr` survive a plugin reconnect (vPilot restart), so the
    /// page's read state, keyed by this value, survives it too (F12).
    pub sitzung: i64,
    naechste_nr: u64,
    /// Last known connection; survives a mere pipe drop (`plugin_weg`) so
    /// start time and airborne latch carry over. Cleared when vPilot reports
    /// the end of the connection (`network_disconnected`, `session_ended`).
    #[serde(skip)]
    letzte: Option<Netzwerk>,
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

fn khz_liste(v: &Value) -> Vec<i64> {
    v.as_array().map(|a| a.iter().filter_map(Value::as_i64).collect()).unwrap_or_default()
}

fn lotse_aus(v: &Value) -> Option<Lotse> {
    let callsign = s(v, "callsign");
    if callsign.is_empty() {
        return None;
    }
    Some(Lotse {
        callsign,
        frequenz_khz: v.get("frequency").and_then(Value::as_i64).unwrap_or(0),
        lat: v.get("lat").and_then(Value::as_f64).unwrap_or(0.0),
        lon: v.get("lon").and_then(Value::as_f64).unwrap_or(0.0),
    })
}

fn netzwerk_aus(v: &Value, jetzt_ms: i64, bisher: Option<&Netzwerk>, aus_state: bool) -> Netzwerk {
    let callsign = s(v, "callsign");
    // Same connection seen again (state after a plugin reconnect): keep its
    // start and its airborne latch.
    let gleich = bisher.filter(|b| b.callsign == callsign);
    let seit_ms = gleich.map(|b| b.seit_ms).unwrap_or(jetzt_ms);
    let abgehoben = gleich.is_some_and(|b| b.abgehoben);
    let seit_geschaetzt = gleich.map(|b| b.seit_geschaetzt).unwrap_or(aus_state);
    Netzwerk {
        cid: s(v, "cid"),
        callsign,
        type_code: s(v, "type_code"),
        selcal: s(v, "selcal"),
        observer: v.get("observer").and_then(Value::as_bool).unwrap_or(false),
        seit_ms,
        abgehoben,
        seit_geschaetzt,
    }
}

/// Read the ATIS letter: "INFORMATION B", "INFO B", "ATIS B" or the
/// phonetic word ("INFORMATION BRAVO"). Scans all lines.
pub fn atis_kennung(zeilen: &[String]) -> Option<String> {
    const PHONETIK: [&str; 26] = [
        "ALPHA", "BRAVO", "CHARLIE", "DELTA", "ECHO", "FOXTROT", "GOLF", "HOTEL", "INDIA", "JULIETT",
        "KILO", "LIMA", "MIKE", "NOVEMBER", "OSCAR", "PAPA", "QUEBEC", "ROMEO", "SIERRA", "TANGO",
        "UNIFORM", "VICTOR", "WHISKEY", "XRAY", "YANKEE", "ZULU",
    ];
    let text = zeilen.join(" ").to_uppercase();
    let woerter: Vec<String> = text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();
    for (i, w) in woerter.iter().enumerate() {
        if matches!(w.as_str(), "INFORMATION" | "INFO" | "ATIS") {
            if let Some(n) = woerter.get(i + 1) {
                if n.len() == 1 && n.chars().all(|c| c.is_ascii_uppercase()) {
                    return Some(n.clone());
                }
                let n = if n == "JULIET" { "JULIETT" } else if n == "WHISKY" { "WHISKEY" } else { n.as_str() };
                if let Some(p) = PHONETIK.iter().position(|x| *x == n) {
                    return Some(((b'A' + p as u8) as char).to_string());
                }
            }
        }
    }
    None
}

impl VpilotStand {
    /// Plugin link came up.
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub fn plugin_da(&mut self) {
        self.plugin_verbunden = true;
    }

    /// Plugin link went down (vPilot closed or crashed): nothing from vPilot
    /// is trustworthy any more. Messages, METARs and ATIS stay for reading.
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub fn plugin_weg(&mut self) {
        self.plugin_verbunden = false;
        self.netzwerk = None;
        self.lotsen.clear();
    }

    /// Feed the aircraft's ground state (1-s tick). Latches `abgehoben` for
    /// this connection once airborne; returns whether that changed (F13).
    pub fn luftlage(&mut self, am_boden: bool) -> bool {
        if am_boden {
            return false;
        }
        let Some(n) = self.netzwerk.as_mut().filter(|n| !n.abgehoben) else {
            return false;
        };
        n.abgehoben = true;
        self.letzte = Some(n.clone());
        true
    }

    /// Previous state of this connection: the live one, else the one before a pipe drop.
    fn bisher(&mut self) -> Option<Netzwerk> {
        self.netzwerk.take().or_else(|| self.letzte.clone())
    }

    fn nachricht(&mut self, jetzt_ms: i64, art: NachrichtArt, von: String, partner: Option<String>, text: String, ausgehend: bool, frequenzen_khz: Vec<i64>) {
        self.naechste_nr += 1;
        self.nachrichten.push_back(Nachricht { nr: self.naechste_nr, zeit_ms: jetzt_ms, art, von, partner, text, ausgehend, frequenzen_khz });
        while self.nachrichten.len() > MAX_NACHRICHTEN {
            self.nachrichten.pop_front();
        }
    }

    /// Record a message we sent (after the plugin confirmed it).
    pub fn eigene_nachricht(&mut self, jetzt_ms: i64, an: Option<String>, text: String) {
        let von = self.netzwerk.as_ref().map(|n| n.callsign.clone()).unwrap_or_default();
        let art = if an.is_some() { NachrichtArt::Privat } else { NachrichtArt::Funk };
        self.nachricht(jetzt_ms, art, von, an, text, true, Vec::new());
    }

    /// Apply one plugin event. Returns whether the page needs a refresh.
    pub fn anwenden(&mut self, name: &str, d: &Value, jetzt_ms: i64) -> bool {
        match name {
            "hello" => {
                if self.sitzung == 0 {
                    self.sitzung = jetzt_ms;
                }
                self.plugin_version = Some(s(d, "plugin_version"));
                self.vpilot_version = Some(s(d, "vpilot_version"));
                self.plugin_api = d.get("api").and_then(Value::as_i64);
            }
            "state" => {
                let bisher = self.bisher();
                self.netzwerk = d.get("network").filter(|v| !v.is_null()).map(|n| netzwerk_aus(n, jetzt_ms, bisher.as_ref(), true));
                self.letzte = self.netzwerk.clone();
                self.lotsen = d
                    .get("controllers")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(lotse_aus).map(|l| (l.callsign.clone(), l)).collect())
                    .unwrap_or_default();
            }
            "network_connected" => {
                let bisher = self.bisher();
                self.netzwerk = Some(netzwerk_aus(d, jetzt_ms, bisher.as_ref(), false));
                self.letzte = self.netzwerk.clone();
            }
            "network_disconnected" | "session_ended" => {
                self.netzwerk = None;
                self.letzte = None;
                self.lotsen.clear();
                // Ein SELCAL gilt nur für die Verbindung, in der er kam.
                self.selcal = None;
            }
            "private_message" => {
                let von = s(d, "from");
                self.nachricht(jetzt_ms, NachrichtArt::Privat, von.clone(), Some(von), s(d, "message"), false, Vec::new());
            }
            "radio_message" => {
                let f = khz_liste(d.get("frequencies").unwrap_or(&Value::Null));
                self.nachricht(jetzt_ms, NachrichtArt::Funk, s(d, "from"), None, s(d, "message"), false, f);
            }
            "broadcast_message" => self.nachricht(jetzt_ms, NachrichtArt::Rundruf, s(d, "from"), None, s(d, "message"), false, Vec::new()),
            "metar" => {
                let roh = s(d, "metar").trim().to_string();
                // METAR replies may start with "METAR " or a type word; the
                // station is the first 4-letter token.
                let station = roh
                    .split_whitespace()
                    .find(|w| w.len() == 4 && w.chars().all(|c| c.is_ascii_alphanumeric()) && *w != "METAR" && *w != "SPECI")
                    .unwrap_or("")
                    .to_uppercase();
                if station.is_empty() {
                    return false;
                }
                self.metars.insert(station.clone(), Metar { station, roh, zeit_ms: jetzt_ms });
            }
            "atis" => {
                let callsign = s(d, "from").to_uppercase();
                let zeilen: Vec<String> = d
                    .get("lines")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                    .unwrap_or_default();
                let kennung = atis_kennung(&zeilen);
                let neu = match (self.atis.get(&callsign).and_then(|a| a.kennung.clone()), &kennung) {
                    (Some(alt), Some(k)) => &alt != k,
                    _ => false,
                };
                self.atis.insert(callsign.clone(), Atis { callsign, zeilen, kennung, neu, zeit_ms: jetzt_ms });
            }
            "selcal" => {
                self.selcal = Some(SelcalAlarm { von: s(d, "from"), frequenzen_khz: khz_liste(d.get("frequencies").unwrap_or(&Value::Null)), zeit_ms: jetzt_ms });
            }
            "controller_added" => {
                if let Some(l) = lotse_aus(d) {
                    self.lotsen.insert(l.callsign.clone(), l);
                }
            }
            "controller_deleted" => {
                self.lotsen.remove(&s(d, "callsign"));
            }
            "controller_frequency_changed" => {
                if let Some(l) = self.lotsen.get_mut(&s(d, "callsign")) {
                    l.frequenz_khz = d.get("frequency").and_then(Value::as_i64).unwrap_or(l.frequenz_khz);
                }
            }
            "controller_location_changed" => {
                if let Some(l) = self.lotsen.get_mut(&s(d, "callsign")) {
                    l.lat = d.get("lat").and_then(Value::as_f64).unwrap_or(l.lat);
                    l.lon = d.get("lon").and_then(Value::as_f64).unwrap_or(l.lon);
                }
                // Position changes do not change what the page shows.
                return false;
            }
            _ => return false,
        }
        true
    }

    /// ATIS station of an airport is online (`EDDF_ATIS`, also `EDDF_D_ATIS`/`EDDF_A_ATIS`).
    pub fn atis_lotsen_fuer(&self, icao: &str) -> Vec<String> {
        let prefix = format!("{}_", icao.to_uppercase());
        self.lotsen.keys().filter(|c| c.starts_with(&prefix) && c.ends_with("_ATIS")).cloned().collect()
    }
}

// ── Input checks (the plugin checks again; this gives clear UI errors) ──

pub fn rufzeichen(roh: &str) -> Result<String, Fehler> {
    let s = roh.trim().to_uppercase();
    if s.len() < 2 || s.len() > 12 || !s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err(Fehler::neu("ungueltiges_rufzeichen", "Rufzeichen: 2–12 Zeichen, nur A–Z, 0–9, _ und -"));
    }
    Ok(s)
}

pub fn flugzeugtyp(roh: &str) -> Result<String, Fehler> {
    let s = roh.trim().to_uppercase();
    if s.len() < 2 || s.len() > 4 || !s.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(Fehler::neu("ungueltiger_typ", "Flugzeugtyp: ICAO-Kürzel mit 2–4 Zeichen"));
    }
    Ok(s)
}

/// "AB-CD" or `None` when empty. Letters A–S without I, N, O.
pub fn selcal(roh: &str) -> Result<Option<String>, Fehler> {
    let b: String = roh.to_uppercase().chars().filter(|c| c.is_ascii_alphabetic()).collect();
    if b.is_empty() {
        return Ok(None);
    }
    if b.len() != 4 || b.chars().any(|c| c > 'S' || matches!(c, 'I' | 'N' | 'O')) {
        return Err(Fehler::neu("ungueltiger_selcal", "SELCAL: vier Buchstaben A–S ohne I, N, O"));
    }
    Ok(Some(format!("{}-{}", &b[..2], &b[2..])))
}

pub fn flughafen(roh: &str) -> Result<String, Fehler> {
    let s = roh.trim().to_uppercase();
    if s.len() != 4 || !s.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(Fehler::neu("ungueltiger_flughafen", "Flughafen: ICAO-Code mit 4 Zeichen"));
    }
    Ok(s)
}

pub fn nachrichtentext(roh: &str) -> Result<String, Fehler> {
    let s = roh.replace(['\r', '\n'], " ").trim().to_string();
    if s.is_empty() {
        return Err(Fehler::neu("leere_nachricht", "Nachricht ist leer"));
    }
    if s.chars().count() > 2000 {
        return Err(Fehler::neu("nachricht_zu_lang", "Nachricht ist zu lang"));
    }
    Ok(s)
}

/// VATSIM callsign for the connect form. The OFP's ATC callsign comes first:
/// a pilot may fly flight DLH5364 under their own callsign DLH4TK, and SimBrief
/// keeps that in a separate field (`planned_atc_callsign`, the same one
/// Hoppie/PDC uses). Without it, the rule of `displayCallsign` in
/// `src/lib/callsign.ts`: the bid's callsign (if set) replaces the flight
/// number as identifier, and the airline ICAO goes in front unless the
/// identifier already starts with it.
pub fn rufzeichen_vorschlag(
    ofp_rufzeichen: Option<&str>,
    bid_callsign: Option<&str>,
    airline_icao: &str,
    flugnummer: &str,
) -> Option<String> {
    if let Some(cs) = ofp_rufzeichen.and_then(|c| rufzeichen(c).ok()) {
        return Some(cs);
    }
    let ident = bid_callsign.map(str::trim).filter(|c| !c.is_empty()).unwrap_or(flugnummer.trim());
    let icao = airline_icao.trim();
    let ganz = if icao.is_empty() {
        ident.to_string()
    } else if ident.is_empty() {
        return None;
    } else if ident.starts_with(icao) {
        ident.to_string()
    } else {
        format!("{icao}{ident}")
    };
    rufzeichen(&ganz).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st() -> VpilotStand {
        VpilotStand::default()
    }

    #[test]
    fn liest_antworten_und_ereignisse() {
        assert_eq!(
            zeile_lesen(r#"{"id":7,"ok":true,"result":{"api":1}}"#),
            Some(Eingang::Antwort { id: 7, ergebnis: Ok(json!({"api":1})) })
        );
        assert_eq!(
            zeile_lesen(r#"{"id":8,"ok":false,"error":{"code":"sim_not_ready","message":"x"}}"#),
            Some(Eingang::Antwort { id: 8, ergebnis: Err(Fehler::neu("sim_not_ready", "x")) })
        );
        assert_eq!(
            zeile_lesen(r#"{"event":"metar","data":{"metar":"EDDF"}}"#),
            Some(Eingang::Ereignis { name: "metar".into(), daten: json!({"metar":"EDDF"}) })
        );
        // Answer to a line the plugin could not read: no id → ignored.
        assert_eq!(zeile_lesen(r#"{"id":null,"ok":false,"error":{"code":"bad_json"}}"#), None);
        assert_eq!(zeile_lesen("Quatsch"), None);
        assert_eq!(zeile_lesen("   "), None);
        assert_eq!(zeile_lesen(&"x".repeat(MAX_ZEILE + 1)), None);
    }

    #[test]
    fn befehl_ist_eine_zeile() {
        let z = befehl_zeile(3, "send_radio", json!({"message":"a\nb"}));
        assert!(!z.contains('\n'));
        let v: Value = serde_json::from_str(&z).unwrap();
        assert_eq!(v["id"], 3);
        assert_eq!(v["cmd"], "send_radio");
        assert_eq!(v["args"]["message"], "a\nb");
    }

    /// F12: vPilot-Neustart (neues hello) behält Sitzung und Nummern, damit der
    /// Lesestand der Seite gilt; F13-Kopf: Verbindungsbeginn bleibt beim erneuten state.
    #[test]
    fn neustart_von_vpilot_behaelt_sitzung_nummern_und_verbindungsbeginn() {
        let mut s = st();
        let netz = json!({"network":{"cid":"1","callsign":"GAF123","type_code":"B738","selcal":"","observer":false},"controllers":[]});
        s.anwenden("hello", &json!({"api":1}), 1_000);
        s.anwenden("network_connected", &netz["network"], 2_000);
        s.anwenden("radio_message", &json!({"from":"EDDF_TWR","message":"hallo","frequencies":[119905]}), 3_000);
        let nr = s.nachrichten.back().map(|n| n.nr);
        s.plugin_weg();
        s.anwenden("hello", &json!({"api":1}), 9_000);
        s.anwenden("state", &netz, 9_100);
        assert_eq!(s.sitzung, 1_000);
        assert_eq!(s.nachrichten.back().map(|n| n.nr), nr);
        // Nur die Pipe war weg, vPilot blieb verbunden: Beginn bleibt.
        assert_eq!(s.netzwerk.as_ref().unwrap().seit_ms, 2_000, "Pipe-Abbruch behält den Verbindungsbeginn");
        s.anwenden("state", &netz, 9_500);
        assert_eq!(s.netzwerk.as_ref().unwrap().seit_ms, 2_000, "wiederholter state behält den Beginn");
        s.anwenden("radio_message", &json!({"from":"EDDF_TWR","message":"zwei","frequencies":[119905]}), 9_600);
        assert_eq!(s.nachrichten.back().map(|n| n.nr), nr.map(|n| n + 1));
        // Anderes Rufzeichen = neue Verbindung.
        s.anwenden("network_connected", &json!({"cid":"1","callsign":"GAF124","type_code":"B738","selcal":"","observer":false}), 9_900);
        assert_eq!(s.netzwerk.as_ref().unwrap().seit_ms, 9_900);
    }

    #[test]
    fn abgehoben_gilt_je_verbindung_und_uebersteht_pipe_abbruch() {
        let mut s = st();
        let netz = json!({"cid":"1","callsign":"GAF123","type_code":"B738","selcal":"","observer":false});
        assert!(!s.luftlage(false), "ohne Verbindung kein Merker");
        s.anwenden("network_connected", &netz, 1_000);
        assert!(!s.luftlage(true));
        assert!(s.luftlage(false));
        assert!(!s.luftlage(false), "nur einmal geändert");
        assert!(!s.luftlage(true), "Landung löscht den Merker nicht");
        assert!(s.netzwerk.as_ref().unwrap().abgehoben);
        // Pipe-Abbruch, gleiche Verbindung: Merker und Beginn bleiben.
        s.plugin_weg();
        s.anwenden("state", &json!({"network": netz, "controllers": []}), 5_000);
        let n = s.netzwerk.as_ref().unwrap();
        assert!(n.abgehoben);
        assert_eq!(n.seit_ms, 1_000);
        // vPilot meldet das Ende: neue Verbindung beginnt am Boden und neu.
        s.anwenden("session_ended", &json!({}), 6_000);
        s.anwenden("network_connected", &netz, 7_000);
        let n = s.netzwerk.as_ref().unwrap();
        assert!(!n.abgehoben);
        assert_eq!(n.seit_ms, 7_000);
        assert!(!n.seit_geschaetzt, "echtes network_connected: Beginn ist genau");
    }

    #[test]
    fn verbindung_aus_state_ohne_vorgaenger_hat_geschaetzten_beginn() {
        let mut s = st();
        let netz = json!({"cid":"1","callsign":"GAF123","type_code":"B738","selcal":"","observer":false});
        // AeroACARS startet, vPilot ist schon verbunden: erst ein state.
        s.anwenden("state", &json!({"network": netz, "controllers": []}), 1_000);
        assert!(s.netzwerk.as_ref().unwrap().seit_geschaetzt);
        s.anwenden("state", &json!({"network": netz, "controllers": []}), 2_000);
        assert!(s.netzwerk.as_ref().unwrap().seit_geschaetzt, "bleibt geschätzt");
    }

    #[test]
    fn state_nach_hello_ersetzt_alles() {
        let mut s = st();
        s.plugin_da();
        assert!(s.anwenden("hello", &json!({"api":1,"plugin_version":"1.0.0","vpilot_version":"3.12.1.0"}), 0));
        assert!(s.anwenden(
            "state",
            &json!({"network":{"cid":"1","callsign":"GAF123","type_code":"B738","selcal":"","observer":false},
                    "controllers":[{"callsign":"EDDF_TWR","frequency":119905,"lat":50.0,"lon":8.5}]}),
            0
        ));
        assert_eq!(s.plugin_api, Some(1));
        assert_eq!(s.netzwerk.as_ref().unwrap().callsign, "GAF123");
        assert_eq!(s.lotsen["EDDF_TWR"].frequenz_khz, 119905);
        s.anwenden("state", &json!({"network":null,"controllers":[]}), 0);
        assert!(s.netzwerk.is_none());
        assert!(s.lotsen.is_empty());
    }

    #[test]
    fn lotsen_kommen_gehen_und_wechseln_frequenz() {
        let mut s = st();
        s.anwenden("controller_added", &json!({"callsign":"EDDF_TWR","frequency":119905,"lat":1.0,"lon":2.0}), 0);
        s.anwenden("controller_added", &json!({"callsign":"EDDF_ATIS","frequency":118025,"lat":1.0,"lon":2.0}), 0);
        s.anwenden("controller_frequency_changed", &json!({"callsign":"EDDF_TWR","frequency":124855}), 0);
        assert!(!s.anwenden("controller_location_changed", &json!({"callsign":"EDDF_TWR","lat":3.0,"lon":4.0}), 0));
        assert_eq!(s.lotsen["EDDF_TWR"].frequenz_khz, 124855);
        assert_eq!(s.lotsen["EDDF_TWR"].lat, 3.0);
        assert_eq!(s.atis_lotsen_fuer("eddf"), vec!["EDDF_ATIS".to_string()]);
        s.anwenden("controller_deleted", &json!({"callsign":"EDDF_ATIS"}), 0);
        assert!(s.atis_lotsen_fuer("EDDF").is_empty());
        // Unknown controller changes are harmless.
        s.anwenden("controller_frequency_changed", &json!({"callsign":"XXXX_CTR","frequency":1}), 0);
        assert_eq!(s.lotsen.len(), 1);
    }

    #[test]
    fn trennen_und_plugin_weg_leeren_netz_und_lotsen() {
        let mut s = st();
        s.anwenden("network_connected", &json!({"callsign":"GAF1"}), 0);
        s.anwenden("controller_added", &json!({"callsign":"EDDF_TWR","frequency":1}), 0);
        s.anwenden("metar", &json!({"metar":"EDDF 081250Z CAVOK"}), 0);
        s.anwenden("network_disconnected", &json!({}), 0);
        assert!(s.netzwerk.is_none() && s.lotsen.is_empty());
        assert_eq!(s.metars.len(), 1, "Wetter bleibt zum Nachlesen");
        s.anwenden("network_connected", &json!({"callsign":"GAF1"}), 0);
        s.plugin_weg();
        assert!(!s.plugin_verbunden && s.netzwerk.is_none());
    }

    #[test]
    fn nachrichten_mit_obergrenze() {
        let mut s = st();
        s.anwenden("network_connected", &json!({"callsign":"GAF1"}), 0);
        s.anwenden("private_message", &json!({"from":"EDGG_CTR","message":"hi"}), 1);
        s.anwenden("radio_message", &json!({"from":"EDDF_TWR","message":"cleared","frequencies":[119905]}), 2);
        s.eigene_nachricht(3, Some("EDGG_CTR".into()), "thanks".into());
        s.eigene_nachricht(4, None, "ready".into());
        let n: Vec<_> = s.nachrichten.iter().collect();
        assert_eq!(n[0].partner.as_deref(), Some("EDGG_CTR"));
        assert_eq!(n[1].frequenzen_khz, vec![119905]);
        assert!(n[2].ausgehend && n[2].art == NachrichtArt::Privat && n[2].von == "GAF1");
        assert_eq!(n[3].art, NachrichtArt::Funk);
        for i in 0..(MAX_NACHRICHTEN + 10) {
            s.anwenden("broadcast_message", &json!({"from":"SUP","message":format!("{i}")}), 5);
        }
        assert_eq!(s.nachrichten.len(), MAX_NACHRICHTEN);
        // Numbers keep rising, so the page can track "read up to".
        assert!(s.nachrichten.back().unwrap().nr > s.nachrichten.front().unwrap().nr);
    }

    #[test]
    fn metar_nach_station() {
        let mut s = st();
        s.anwenden("metar", &json!({"metar":"EDDF 081250Z 25010KT CAVOK 05/01 Q1018"}), 9);
        s.anwenden("metar", &json!({"metar":"METAR EDDH 081250Z 27015KT 9999 FEW020 04/00 Q1012"}), 9);
        assert!(s.metars.contains_key("EDDF"));
        assert!(s.metars.contains_key("EDDH"));
        assert!(!s.anwenden("metar", &json!({"metar":""}), 9));
    }

    #[test]
    fn atis_kennung_und_wechsel() {
        let z = |t: &str| vec![t.to_string()];
        assert_eq!(atis_kennung(&z("FRANKFURT INFORMATION B, MET REPORT")), Some("B".into()));
        assert_eq!(atis_kennung(&z("This is Hamburg information Charlie")), Some("C".into()));
        assert_eq!(atis_kennung(&z("EDDM ATIS Q 1250Z")), Some("Q".into()));
        assert_eq!(atis_kennung(&z("Information juliet")), Some("J".into()));
        assert_eq!(atis_kennung(&z("Runway 25C in use")), None);

        let mut s = st();
        s.anwenden("atis", &json!({"from":"EDDF_ATIS","lines":["Information B"]}), 0);
        assert!(!s.atis["EDDF_ATIS"].neu);
        s.anwenden("atis", &json!({"from":"EDDF_ATIS","lines":["Information B"]}), 1);
        assert!(!s.atis["EDDF_ATIS"].neu);
        s.anwenden("atis", &json!({"from":"EDDF_ATIS","lines":["Information C"]}), 2);
        assert!(s.atis["EDDF_ATIS"].neu);
        assert_eq!(s.atis["EDDF_ATIS"].kennung.as_deref(), Some("C"));
    }

    #[test]
    fn selcal_alarm() {
        let mut s = st();
        s.anwenden("selcal", &json!({"from":"EGGX_FSS","frequencies":[127900]}), 5);
        assert_eq!(s.selcal.as_ref().unwrap().von, "EGGX_FSS");
    }

    #[test]
    fn unbekanntes_ereignis_aendert_nichts() {
        let mut s = st();
        assert!(!s.anwenden("aircraft_added", &json!({}), 0));
    }

    #[test]
    fn eingaben_pruefen() {
        assert_eq!(rufzeichen(" gaf123 ").unwrap(), "GAF123");
        assert!(rufzeichen("G").is_err());
        assert!(rufzeichen("GAF 1").is_err());
        assert_eq!(flugzeugtyp("a20n").unwrap(), "A20N");
        assert!(flugzeugtyp("B7378").is_err());
        assert_eq!(selcal("abcd").unwrap(), Some("AB-CD".into()));
        assert_eq!(selcal("AB-CD").unwrap(), Some("AB-CD".into()));
        assert_eq!(selcal("  ").unwrap(), None);
        assert!(selcal("ABIO").is_err());
        assert!(selcal("ABC").is_err());
        assert!(selcal("ABCT").is_err());
        assert_eq!(flughafen("eddf").unwrap(), "EDDF");
        assert!(flughafen("EDF").is_err());
        assert_eq!(nachrichtentext(" a\nb ").unwrap(), "a b");
        assert!(nachrichtentext(" ").is_err());
        assert!(nachrichtentext(&"x".repeat(2001)).is_err());
    }

    #[test]
    fn rufzeichen_aus_der_buchung() {
        assert_eq!(rufzeichen_vorschlag(None, Some("DLH4AB"), "DLH", "400"), Some("DLH4AB".into()));
        assert_eq!(rufzeichen_vorschlag(None, Some("4AB"), "DLH", "400"), Some("DLH4AB".into()));
        assert_eq!(rufzeichen_vorschlag(None, None, "GAF", "123"), Some("GAF123".into()));
        assert_eq!(rufzeichen_vorschlag(None, Some(" "), "GAF", "123"), Some("GAF123".into()));
        assert_eq!(rufzeichen_vorschlag(None, None, "GAF", "GAF123"), Some("GAF123".into()));
        assert_eq!(rufzeichen_vorschlag(None, None, "", "123"), Some("123".into()));
        assert_eq!(rufzeichen_vorschlag(None, None, "", ""), None);
        assert_eq!(rufzeichen_vorschlag(None, None, "GAF", ""), None);
        // Eigenes ATC-Rufzeichen aus SimBrief geht vor Flugnummer und Buchung.
        assert_eq!(rufzeichen_vorschlag(Some("DLH4TK"), None, "DLH", "5364"), Some("DLH4TK".into()));
        assert_eq!(rufzeichen_vorschlag(Some("dlh4tk"), Some("DLH4AB"), "DLH", "5364"), Some("DLH4TK".into()));
        assert_eq!(rufzeichen_vorschlag(Some(" "), None, "DLH", "5364"), Some("DLH5364".into()));
    }
}
