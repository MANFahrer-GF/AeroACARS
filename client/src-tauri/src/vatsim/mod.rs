//! VATSIM page: bridge to vPilot through our own vPilot plugin
//! (`vpilot-plugin/`, concept `GSG/docs/konzept-vpilot-bruecke.md`).
//!
//! AeroACARS is the server of the named pipe `\\.\pipe\AeroACARS.vPilot.v1`;
//! the plugin inside vPilot connects to it and retries, so start order does
//! not matter. Windows only: vPilot does not exist on macOS. All commands
//! exist on every platform (the command list and the LAN bridge need them),
//! but report `unterstuetzt: false` / `nur_windows` elsewhere, and the page
//! hides itself on such a host — also when viewed on a tablet via the bridge.

mod abgekoppelt;
pub mod pilotears;
pub mod protokoll;
mod vpilot;
#[cfg(target_os = "windows")]
mod pipe;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};
use tokio::sync::{mpsc, oneshot};

use protokoll::{Fehler, VpilotStand};

use crate::{AppState, UiError};

/// Answer time limit for one plugin command.
const ANTWORT_FRIST: Duration = Duration::from_secs(10);
/// METAR/ATIS older than this are fetched again automatically.
const WETTER_ALTER_MS: i64 = 10 * 60 * 1000;
/// Never ask for the same METAR/ATIS more often than this.
const WETTER_ABSTAND_MS: i64 = 2 * 60 * 1000;
/// Event name for the page (main window and LAN bridge).
pub const EREIGNIS: &str = "vatsim-stand";

pub(crate) fn jetzt_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Stored per user in `vatsim.json` next to the other app data.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Einstellungen {
    /// Fetch METAR and ATIS for departure/arrival automatically.
    pub auto_wetter: bool,
    /// SELCAL per aircraft registration (or ICAO type when no registration).
    pub selcal_je_flugzeug: HashMap<String, String>,
    /// Last values used to connect, as fallback without an active flight.
    pub zuletzt_rufzeichen: Option<String>,
    pub zuletzt_typ: Option<String>,
    /// vPilot.exe as reported by the plugin (wins over the default location).
    pub vpilot_pfad: Option<String>,
    /// Start vPilot together with AeroACARS (off by default: vPilot opens a
    /// window, many pilots start it only right before connecting).
    pub vpilot_autostart: bool,
    /// Start Pilot Ears hidden (`--headless`) together with AeroACARS.
    pub pilotears_autostart: bool,
    /// Angeheftete Lotsen, für PC und Tablet gemeinsam (R5 wie Handoff).
    pub geteilt_angeheftet: Vec<String>,
    /// Anzeige-Einstellungen der Seite (Farben, Raster, …), von der Oberfläche
    /// geführt und hier nur verwahrt, damit das Tablet dieselben hat (R18).
    pub geteilt_anzeige: Option<Value>,
}

impl Default for Einstellungen {
    fn default() -> Self {
        Self {
            auto_wetter: true,
            selcal_je_flugzeug: HashMap::new(),
            zuletzt_rufzeichen: None,
            zuletzt_typ: None,
            vpilot_pfad: None,
            vpilot_autostart: false,
            pilotears_autostart: true,
            geteilt_angeheftet: Vec::new(),
            geteilt_anzeige: None,
        }
    }
}

#[derive(Default)]
struct AutoWetter {
    gefragt_metar: HashMap<String, i64>,
    gefragt_atis: HashMap<String, i64>,
}

#[derive(Default)]
struct Innen {
    stand: VpilotStand,
    sender: Option<mpsc::UnboundedSender<String>>,
    offen: HashMap<u64, oneshot::Sender<Result<Value, Fehler>>>,
    einstellungen: Einstellungen,
    einstellungen_geladen: bool,
    auto: AutoWetter,
    /// Lesestand der Nachrichten (R11 wie Handoff `chatReadState`), für PC und
    /// Tablet gemeinsam; gilt je Plugin-Sitzung, darum nur im Speicher.
    gelesen: Option<Value>,
}

/// Managed Tauri state.
#[derive(Default)]
pub struct VatsimHub {
    innen: Mutex<Innen>,
    naechste_id: AtomicU64,
}

fn ui(f: Fehler) -> UiError {
    UiError::new(f.code, f.message)
}

fn nur_windows() -> UiError {
    UiError::new("nur_windows", "vPilot gibt es nur unter Windows")
}

fn einstellungen_pfad(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_data_dir().ok().map(|d| d.join("vatsim.json"))
}

impl VatsimHub {
    /// Rufzeichen, solange als Pilot (nicht als Beobachter) mit VATSIM
    /// verbunden; fürs Bordbuch.
    pub(crate) fn pilot_rufzeichen(&self) -> Option<String> {
        let innen = self.lock();
        innen.stand.netzwerk.as_ref().filter(|n| !n.observer).map(|n| n.callsign.clone())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Innen> {
        self.innen.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn einstellungen(&self, app: &AppHandle) -> Einstellungen {
        let mut i = self.lock();
        if !i.einstellungen_geladen {
            i.einstellungen_geladen = true;
            if let Some(e) = einstellungen_pfad(app)
                .and_then(|p| std::fs::read_to_string(p).ok())
                .and_then(|t| serde_json::from_str::<Einstellungen>(&t).ok())
            {
                i.einstellungen = e;
            }
        }
        i.einstellungen.clone()
    }

    fn einstellungen_aendern(&self, app: &AppHandle, f: impl FnOnce(&mut Einstellungen)) -> Result<Einstellungen, UiError> {
        self.einstellungen(app);
        let neu = {
            let mut i = self.lock();
            f(&mut i.einstellungen);
            i.einstellungen.clone()
        };
        if let Some(p) = einstellungen_pfad(app) {
            if let Some(d) = p.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            let text = serde_json::to_string_pretty(&neu).map_err(|e| UiError::new("vatsim_io", e.to_string()))?;
            std::fs::write(&p, text).map_err(|e| UiError::new("vatsim_io", e.to_string()))?;
        }
        Ok(neu)
    }

    /// Plugin link up: keep the sender for commands.
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub(crate) fn verbunden(&self, sender: mpsc::UnboundedSender<String>) {
        let mut i = self.lock();
        i.sender = Some(sender);
        i.stand.plugin_da();
    }

    /// Plugin link down: open commands fail at once.
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub(crate) fn getrennt(&self) {
        let mut i = self.lock();
        i.sender = None;
        i.stand.plugin_weg();
        for (_, tx) in i.offen.drain() {
            let _ = tx.send(Err(Fehler::neu("plugin_getrennt", "Verbindung zu vPilot getrennt")));
        }
    }

    /// One line from the plugin. Returns whether the page needs a refresh.
    /// Called by the Windows pipe only (Mac builds see it as dead code).
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub(crate) fn zeile(&self, app: &AppHandle, zeile: &str) -> bool {
        let Some(eingang) = protokoll::zeile_lesen(zeile) else {
            tracing::debug!(len = zeile.len(), "vatsim: unlesbare Zeile vom Plugin");
            return false;
        };
        match eingang {
            protokoll::Eingang::Antwort { id, ergebnis } => {
                if let Some(tx) = self.lock().offen.remove(&id) {
                    let _ = tx.send(ergebnis);
                }
                false
            }
            protokoll::Eingang::Ereignis { name, daten } => {
                if name == "hello" {
                    let api = daten.get("api").and_then(Value::as_i64);
                    if api != Some(protokoll::API) {
                        tracing::warn!(?api, erwartet = protokoll::API, "vatsim: Plugin spricht eine andere Protokollfassung");
                    }
                    if let Some(pfad) = daten.get("vpilot_path").and_then(Value::as_str).filter(|p| !p.is_empty()) {
                        if self.einstellungen(app).vpilot_pfad.as_deref() != Some(pfad) {
                            let pfad = pfad.to_string();
                            let _ = self.einstellungen_aendern(app, |e| e.vpilot_pfad = Some(pfad));
                        }
                    }
                }
                let geaendert = self.lock().stand.anwenden(&name, &daten, jetzt_ms());
                if matches!(name.as_str(), "state" | "network_connected" | "controller_added") {
                    self.auto_wetter(app);
                }
                geaendert
            }
        }
    }

    /// Send one command to the plugin and wait for its answer.
    async fn anfrage(&self, cmd: &str, args: Value) -> Result<Value, UiError> {
        let id = self.naechste_id.fetch_add(1, Ordering::Relaxed) + 1;
        let (tx, rx) = oneshot::channel();
        {
            let mut i = self.lock();
            let Some(sender) = i.sender.clone() else {
                return Err(UiError::new("plugin_nicht_verbunden", "vPilot mit AeroACARS-Plugin läuft nicht"));
            };
            i.offen.insert(id, tx);
            if sender.send(protokoll::befehl_zeile(id, cmd, args)).is_err() {
                i.offen.remove(&id);
                return Err(UiError::new("plugin_nicht_verbunden", "vPilot mit AeroACARS-Plugin läuft nicht"));
            }
        }
        match tokio::time::timeout(ANTWORT_FRIST, rx).await {
            Ok(Ok(r)) => r.map_err(ui),
            Ok(Err(_)) => Err(UiError::new("plugin_getrennt", "Verbindung zu vPilot getrennt")),
            Err(_) => {
                self.lock().offen.remove(&id);
                Err(UiError::new("plugin_zeitueberschreitung", "vPilot hat nicht geantwortet"))
            }
        }
    }

    /// Fire-and-forget request (auto weather); errors only logged.
    fn im_hintergrund(app: &AppHandle, cmd: &'static str, args: Value) {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(e) = app.state::<VatsimHub>().anfrage(cmd, args).await {
                tracing::debug!(cmd, code = %e.code, "vatsim: Hintergrundabfrage fehlgeschlagen");
            }
        });
    }

    /// Fetch METAR and ATIS for departure and arrival of the active flight
    /// (before the start: of the OFP preview or the next booking, so the
    /// pilot has the weather at the gate) when they are missing or old. Cheap; called on relevant events and by
    /// the minute tick.
    pub(crate) fn auto_wetter(&self, app: &AppHandle) {
        if !self.einstellungen(app).auto_wetter {
            return;
        }
        let Some((dep, arr)) = flug_flughaefen(app) else { return };
        let jetzt = jetzt_ms();
        let mut metar = Vec::new();
        let mut atis = Vec::new();
        {
            let mut i = self.lock();
            if i.sender.is_none() || i.stand.netzwerk.is_none() {
                return;
            }
            for st in [dep, arr].into_iter().flatten() {
                let alt = i.stand.metars.get(&st).map(|m| jetzt - m.zeit_ms > WETTER_ALTER_MS).unwrap_or(true);
                let frisch_gefragt = i.auto.gefragt_metar.get(&st).map(|t| jetzt - t < WETTER_ABSTAND_MS).unwrap_or(false);
                if alt && !frisch_gefragt {
                    i.auto.gefragt_metar.insert(st.clone(), jetzt);
                    metar.push(st.clone());
                }
                for cs in i.stand.atis_lotsen_fuer(&st) {
                    let alt = i.stand.atis.get(&cs).map(|a| jetzt - a.zeit_ms > WETTER_ALTER_MS).unwrap_or(true);
                    let frisch_gefragt = i.auto.gefragt_atis.get(&cs).map(|t| jetzt - t < WETTER_ABSTAND_MS).unwrap_or(false);
                    if alt && !frisch_gefragt {
                        i.auto.gefragt_atis.insert(cs.clone(), jetzt);
                        atis.push(cs);
                    }
                }
            }
        }
        for st in metar {
            Self::im_hintergrund(app, "request_metar", json!({ "station": st }));
        }
        for cs in atis {
            Self::im_hintergrund(app, "request_atis", json!({ "callsign": cs }));
        }
    }
}

/// Departure and arrival ICAO of the active flight; before the start those of
/// the OFP preview, else of the next booking.
fn flug_flughaefen(app: &AppHandle) -> Option<(Option<String>, Option<String>)> {
    let state = app.state::<AppState>();
    let flug = state.active_flight.lock().ok()?.clone();
    let Some(flug) = flug else {
        // Vor dem Flugstart: der in der Buchungsvorschau geladene OFP (Konzept
        // „vorbefuellt aus der Buchung“; Feldbefund Thomas 09.12.2026).
        let v = crate::hoppie::vorschau_jetzt();
        let b = buchung_jetzt();
        return Some(flughaefen_aus((v.dep_icao, v.dest_icao), (b.dep_icao.as_deref().unwrap_or(""), b.dest_icao.as_deref().unwrap_or(""))));
    };
    let ofp = flug.stats.lock().ok().map(|s| (s.planned_ofp_dpt.clone(), s.planned_ofp_arr.clone())).unwrap_or_default();
    Some(flughaefen_aus(ofp, (&flug.dpt_airport, &flug.arr_airport)))
}

fn flug_abgehoben(app: &AppHandle) -> bool {
    let state = app.state::<AppState>();
    let flug = state.active_flight.lock().ok().and_then(|g| g.clone());
    flug.and_then(|f| f.stats.lock().ok().map(|s| s.takeoff_at.is_some())).unwrap_or(false)
}

/// Abflug und Ziel: aus dem geladenen OFP (F15, so hat es der Pilot geplant),
/// sonst aus der Buchung.
fn flughaefen_aus(ofp: (Option<String>, Option<String>), buchung: (&str, &str)) -> (Option<String>, Option<String>) {
    let ok = |s: &str| protokoll::flughafen(s).ok();
    (
        ofp.0.as_deref().and_then(ok).or_else(|| ok(buchung.0)),
        ofp.1.as_deref().and_then(ok).or_else(|| ok(buchung.1)),
    )
}

/// Something changed since the last notice (see `melden`).
static GEAENDERT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Tell the page (main window + tablets) to fetch `vatsim_status` again.
/// On Windows this only marks a change; a 1-s tick sends at most one notice
/// per second (a busy frequency fires dozens of plugin events per second, and
/// every notice makes each page run `vatsim_status`).
pub(crate) fn melden(app: &AppHandle) {
    if cfg!(target_os = "windows") {
        GEAENDERT.store(true, std::sync::atomic::Ordering::Relaxed);
    } else {
        sofort_melden(app);
    }
}

fn sofort_melden(app: &AppHandle) {
    let _ = tauri::Emitter::emit(app, EREIGNIS, ());
    app.state::<AppState>().remote_events.send(crate::remote::RemoteEvent::new(EREIGNIS, json!({})));
}

/// Start the pipe server and the weather tick (from app setup).
pub(crate) fn starten(app: &AppHandle) {
    #[cfg(target_os = "windows")]
    {
        let a = app.clone();
        tauri::async_runtime::spawn(async move { pipe::schleife(a).await });
        let a = app.clone();
        tauri::async_runtime::spawn(async move { pilotears::schleife(a).await });
        let a = app.clone();
        tauri::async_runtime::spawn(async move {
            let mut takt = tokio::time::interval(Duration::from_secs(1));
            loop {
                takt.tick().await;
                // F13: Merker „in der Luft gewesen“ je VATSIM-Verbindung.
                if let Some(false) = funk_lesen(&a).position.map(|p| p.am_boden) {
                    if a.state::<VatsimHub>().lock().stand.luftlage(false) {
                        GEAENDERT.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                }
                if GEAENDERT.swap(false, std::sync::atomic::Ordering::Relaxed) {
                    sofort_melden(&a);
                }
            }
        });
        // Mitstarten laut Einstellungen; Pilot Ears erst, wenn es sich nach
        // ein paar Sekunden nicht von selbst gemeldet hat (läuft schon).
        let a = app.clone();
        tauri::async_runtime::spawn(async move {
            let e = a.state::<VatsimHub>().einstellungen(&a);
            if e.vpilot_autostart {
                if let Err(f) = vpilot::starten(e.vpilot_pfad.as_deref()) {
                    tracing::warn!("vatsim: vPilot-Autostart: {}", f.message);
                }
            }
            if e.pilotears_autostart {
                tokio::time::sleep(Duration::from_secs(5)).await;
                if let Err(f) = pilotears::pilotears_starten(a.state::<pilotears::PilotEarsHub>()) {
                    tracing::info!("vatsim: Pilot-Ears-Autostart: {}", f.message);
                }
            }
        });
        let a = app.clone();
        tauri::async_runtime::spawn(async move {
            let mut takt = tokio::time::interval(Duration::from_secs(60));
            loop {
                takt.tick().await;
                a.state::<VatsimHub>().auto_wetter(&a);
            }
        });
    }
    #[cfg(not(target_os = "windows"))]
    let _ = app;
}

// ── Commands ─────────────────────────────────────────────────────────────

#[derive(Debug, Serialize)]
pub struct Vorschlag {
    pub rufzeichen: Option<String>,
    pub typ: Option<String>,
    pub selcal: Option<String>,
    /// Key under which the SELCAL is stored (registration or type).
    pub flugzeug: Option<String>,
    /// Choices for the callsign list, like vPilot's recent list: the ATC
    /// callsign from SimBrief, the flight number, the last one used.
    pub simbrief_rufzeichen: Option<String>,
    pub flugnummer: Option<String>,
    pub zuletzt: Option<String>,
    /// A SimBrief OFP stands behind the suggestion (running flight with OFP,
    /// or the OFP loaded in the booking preview). The page shows the
    /// „SimBrief: …“ lines only then.
    pub ofp: bool,
    /// Planned type to compare the VATSIM flight plan with: from the OFP or
    /// the running flight's booking; never the last used type.
    pub geplant_typ: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct VatsimStatus {
    /// Host can run vPilot (Windows). `false` → the page hides itself.
    pub unterstuetzt: bool,
    pub vpilot_installiert: bool,
    pub vpilot_laeuft: bool,
    /// `true`/`false` when known; `None` when vPilot was not found.
    pub plugin_installiert: Option<bool>,
    pub plugin_aktuell: Option<bool>,
    /// This client carries the plugin DLL (release builds do).
    pub plugin_enthalten: bool,
    #[serde(flatten)]
    pub stand: VpilotStand,
    pub vorschlag: Vorschlag,
    pub auto_wetter: bool,
    pub flughaefen: Vec<String>,
    /// Geplanter Abflug und geplantes Ziel (Flugplan-Abgleich, R14/R15):
    /// aus dem SimBrief-OFP, sonst aus der Buchung (F15).
    pub abflug: Option<String>,
    pub ziel: Option<String>,
    /// Abgehoben: laufender AeroACARS-Flug (`takeoff_at`) ODER in dieser
    /// VATSIM-Verbindung schon in der Luft gewesen (auch ohne/nach dem Flug).
    /// Die Seite prüft den Standort nur davor (F13).
    pub abgehoben: bool,
    pub funk: Funk,
    pub vpilot_autostart: bool,
    pub pilotears_autostart: bool,
    /// Ab 3.3.1: was PC und Tablet teilen (Anheften, Anzeige, Lesestand).
    pub geteilt: Geteilt,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Geteilt {
    pub angeheftet: Vec<String>,
    pub anzeige: Option<Value>,
    pub gelesen: Option<Value>,
}

/// Obergrenzen der geteilten Werte: die Oberfläche schreibt sie, die LAN-Brücke
/// nimmt sie von jedem Gerät im Netz an.
const GETEILT_MAX_BYTES: usize = 16 * 1024;
const ANGEHEFTET_MAX: usize = 50;

fn geteilt_pruefen(feld: &str, wert: &Value) -> Result<(), UiError> {
    let falsch = || UiError::new("ungueltiger_wert", "Ungültiger Wert");
    if serde_json::to_vec(wert).map(|v| v.len()).unwrap_or(usize::MAX) > GETEILT_MAX_BYTES {
        return Err(falsch());
    }
    match feld {
        "angeheftet" => {
            let liste = wert.as_array().ok_or_else(falsch)?;
            let ok = liste.len() <= ANGEHEFTET_MAX
                && liste.iter().all(|c| c.as_str().is_some_and(|c| !c.is_empty() && c.len() <= 20));
            if ok { Ok(()) } else { Err(falsch()) }
        }
        "anzeige" | "gelesen" => if wert.is_object() { Ok(()) } else { Err(falsch()) },
        _ => Err(UiError::new("unbekanntes_feld", "Unbekanntes Feld")),
    }
}

/// Funk und Transponder des Simulators fuer das Funkfeld. Nur MSFS: vPilot
/// verbindet kein X-Plane (dort fliegt man mit xPilot).
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Funk {
    /// MSFS ist gewaehlt und liefert Werte.
    pub verfuegbar: bool,
    pub com1_aktiv_khz: Option<u32>,
    pub com1_standby_khz: Option<u32>,
    pub com2_aktiv_khz: Option<u32>,
    pub com2_standby_khz: Option<u32>,
    pub sendet: Option<u8>,
    pub com1_hoert: Option<bool>,
    pub com2_hoert: Option<bool>,
    pub squawk: Option<u16>,
    /// Transponder mode as on the panel ("STBY", "ALT", "TA-RA", …); `None`
    /// when the aircraft does not expose it.
    pub xpdr_modus: Option<String>,
    /// Power at COM1 (F7: `CIRCUIT NAVCOM1 ON`, Fenix RMP); `Some(false)` → the
    /// radios are dark, values are stale; `None` = unknown, nothing is dimmed.
    pub strom: Option<bool>,
    /// Own position for "next controller" and the location check (from the
    /// simulator, not the network feed: the feed lags by up to 15 s).
    pub position: Option<Position>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Position {
    pub lat: f64,
    pub lon: f64,
    pub hoehe_ft: f64,
    pub agl_ft: f64,
    pub gs_kt: f32,
    pub vs_fpm: f32,
    pub am_boden: bool,
    /// Rechtweisender Kurs (Grad), fuer den Sektoreintritt entlang des Kurses
    /// wie im Handoff-Plugin (VatSpyBoundaryLookup.DistanceToPolygonAlongHeadingNm).
    pub kurs_deg: f32,
}

/// MHz aus dem Simulator auf den naechsten 5-kHz-Kanal (8,33-kHz-Funkgeraete
/// melden die wahre Frequenz, z. B. 118.00833 fuer Kanal 118.010).
fn khz(mhz: Option<f32>) -> Option<u32> {
    mhz.filter(|m| m.is_finite() && *m > 100.0 && *m < 200.0)
        .map(|m| ((m as f64) * 200.0).round() as u32 * 5)
}

fn funk_aus(snap: Option<&sim_core::SimSnapshot>) -> Funk {
    let Some(s) = snap else { return Funk::default() };
    Funk {
        verfuegbar: true,
        com1_aktiv_khz: khz(s.com1_mhz),
        com1_standby_khz: khz(s.com1_standby_mhz),
        com2_aktiv_khz: khz(s.com2_mhz),
        com2_standby_khz: khz(s.com2_standby_mhz),
        sendet: s.com_sendet,
        com1_hoert: s.com1_hoert,
        com2_hoert: s.com2_hoert,
        squawk: s.transponder_code,
        xpdr_modus: s.xpdr_mode_label.clone().filter(|m| !m.trim().is_empty()),
        strom: s.com_strom,
        position: (s.lat.is_finite() && s.lon.is_finite() && (s.lat != 0.0 || s.lon != 0.0)).then(|| Position {
            lat: s.lat,
            lon: s.lon,
            hoehe_ft: s.altitude_msl_ft,
            agl_ft: s.altitude_agl_ft,
            gs_kt: s.groundspeed_kt,
            vs_fpm: s.vertical_speed_fpm,
            am_boden: s.on_ground,
            kurs_deg: s.heading_deg_true,
        }),
    }
}

#[cfg(target_os = "windows")]
fn funk_lesen(app: &AppHandle) -> Funk {
    if !crate::read_sim_config(app).kind.is_msfs() {
        return Funk::default();
    }
    let snap = app.state::<AppState>().msfs.lock().ok().and_then(|a| a.snapshot());
    funk_aus(snap.as_ref())
}

#[cfg(not(target_os = "windows"))]
fn funk_lesen(_app: &AppHandle) -> Funk {
    funk_aus(None)
}

fn vorschlag(app: &AppHandle, e: &Einstellungen) -> Vorschlag {
    let state = app.state::<AppState>();
    let flug = state.active_flight.lock().ok().and_then(|g| g.clone());
    match flug {
        Some(f) => {
            let flugzeug = Some(f.planned_registration.trim().to_uppercase())
                .filter(|r| !r.is_empty())
                .or_else(|| Some(f.aircraft_icao.trim().to_uppercase()).filter(|t| !t.is_empty()));
            let (atc, ofp_typ, ofp_dpt, ofp_selcal) = f
                .stats
                .lock()
                .ok()
                .map(|s| (s.planned_atc_callsign.clone(), s.planned_ofp_typ.clone(), s.planned_ofp_dpt.clone(), s.planned_ofp_selcal.clone()))
                .unwrap_or_default();
            // F15: Typ aus dem OFP, sonst aus der Buchung.
            let typ = ofp_typ.as_deref().and_then(|t| protokoll::flugzeugtyp(t).ok()).or_else(|| protokoll::flugzeugtyp(&f.aircraft_icao).ok());
            Vorschlag {
                rufzeichen: protokoll::rufzeichen_vorschlag(atc.as_deref(), f.bid_callsign.as_deref(), &f.airline_icao, &f.flight_number),
                ofp: ofp_dpt.is_some() || ofp_typ.is_some() || atc.is_some(),
                geplant_typ: typ.clone(),
                typ,
                // Gespeichert je Flugzeug, sonst wie Handoff aus dem OFP (aircraft.selcal).
                selcal: flugzeug
                    .as_ref()
                    .and_then(|k| e.selcal_je_flugzeug.get(k).cloned())
                    .or_else(|| ofp_selcal.as_deref().and_then(|s| protokoll::selcal(s).ok().flatten())),
                flugzeug,
                simbrief_rufzeichen: atc.as_deref().and_then(|c| protokoll::rufzeichen(c).ok()),
                flugnummer: protokoll::rufzeichen_vorschlag(None, None, &f.airline_icao, &f.flight_number),
                zuletzt: e.zuletzt_rufzeichen.clone(),
            }
        }
        None => vorschlag_ohne_flug(e, &crate::hoppie::vorschau_jetzt(), &buchung_jetzt(), crate::hoppie::vorschau_selcal()),
    }
}

/// Die erste Buchung in phpVMS' Liste beim letzten Abruf (ohne laufenden Flug
/// ist das die Hauptkarte der Flugliste, solange der Pilot keine andere
/// gewaehlt hat): Rufzeichen, Abflug, Ziel. Quelle vor dem Flugstart, wenn
/// kein OFP in der Vorschau geladen ist (Konzept „vorbefuellt aus der
/// Buchung“). Gilt hoechstens 12 h; waehrend eines Flugs gilt der Flug.
struct Buchung {
    kontext: crate::hoppie::FlightContext,
    abgerufen: std::time::Instant,
}
static BUCHUNG: Mutex<Option<Buchung>> = Mutex::new(None);
const BUCHUNG_GILT: Duration = Duration::from_secs(12 * 3600);

/// `phpvms_get_bids` ruft das nach jedem erfolgreichen Abruf (leere Liste →
/// vergessen), das Abmelden mit leerer Liste. Eine OFP-Vorschau, zu der keine
/// Buchung (Abflug und Ziel) mehr passt, wird verworfen: Sonst zeigte die
/// Seite bis zu 12 h den stornierten Flug (Pruefbefund 09.12.2026).
pub(crate) fn buchung_merken(bids: &[api_client::Bid]) {
    let v = crate::hoppie::vorschau_jetzt();
    if v.callsign.is_some() && !vorschau_passt(&v, bids) {
        crate::hoppie::vorschau_verwerfen();
    }
    *BUCHUNG.lock().unwrap_or_else(|e| e.into_inner()) = bids.first().map(|b| Buchung {
        kontext: buchung_kontext(b),
        abgerufen: std::time::Instant::now(),
    });
}

/// Passt die Vorschau (Abflug und Ziel) zu einer der Buchungen? Beide Seiten
/// gleich normalisiert (trim + groß) wie `hoppie::vorschau_kontext`, nicht über
/// `protokoll::flughafen` (nur genau 4 Zeichen): sonst verwürfe jeder
/// Buchungsabruf die Vorschau bei VA-Plätzen mit anderer Kennung.
fn vorschau_passt(v: &crate::hoppie::FlightContext, bids: &[api_client::Bid]) -> bool {
    let feld = |s: &str| Some(s.trim().to_uppercase()).filter(|s| !s.is_empty());
    bids.iter().any(|b| {
        let dep = feld(&b.flight.dpt_airport_id);
        dep.is_some() && dep == v.dep_icao && feld(&b.flight.arr_airport_id) == v.dest_icao
    })
}

fn buchung_kontext(b: &api_client::Bid) -> crate::hoppie::FlightContext {
    let f = &b.flight;
    let airline = f.airline.as_ref().map(|a| a.icao.as_str()).unwrap_or("");
    crate::hoppie::FlightContext {
        callsign: protokoll::rufzeichen_vorschlag(None, f.callsign.as_deref(), airline, &f.flight_number),
        aircraft_type: None,
        dep_icao: protokoll::flughafen(&f.dpt_airport_id).ok(),
        dest_icao: protokoll::flughafen(&f.arr_airport_id).ok(),
    }
}

fn buchung_jetzt() -> crate::hoppie::FlightContext {
    BUCHUNG
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .filter(|b| b.abgerufen.elapsed() < BUCHUNG_GILT)
        .map(|b| b.kontext.clone())
        .unwrap_or_default()
}

/// Vor dem Flugstart: Rufzeichen und Typ aus dem in der Buchungsvorschau
/// geladenen OFP, sonst das Rufzeichen der naechsten Buchung, sonst die
/// zuletzt benutzten Werte. `simbrief_rufzeichen` nur mit OFP (die Seite
/// zeigt „SimBrief: …“ nur dann). Ohne Registrierung bleibt der SELCAL leer
/// (er ist je Registrierung gespeichert).
fn vorschlag_ohne_flug(
    e: &Einstellungen,
    vorschau: &crate::hoppie::FlightContext,
    buchung: &crate::hoppie::FlightContext,
    ofp_selcal: Option<String>,
) -> Vorschlag {
    let ofp_ruf = vorschau.callsign.as_deref().and_then(|c| protokoll::rufzeichen(c).ok());
    let ruf = ofp_ruf.clone().or_else(|| buchung.callsign.as_deref().and_then(|c| protokoll::rufzeichen(c).ok()));
    let typ = vorschau.aircraft_type.as_deref().and_then(|t| protokoll::flugzeugtyp(t).ok());
    Vorschlag {
        rufzeichen: ruf.clone().or_else(|| e.zuletzt_rufzeichen.clone()),
        // Nur der OFP-Typ ist „geplant“, der zuletzt benutzte nicht.
        geplant_typ: typ.clone(),
        typ: typ.or_else(|| e.zuletzt_typ.clone()),
        // Wie Handoff aus dem OFP (aircraft.selcal); je Flugzeug gespeichert gibt es
        // hier noch nicht, weil vor dem Start die Registrierung fehlt.
        selcal: ofp_selcal.as_deref().and_then(|s| protokoll::selcal(s).ok().flatten()),
        flugzeug: None,
        // Die Vorschau kennt nur das Rufzeichen; es steht auch fuer den Flug
        // (Kopfzeile und SimBrief-Zeile zeigten sonst „Flug —“).
        flugnummer: ruf,
        ofp: ofp_ruf.is_some(),
        simbrief_rufzeichen: ofp_ruf,
        zuletzt: e.zuletzt_rufzeichen.clone(),
    }
}

#[tauri::command(async)]
pub fn vatsim_status(app: AppHandle, hub: tauri::State<'_, VatsimHub>) -> VatsimStatus {
    let e = hub.einstellungen(&app);
    let vp = vpilot::erkennen(e.vpilot_pfad.as_deref());
    let (abflug, ziel) = flug_flughaefen(&app).unwrap_or((None, None));
    let flughaefen = [abflug.clone(), ziel.clone()].into_iter().flatten().collect();
    let stand = hub.lock().stand.clone();
    let in_der_luft = stand.netzwerk.as_ref().is_some_and(|n| n.abgehoben);
    VatsimStatus {
        unterstuetzt: cfg!(target_os = "windows"),
        vpilot_installiert: vp.exe.is_some(),
        vpilot_laeuft: vp.laeuft,
        plugin_installiert: vp.plugin_installiert,
        plugin_aktuell: vp.plugin_aktuell,
        plugin_enthalten: vpilot::PLUGIN_ENTHALTEN,
        stand,
        vorschlag: vorschlag(&app, &e),
        auto_wetter: e.auto_wetter,
        flughaefen,
        abflug,
        ziel,
        abgehoben: flug_abgehoben(&app) || in_der_luft,
        funk: funk_lesen(&app),
        vpilot_autostart: e.vpilot_autostart,
        pilotears_autostart: e.pilotears_autostart,
        geteilt: Geteilt { angeheftet: e.geteilt_angeheftet.clone(), anzeige: e.geteilt_anzeige.clone(), gelesen: hub.lock().gelesen.clone() },
    }
}

#[tauri::command(async)]
pub fn vatsim_vpilot_starten(app: AppHandle, hub: tauri::State<'_, VatsimHub>) -> Result<(), UiError> {
    if !cfg!(target_os = "windows") {
        return Err(nur_windows());
    }
    let e = hub.einstellungen(&app);
    vpilot::starten(e.vpilot_pfad.as_deref()).map_err(ui)
}

#[tauri::command(async)]
pub fn vatsim_plugin_installieren(app: AppHandle, hub: tauri::State<'_, VatsimHub>) -> Result<(), UiError> {
    if !cfg!(target_os = "windows") {
        return Err(nur_windows());
    }
    let e = hub.einstellungen(&app);
    vpilot::plugin_installieren(e.vpilot_pfad.as_deref()).map_err(ui)?;
    melden(&app);
    Ok(())
}

#[derive(Debug, Deserialize)]
pub struct VerbindenArgs {
    pub rufzeichen: String,
    #[serde(default)]
    pub typ: String,
    #[serde(default)]
    pub selcal: String,
    #[serde(default)]
    pub beobachter: bool,
    /// Store the SELCAL for this aircraft (registration/type key).
    #[serde(default)]
    pub flugzeug: Option<String>,
}

#[tauri::command]
pub async fn vatsim_verbinden(app: AppHandle, args: VerbindenArgs) -> Result<(), UiError> {
    let hub = app.state::<VatsimHub>();
    let rufzeichen = protokoll::rufzeichen(&args.rufzeichen).map_err(ui)?;
    if args.beobachter {
        hub.anfrage("connect_observer", json!({ "callsign": rufzeichen })).await?;
        return Ok(());
    }
    let typ = protokoll::flugzeugtyp(&args.typ).map_err(ui)?;
    let selcal = protokoll::selcal(&args.selcal).map_err(ui)?;
    hub.anfrage("connect", json!({ "callsign": rufzeichen, "type_code": typ, "selcal": selcal.clone().unwrap_or_default() })).await?;
    let schluessel = args.flugzeug.map(|k| k.trim().to_uppercase()).filter(|k| !k.is_empty());
    hub.einstellungen_aendern(&app, |e| {
        e.zuletzt_rufzeichen = Some(rufzeichen.clone());
        e.zuletzt_typ = Some(typ.clone());
        if let Some(k) = schluessel {
            match &selcal {
                Some(s) => {
                    e.selcal_je_flugzeug.insert(k, s.clone());
                }
                None => {
                    e.selcal_je_flugzeug.remove(&k);
                }
            }
        }
    })?;
    Ok(())
}

#[tauri::command]
pub async fn vatsim_trennen(app: AppHandle) -> Result<(), UiError> {
    app.state::<VatsimHub>().anfrage("disconnect", json!({})).await.map(|_| ())
}

#[tauri::command]
pub async fn vatsim_metar_anfordern(app: AppHandle, station: String) -> Result<(), UiError> {
    let st = protokoll::flughafen(&station).map_err(ui)?;
    app.state::<VatsimHub>().anfrage("request_metar", json!({ "station": st })).await.map(|_| ())
}

#[tauri::command]
pub async fn vatsim_atis_anfordern(app: AppHandle, rufzeichen: String) -> Result<(), UiError> {
    let cs = protokoll::rufzeichen(&rufzeichen).map_err(ui)?;
    app.state::<VatsimHub>().anfrage("request_atis", json!({ "callsign": cs })).await.map(|_| ())
}

/// Private message when `an` is set, otherwise a text radio message on the
/// current transmit frequency.
#[tauri::command]
pub async fn vatsim_nachricht_senden(app: AppHandle, an: Option<String>, text: String) -> Result<(), UiError> {
    let hub = app.state::<VatsimHub>();
    let text = protokoll::nachrichtentext(&text).map_err(ui)?;
    let an = match an.as_deref().map(str::trim).filter(|a| !a.is_empty()) {
        Some(a) => Some(protokoll::rufzeichen(a).map_err(ui)?),
        None => None,
    };
    match &an {
        Some(to) => hub.anfrage("send_private", json!({ "to": to, "message": text })).await?,
        None => hub.anfrage("send_radio", json!({ "message": text })).await?,
    };
    hub.lock().stand.eigene_nachricht(jetzt_ms(), an, text);
    melden(&app);
    Ok(())
}

#[tauri::command]
pub async fn vatsim_mode_c(app: AppHandle, an: bool) -> Result<(), UiError> {
    app.state::<VatsimHub>().anfrage("set_mode_c", json!({ "on": an })).await.map(|_| ())
}

#[tauri::command]
pub async fn vatsim_ident(app: AppHandle) -> Result<(), UiError> {
    app.state::<VatsimHub>().anfrage("squawk_ident", json!({})).await.map(|_| ())
}

/// Funk/Transponder im Simulator setzen (Funkfeld). Geprueft wird vor der
/// Plattform, damit ein falscher Wert ueberall denselben Fehler ergibt.
#[tauri::command(async)]
pub fn vatsim_funk(app: AppHandle, eingriff: sim_core::funk::FunkEingriff) -> Result<(), UiError> {
    eingriff.msfs().map_err(funk_fehler)?;
    funk_schreiben(&app, eingriff)
}

fn funk_fehler(f: sim_core::funk::FunkFehler) -> UiError {
    UiError::new(f.code(), "Ungueltiger Wert fuer Funk oder Transponder")
}

#[cfg(target_os = "windows")]
fn funk_schreiben(app: &AppHandle, eingriff: sim_core::funk::FunkEingriff) -> Result<(), UiError> {
    if !crate::read_sim_config(app).kind.is_msfs() {
        return Err(UiError::new("nur_msfs", "Funk setzen geht nur mit MSFS"));
    }
    let state = app.state::<AppState>();
    let a = state.msfs.lock().map_err(|_| UiError::new("nur_msfs", "MSFS-Anbindung belegt"))?;
    a.funk_eingreifen(eingriff).map_err(funk_fehler)
}

#[cfg(not(target_os = "windows"))]
fn funk_schreiben(_app: &AppHandle, _eingriff: sim_core::funk::FunkEingriff) -> Result<(), UiError> {
    Err(nur_windows())
}

#[tauri::command]
pub fn vatsim_selcal_quittieren(app: AppHandle, hub: tauri::State<'_, VatsimHub>) {
    hub.lock().stand.selcal = None;
    melden(&app);
}

#[tauri::command]
pub fn vatsim_auto_wetter_setzen(app: AppHandle, hub: tauri::State<'_, VatsimHub>, an: bool) -> Result<(), UiError> {
    hub.einstellungen_aendern(&app, |e| e.auto_wetter = an)?;
    if an {
        // Braucht die Flughäfen des Flugs und damit die Flugdaten-Sperre.
        let app = app.clone();
        tauri::async_runtime::spawn_blocking(move || app.state::<VatsimHub>().auto_wetter(&app));
    }
    melden(&app);
    Ok(())
}

/// Geteilter Stand für PC und Tablet (R5, R11, R18): `feld` = angeheftet |
/// anzeige | gelesen. Anheften und Anzeige bleiben gespeichert, der Lesestand
/// nur bis zum Beenden (er hängt an der Plugin-Sitzung).
#[tauri::command]
pub fn vatsim_geteilt_setzen(app: AppHandle, hub: tauri::State<'_, VatsimHub>, feld: String, wert: Value) -> Result<(), UiError> {
    geteilt_pruefen(&feld, &wert)?;
    match feld.as_str() {
        "angeheftet" => {
            let liste = wert.as_array().into_iter().flatten().filter_map(|c| c.as_str().map(str::to_owned)).collect();
            hub.einstellungen_aendern(&app, |e| e.geteilt_angeheftet = liste)?;
        }
        "anzeige" => {
            hub.einstellungen_aendern(&app, |e| e.geteilt_anzeige = Some(wert))?;
        }
        _ => hub.lock().gelesen = Some(wert),
    }
    melden(&app);
    Ok(())
}

/// Mitstarten von vPilot bzw. Pilot Ears mit AeroACARS (Einstellungen).
#[tauri::command]
pub fn vatsim_autostart_setzen(app: AppHandle, hub: tauri::State<'_, VatsimHub>, programm: String, an: bool) -> Result<(), UiError> {
    match programm.as_str() {
        "vpilot" => hub.einstellungen_aendern(&app, |e| e.vpilot_autostart = an)?,
        "pilotears" => hub.einstellungen_aendern(&app, |e| e.pilotears_autostart = an)?,
        _ => return Err(UiError::new("unbekanntes_programm", "Unbekanntes Programm")),
    };
    melden(&app);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geteilt_pruefen_nimmt_nur_gueltiges() {
        assert!(geteilt_pruefen("angeheftet", &serde_json::json!(["EDDF_TWR", "EDGG_KTG_CTR"])).is_ok());
        assert!(geteilt_pruefen("angeheftet", &serde_json::json!([1])).is_err());
        assert!(geteilt_pruefen("angeheftet", &serde_json::json!([""])).is_err());
        let viele: Vec<String> = (0..51).map(|i| format!("X{i}_CTR")).collect();
        assert!(geteilt_pruefen("angeheftet", &serde_json::json!(viele)).is_err());
        assert!(geteilt_pruefen("anzeige", &serde_json::json!({ "vorlage": "standard" })).is_ok());
        assert!(geteilt_pruefen("anzeige", &serde_json::json!("standard")).is_err());
        assert!(geteilt_pruefen("gelesen", &serde_json::json!({ "x": "y".repeat(20_000) })).is_err());
        assert_eq!(geteilt_pruefen("passwort", &serde_json::json!({})).unwrap_err().code, "unbekanntes_feld");
    }

    #[test]
    fn alte_vatsim_json_ohne_geteilte_felder_laedt() {
        let e: Einstellungen = serde_json::from_str(r#"{"auto_wetter":false}"#).unwrap();
        assert!(e.geteilt_angeheftet.is_empty() && e.geteilt_anzeige.is_none() && !e.auto_wetter);
    }

    #[test]
    fn vor_dem_flugstart_kommen_rufzeichen_und_typ_aus_der_buchungsvorschau() {
        // Feldbefund 09.12.2026: BTX566 gebucht, OFP geladen, nicht gestartet →
        // Felder waren leer und „Kein gebuchter Flug“.
        let e = Einstellungen { zuletzt_rufzeichen: Some("DLH4TK".into()), zuletzt_typ: Some("B738".into()), ..Default::default() };
        let v = crate::hoppie::FlightContext {
            callsign: Some("BTX566".into()),
            aircraft_type: Some("A319".into()),
            dep_icao: Some("LHBP".into()),
            dest_icao: Some("EPWA".into()),
        };
        let keine = crate::hoppie::FlightContext::default();
        let x = vorschlag_ohne_flug(&e, &v, &keine, None);
        assert_eq!(x.rufzeichen.as_deref(), Some("BTX566"));
        assert_eq!(x.simbrief_rufzeichen.as_deref(), Some("BTX566"));
        assert_eq!(x.typ.as_deref(), Some("A319"));
        assert_eq!(x.flugnummer.as_deref(), Some("BTX566"));
        assert_eq!(x.zuletzt.as_deref(), Some("DLH4TK"));
        assert_eq!(x.selcal, None);
        // SELCAL aus dem OFP, normalisiert wie die Eingabe; ungueltig → keiner.
        assert_eq!(vorschlag_ohne_flug(&e, &v, &keine, Some("abcd".into())).selcal.as_deref(), Some("AB-CD"));
        assert_eq!(vorschlag_ohne_flug(&e, &v, &keine, Some("ZZZZ".into())).selcal, None);
        // Abflug/Ziel aus der Vorschau, ohne Buchungs-Rueckfall.
        let s = |x: &str| Some(x.to_string());
        assert_eq!(flughaefen_aus((v.dep_icao.clone(), v.dest_icao.clone()), ("", "")), (s("LHBP"), s("EPWA")));
        // Ohne Vorschau: wie bisher die zuletzt benutzten Werte, keine Flughaefen.
        let leer = vorschlag_ohne_flug(&e, &keine, &keine, None);
        assert_eq!(leer.rufzeichen.as_deref(), Some("DLH4TK"));
        assert_eq!(leer.typ.as_deref(), Some("B738"));
        assert_eq!(leer.simbrief_rufzeichen, None);
        assert_eq!(leer.flugnummer, None);
        assert_eq!(flughaefen_aus((None, None), ("", "")), (None, None));
        // Nur Buchung ohne OFP: Rufzeichen aus der Buchung, Typ zuletzt, KEIN
        // SimBrief-Rufzeichen (die Seite zeigt dann „kein OFP“); der OFP geht vor.
        let b = crate::hoppie::FlightContext { callsign: Some("BTX566".into()), aircraft_type: None, dep_icao: Some("LHBP".into()), dest_icao: Some("EPWA".into()) };
        let nur = vorschlag_ohne_flug(&e, &keine, &b, None);
        assert_eq!(nur.rufzeichen.as_deref(), Some("BTX566"));
        assert_eq!(nur.flugnummer.as_deref(), Some("BTX566"));
        assert_eq!(nur.simbrief_rufzeichen, None);
        assert_eq!(nur.typ.as_deref(), Some("B738"));
        let ofp = crate::hoppie::FlightContext { callsign: Some("BTX9KC".into()), ..v.clone() };
        assert_eq!(vorschlag_ohne_flug(&e, &ofp, &b, None).rufzeichen.as_deref(), Some("BTX9KC"));
        assert_eq!(flughaefen_aus((None, None), ("LHBP", "EPWA")), (s("LHBP"), s("EPWA")));
    }

    #[test]
    fn die_naechste_buchung_wird_gemerkt_und_mit_leerer_liste_vergessen() {
        let bid: api_client::Bid = serde_json::from_value(serde_json::json!({
            "id": 7, "user_id": 1, "flight_id": "f1",
            "flight": { "id": "f1", "flight_number": "566", "dpt_airport_id": "lhbp", "arr_airport_id": "EPWA",
                        "airline": { "id": 3, "icao": "BTX", "iata": "", "name": "Airservice" } }
        })).expect("bid");
        let k = buchung_kontext(&bid);
        assert_eq!(k.callsign.as_deref(), Some("BTX566"));
        assert_eq!(k.dep_icao.as_deref(), Some("LHBP"));
        assert_eq!(k.dest_icao.as_deref(), Some("EPWA"));
        buchung_merken(std::slice::from_ref(&bid));
        assert_eq!(buchung_jetzt().callsign.as_deref(), Some("BTX566"));
        buchung_merken(&[]);
        assert_eq!(buchung_jetzt().callsign, None);

        // Vorschau gegen die Buchungen (Pruefbefund 09.12.2026): passt nur mit
        // gleichem Abflug UND Ziel.
        let vorschau = |dep: &str, arr: &str| crate::hoppie::FlightContext {
            callsign: Some("BTX566".into()), aircraft_type: Some("A319".into()), dep_icao: Some(dep.into()), dest_icao: Some(arr.into()),
        };
        assert!(vorschau_passt(&vorschau("LHBP", "EPWA"), std::slice::from_ref(&bid)));
        assert!(!vorschau_passt(&vorschau("LHBP", "EDDF"), std::slice::from_ref(&bid)));
        assert!(!vorschau_passt(&vorschau("LHBP", "EPWA"), &[]));
        // VA-Platz ohne 4-Zeichen-Kennung: gleiche Normalisierung wie die Vorschau.
        let va: api_client::Bid = serde_json::from_value(serde_json::json!({
            "id": 8, "user_id": 1, "flight_id": "f2",
            "flight": { "id": "f2", "flight_number": "1", "dpt_airport_id": " xy1 ", "arr_airport_id": "EPWA" }
        })).expect("bid");
        assert!(vorschau_passt(&vorschau("XY1", "EPWA"), std::slice::from_ref(&va)));
        // Stornierte Buchung / leere Liste verwirft die gemerkte Vorschau.
        // (Nur der Verwerf-Weg: andere Tests duerfen die globale Vorschau
        // parallel leeren, ein „bleibt stehen“ waere unzuverlaessig.)
        crate::hoppie::vorschau_merken("BTX566".into(), "LHBP", "EDDF", "A319", None);
        buchung_merken(std::slice::from_ref(&bid));
        assert_eq!(crate::hoppie::vorschau_jetzt().callsign, None, "fremde Strecke muss verworfen werden");
        crate::hoppie::vorschau_merken("BTX566".into(), "LHBP", "EPWA", "A319", None);
        buchung_merken(&[]);
        assert_eq!(crate::hoppie::vorschau_jetzt().callsign, None, "leere Liste muss die Vorschau verwerfen");
    }

    #[test]
    fn ofp_merker_und_geplanter_typ_nur_mit_ofp() {
        let e = Einstellungen { zuletzt_typ: Some("B738".into()), ..Default::default() };
        let keine = crate::hoppie::FlightContext::default();
        let ofp = crate::hoppie::FlightContext { callsign: Some("BTX566".into()), aircraft_type: Some("A319".into()), dep_icao: Some("LHBP".into()), dest_icao: Some("EPWA".into()) };
        let buchung = crate::hoppie::FlightContext { callsign: Some("BTX566".into()), aircraft_type: None, dep_icao: Some("LHBP".into()), dest_icao: Some("EPWA".into()) };
        let mit = vorschlag_ohne_flug(&e, &ofp, &buchung, None);
        assert!(mit.ofp);
        assert_eq!(mit.geplant_typ.as_deref(), Some("A319"));
        // Nur Buchung: der zuletzt benutzte Typ steht im Feld, ist aber nicht „geplant“.
        let nur = vorschlag_ohne_flug(&e, &keine, &buchung, None);
        assert!(!nur.ofp);
        assert_eq!(nur.typ.as_deref(), Some("B738"));
        assert_eq!(nur.geplant_typ, None);
        let leer = vorschlag_ohne_flug(&e, &keine, &keine, None);
        assert!(!leer.ofp);
        assert_eq!(leer.geplant_typ, None);
    }

    #[test]
    fn funk_aus_dem_schnappschuss() {
        assert_eq!(funk_aus(None), Funk::default());
        let s = sim_core::SimSnapshot {
            com1_mhz: Some(123.725),
            com1_standby_mhz: Some(118.008_33),
            com2_mhz: Some(0.0),
            com_sendet: Some(1),
            com1_hoert: Some(true),
            transponder_code: Some(7000),
            ..Default::default()
        };
        let f = funk_aus(Some(&s));
        assert!(f.verfuegbar);
        assert_eq!(f.com1_aktiv_khz, Some(123_725));
        assert_eq!(f.com1_standby_khz, Some(118_010), "8,33-kHz-Frequenz auf den Kanalnamen");
        assert_eq!(f.com2_aktiv_khz, None, "0 MHz ist kein Wert");
        assert_eq!((f.sendet, f.com1_hoert, f.com2_hoert, f.squawk), (Some(1), Some(true), None, Some(7000)));
        assert_eq!(khz(Some(f32::NAN)), None);
        assert_eq!((f.xpdr_modus.clone(), f.strom), (None, None));
        assert_eq!(f.position, None, "0/0 ist keine Position");
    }

    #[test]
    fn funk_traegt_transponder_strom_und_position() {
        let s = sim_core::SimSnapshot {
            lat: 50.03,
            lon: 8.57,
            altitude_msl_ft: 5000.0,
            altitude_agl_ft: 4640.0,
            groundspeed_kt: 250.0,
            on_ground: false,
            heading_deg_true: 274.5,
            heading_deg_magnetic: 271.0,
            xpdr_mode_label: Some("ALT".into()),
            avionics_master: Some(true),
            com_strom: Some(false),
            ..Default::default()
        };
        let f = funk_aus(Some(&s));
        assert_eq!(f.xpdr_modus.as_deref(), Some("ALT"));
        assert_eq!(f.strom, Some(false));
        let p = f.position.unwrap();
        assert_eq!((p.lat, p.agl_ft, p.gs_kt, p.am_boden), (50.03, 4640.0, 250.0, false));
        // Rechtweisend, nicht magnetisch (Strahl gegen Umrisse in Grad-Koordinaten).
        assert_eq!(p.kurs_deg, 274.5);
        let leer = sim_core::SimSnapshot { xpdr_mode_label: Some("  ".into()), ..Default::default() };
        assert_eq!(funk_aus(Some(&leer)).xpdr_modus, None);
    }

    #[test]
    fn flughaefen_aus_dem_ofp_sonst_aus_der_buchung() {
        let s = |x: &str| Some(x.to_string());
        assert_eq!(flughaefen_aus((s("EDDM"), s("LOWW")), ("EDDF", "LOWS")), (s("EDDM"), s("LOWW")));
        assert_eq!(flughaefen_aus((None, None), ("EDDF", "LOWS")), (s("EDDF"), s("LOWS")));
        // Unbrauchbarer OFP-Wert fällt auf die Buchung zurück.
        assert_eq!(flughaefen_aus((s("x"), None), ("EDDF", "LOWS")), (s("EDDF"), s("LOWS")));
    }

    #[test]
    fn autostart_standard_pilotears_an_vpilot_aus() {
        let e: Einstellungen = serde_json::from_str("{}").unwrap();
        assert!(!e.vpilot_autostart);
        assert!(e.pilotears_autostart);
    }

    #[test]
    fn funk_falscher_wert_wird_vor_der_plattform_abgelehnt() {
        let e = sim_core::funk::FunkEingriff::Squawk { code: 7800 };
        assert_eq!(e.msfs().map_err(funk_fehler).unwrap_err().code, "ungueltiger_squawk");
    }

    #[test]
    fn einstellungen_vertragen_alte_und_fremde_dateien() {
        let e: Einstellungen = serde_json::from_str("{}").unwrap();
        assert!(e.auto_wetter, "Standard: Wetter automatisch");
        let e: Einstellungen = serde_json::from_str(r#"{"auto_wetter":false,"unbekannt":1}"#).unwrap();
        assert!(!e.auto_wetter);
    }

    #[tokio::test]
    async fn anfrage_ohne_plugin_meldet_klaren_fehler() {
        let hub = VatsimHub::default();
        let e = hub.anfrage("ping", json!({})).await.unwrap_err();
        assert_eq!(e.code, "plugin_nicht_verbunden");
    }

    #[tokio::test]
    async fn anfrage_bekommt_ihre_antwort_und_trennen_beendet_offene() {
        let hub = std::sync::Arc::new(VatsimHub::default());
        let (tx, mut rx) = mpsc::unbounded_channel();
        hub.verbunden(tx);

        // Antwort zuordnen: Plugin antwortet mit derselben id.
        let h = hub.clone();
        let warte = tokio::spawn(async move { h.anfrage("request_metar", json!({"station":"EDDF"})).await });
        let zeile = rx.recv().await.unwrap();
        let v: Value = serde_json::from_str(&zeile).unwrap();
        assert_eq!(v["cmd"], "request_metar");
        let id = v["id"].as_u64().unwrap();
        let antwort = protokoll::zeile_lesen(&format!(r#"{{"id":{id},"ok":false,"error":{{"code":"not_connected","message":"x"}}}}"#)).unwrap();
        if let protokoll::Eingang::Antwort { id, ergebnis } = antwort {
            let tx = hub.lock().offen.remove(&id).unwrap();
            tx.send(ergebnis).unwrap();
        }
        assert_eq!(warte.await.unwrap().unwrap_err().code, "not_connected");

        // Offene Anfrage + Trennen → sofort Fehler statt 10 s warten.
        let h = hub.clone();
        let warte = tokio::spawn(async move { h.anfrage("disconnect", json!({})).await });
        let _ = rx.recv().await.unwrap();
        hub.getrennt();
        assert_eq!(warte.await.unwrap().unwrap_err().code, "plugin_getrennt");
        assert!(!hub.lock().stand.plugin_verbunden);
    }
}
