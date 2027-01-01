//! Pilot Ears (Funk-Audio) aus AeroACARS fernsteuern. Nur Windows.
//!
//! Pilot Ears bleibt ein eigenes Programm (eigenes Repo). AeroACARS ist
//! Client der Pipe `\\.\pipe\PilotEars.v1` (API 1, README von Pilot Ears,
//! Abschnitt „Fernsteuerung / Remote control (API)“): eine JSON-Nachricht je
//! Zeile, Anfrage `{id,cmd,args}`, Antwort `{id,ok,result|error}`, Ereignis
//! `{event,data}` — dasselbe Format wie die vPilot-Brücke, darum teilen sich
//! beide `protokoll::zeile_lesen`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};
use tokio::sync::{mpsc, oneshot};

use super::protokoll::{self, Fehler};
use crate::UiError;

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub const PIPE_NAME: &str = r"\\.\pipe\PilotEars.v1";
pub const API: i64 = 1;
const ANTWORT_FRIST: Duration = Duration::from_secs(8);
/// Pegel für die Anzeige; die Seite fragt zweimal je Sekunde.
// 30 Hz wie die Anzeige im Programm selbst (ScopeView: 5 s bei 30 fps); mit
// 10 Hz und Abfrage alle 250 ms gingen Spitzen verloren und die Kurve ruckelte
// (Feldbefund 09.12.2026). Pilot Ears erlaubt 0–30.
const PEGEL_HZ: u32 = 30;
/// Pegelverlauf für die Grafik: 5 s bei 30 Hz, wie im Programm.
const VERLAUF_PUNKTE: usize = 150;
/// Befehle, die die Oberfläche schicken darf. Nicht dabei: `shutdown` (das
/// Programm gehört dem Piloten), `subscribeMeters` und `hello` (macht die
/// Verbindung selbst).
pub const ERLAUBT: &[&str] = &[
    "getStatus",
    "getDevices",
    "start",
    "stop",
    "getConfig",
    "setConfig",
    "listPresets",
    "applyPreset",
    "autoDetectDiscord",
    "testDucking",
    "showWindow",
    "setBypass",
    "playTestTone",
];

#[derive(Default)]
pub struct PilotEarsHub {
    innen: Mutex<Innen>,
    naechste_id: AtomicU64,
}

#[derive(Default)]
struct Innen {
    sender: Option<mpsc::UnboundedSender<String>>,
    offen: HashMap<u64, oneshot::Sender<Result<Value, Fehler>>>,
    api: Option<i64>,
    app_version: Option<String>,
    status: Option<Value>,
    pegel: Option<Value>,
    /// Geglätteter Verlauf [Eingang dB, Kopfhörer dB, Discord-Absenkung 0..1].
    verlauf: std::collections::VecDeque<[f32; 3]>,
    /// Zahl aller bisher angehängten Punkte (die Seite rechnet daraus den Lauf).
    verlauf_nr: u64,
    presets: Option<Value>,
    letzter_fehler: Option<Value>,
    exe: Option<(Option<PathBuf>, Instant)>,
    /// Läuft PilotEars.exe, und seit wann (Laufzeit laut System)? Nur ohne
    /// fertige Verbindung gefragt, 5 s zwischengespeichert.
    prozess: Option<(Option<Duration>, Instant)>,
    /// Seit wann der Prozess läuft, ohne dass eine Verbindung zustande kommt
    /// (Pipe zu oder hello gescheitert, P5); ab dem Prozessstart gerechnet.
    ohne_pipe_seit: Option<Instant>,
    /// Gescheiterte hello-Versuche auf dieser Pipe (`getrennt` setzt zurück).
    hello_fehlversuche: u32,
}

/// Ab so vielen gescheiterten hello-Versuchen meldet die Seite „antwortet nicht“.
const HELLO_AUFGEBEN_NACH: u32 = 3;

/// So lange darf ein laufendes Pilot Ears brauchen, bis die Pipe aufgeht
/// (Start dauert, die Schleife versucht es alle 3 s). Erst danach gilt es
/// als „zu alt“ (Version ohne Pipe, vor 2.0.0).
const ZU_ALT_NACH: Duration = Duration::from_secs(10);

/// P5: „zu alt“ nur, wenn der Prozess schon eine Weile ohne Pipe läuft. Eine
/// offene Pipe hat nur 2.0+; scheitert dort hello, versucht `einrichten` es
/// erneut (Seite: „startet“), statt fälschlich zum Update aufzufordern.
fn zu_alt(prozess: bool, pipe: bool, ohne_pipe_seit: Option<Instant>, jetzt: Instant) -> bool {
    prozess && !pipe && ohne_pipe_seit.is_some_and(|s| jetzt.duration_since(s) >= ZU_ALT_NACH)
}

/// Pause zwischen zwei hello-Versuchen auf offener Pipe.
const HELLO_PAUSE: Duration = Duration::from_secs(3);

/// Startzeitpunkt aus der Laufzeit des Prozesses; ein schon lange laufendes
/// altes Pilot Ears gilt so sofort als „zu alt“, nicht erst 10 s nach dem
/// Öffnen der Seite.
fn prozess_start(jetzt: Instant, laufzeit: Option<Duration>) -> Instant {
    laufzeit.and_then(|l| jetzt.checked_sub(l)).unwrap_or(jetzt)
}

/// Was die Seite anzeigt.
#[derive(Debug, Serialize, PartialEq)]
pub struct PilotEarsStatus {
    pub unterstuetzt: bool,
    pub installiert: bool,
    pub verbunden: bool,
    pub api: Option<i64>,
    pub app_version: Option<String>,
    /// Status-Objekt von Pilot Ears, unverändert (`running`, `state`, `preset`, …).
    pub status: Option<Value>,
    /// Letztes `meters`-Ereignis, unverändert.
    pub pegel: Option<Value>,
    /// Geglätteter Pegelverlauf (älteste zuerst), [ein dB, aus dB, Absenkung].
    pub verlauf: Vec<[f32; 3]>,
    /// Laufende Nummer des letzten Verlaufspunkts.
    pub verlauf_nr: u64,
    pub presets: Option<Value>,
    pub letzter_fehler: Option<Value>,
    /// Das Programm läuft (mit oder ohne Pipe).
    pub prozess_laeuft: bool,
    /// Es läuft seit mindestens `ZU_ALT_NACH` ohne Pipe: eine Version ohne
    /// Fernsteuerung (vor 2.0.0). Kurz nach dem Start ist das noch kein Befund.
    pub zu_alt: bool,
    /// Pipe offen, aber hello scheitert wiederholt: Pilot Ears hängt.
    pub antwortet_nicht: bool,
}

/// Wie Pilot Ears selbst (MainWindow `Smooth`): schnell hoch, sanft runter;
/// runde Kurven statt Sägezahn.
fn glaetten(gezeigt: f64, jetzt: f64) -> f64 {
    gezeigt + (jetzt - gezeigt) * if jetzt > gezeigt { 0.55 } else { 0.12 }
}

impl Innen {
    fn verlauf_anhaengen(&mut self, daten: &Value) {
        let db = |k: &str| daten.get(k).and_then(Value::as_f64).filter(|v| v.is_finite()).unwrap_or(-60.0).clamp(-60.0, 0.0);
        let (ein_alt, aus_alt) = self.verlauf.back().map(|p| (p[0] as f64, p[1] as f64)).unwrap_or((-60.0, -60.0));
        let duck = (1.0 - daten.get("discordLevel").and_then(Value::as_f64).unwrap_or(1.0)).clamp(0.0, 1.0);
        self.verlauf.push_back([glaetten(ein_alt, db("inPeak")) as f32, glaetten(aus_alt, db("outPeak")) as f32, duck as f32]);
        while self.verlauf.len() > VERLAUF_PUNKTE {
            self.verlauf.pop_front();
        }
        self.verlauf_nr += 1;
    }
}

impl PilotEarsHub {
    fn lock(&self) -> std::sync::MutexGuard<'_, Innen> {
        self.innen.lock().unwrap_or_else(|p| p.into_inner())
    }

    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub(crate) fn verbunden(&self, sender: mpsc::UnboundedSender<String>) {
        self.lock().sender = Some(sender);
    }

    /// Verbindung weg: offene Anfragen enden (ihr Absender fällt weg), alle
    /// gemerkten Werte verfallen — die Seite zeigt dann „nicht verbunden“.
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub(crate) fn getrennt(&self) {
        let mut i = self.lock();
        let exe = i.exe.take();
        *i = Innen { exe, ..Innen::default() };
    }

    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub(crate) fn zeile(&self, zeile: &str) {
        let Some(eingang) = protokoll::zeile_lesen(zeile) else {
            tracing::debug!(len = zeile.len(), "pilotears: unlesbare Zeile");
            return;
        };
        let mut i = self.lock();
        match eingang {
            protokoll::Eingang::Antwort { id, ergebnis } => {
                if let Some(tx) = i.offen.remove(&id) {
                    let _ = tx.send(ergebnis);
                }
            }
            protokoll::Eingang::Ereignis { name, daten } => match name.as_str() {
                "status" => i.status = Some(daten),
                "meters" => {
                    i.verlauf_anhaengen(&daten);
                    i.pegel = Some(daten);
                }
                "error" => i.letzter_fehler = Some(daten),
                _ => {}
            },
        }
    }

    pub(crate) async fn anfrage(&self, cmd: &str, args: Value) -> Result<Value, UiError> {
        let id = self.naechste_id.fetch_add(1, Ordering::Relaxed) + 1;
        let (tx, rx) = oneshot::channel();
        {
            let mut i = self.lock();
            let Some(sender) = i.sender.clone() else {
                return Err(UiError::new("pilotears_nicht_verbunden", "Pilot Ears läuft nicht"));
            };
            i.offen.insert(id, tx);
            if sender.send(protokoll::befehl_zeile(id, cmd, args)).is_err() {
                i.offen.remove(&id);
                return Err(UiError::new("pilotears_nicht_verbunden", "Pilot Ears läuft nicht"));
            }
        }
        match tokio::time::timeout(ANTWORT_FRIST, rx).await {
            Ok(Ok(r)) => r.map_err(|f| UiError::new(&f.code, f.message)),
            Ok(Err(_)) => Err(UiError::new("pilotears_getrennt", "Verbindung zu Pilot Ears getrennt")),
            Err(_) => {
                self.lock().offen.remove(&id);
                Err(UiError::new("pilotears_zeitueberschreitung", "Pilot Ears hat nicht geantwortet"))
            }
        }
    }

    /// Nach dem Verbinden: begrüßen, Pegel abonnieren, Presets und Status holen.
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub(crate) async fn einrichten(&self) {
        // Scheitert hello (z. B. Pilot Ears blockiert kurz), solange die Pipe
        // offen ist erneut versuchen; endet mit der Verbindung.
        loop {
            match self.anfrage("hello", json!({ "client": "AeroACARS", "clientVersion": env!("CARGO_PKG_VERSION") })).await {
                Ok(v) => {
                    let api = v.get("api").and_then(Value::as_i64);
                    if api != Some(API) {
                        tracing::warn!(?api, erwartet = API, "pilotears: andere API-Fassung");
                    }
                    let mut i = self.lock();
                    i.api = api;
                    i.app_version = v.get("appVersion").and_then(Value::as_str).map(str::to_string);
                    break;
                }
                Err(e) if e.code == "pilotears_nicht_verbunden" || e.code == "pilotears_getrennt" => return,
                Err(e) => {
                    tracing::debug!(code = %e.code, "pilotears: hello fehlgeschlagen, neuer Versuch");
                    self.lock().hello_fehlversuche += 1;
                    tokio::time::sleep(HELLO_PAUSE).await;
                    if self.lock().sender.is_none() {
                        return;
                    }
                }
            }
        }
        let _ = self.anfrage("subscribeMeters", json!({ "hz": PEGEL_HZ })).await;
        if let Ok(p) = self.anfrage("listPresets", json!({})).await {
            self.lock().presets = Some(p);
        }
        if let Ok(s) = self.anfrage("getStatus", json!({})).await {
            self.lock().status = Some(s);
        }
    }

    /// Nach einem Befehl, der Presets ändert, die Liste neu holen.
    async fn presets_neu(&self) {
        if let Ok(p) = self.anfrage("listPresets", json!({})).await {
            self.lock().presets = Some(p);
        }
    }

    fn exe(&self) -> Option<PathBuf> {
        let mut i = self.lock();
        match &i.exe {
            Some((pfad, wann)) if wann.elapsed() < Duration::from_secs(10) => pfad.clone(),
            _ => {
                let pfad = exe_finden();
                i.exe = Some((pfad.clone(), Instant::now()));
                pfad
            }
        }
    }

    fn prozess_laeuft(&self) -> bool {
        let mut i = self.lock();
        if i.sender.is_some() && i.api.is_some() {
            i.ohne_pipe_seit = None;
            return true;
        }
        // Pipe offen, aber hello steht aus oder scheiterte: zählt wie keine Pipe.
        let laufzeit = match i.prozess {
            Some((l, wann)) if wann.elapsed() < Duration::from_secs(5) => l,
            _ => {
                let l = if i.sender.is_some() { Some(Duration::ZERO) } else { prozess_suchen() };
                i.prozess = Some((l, Instant::now()));
                l
            }
        };
        let ja = i.sender.is_some() || laufzeit.is_some();
        if ja {
            let start = prozess_start(Instant::now(), laufzeit.filter(|_| i.sender.is_none()));
            i.ohne_pipe_seit.get_or_insert(start);
        } else {
            i.ohne_pipe_seit = None;
        }
        ja
    }

    fn status(&self, unterstuetzt: bool) -> PilotEarsStatus {
        let installiert = unterstuetzt && self.exe().is_some();
        let prozess_laeuft = unterstuetzt && self.prozess_laeuft();
        let i = self.lock();
        PilotEarsStatus {
            unterstuetzt,
            installiert,
            verbunden: i.sender.is_some() && i.api.is_some(),
            api: i.api,
            app_version: i.app_version.clone(),
            status: i.status.clone(),
            pegel: i.pegel.clone(),
            verlauf: i.verlauf.iter().copied().collect(),
            verlauf_nr: i.verlauf_nr,
            presets: i.presets.clone(),
            letzter_fehler: i.letzter_fehler.clone(),
            prozess_laeuft,
            zu_alt: zu_alt(prozess_laeuft, i.sender.is_some(), i.ohne_pipe_seit, Instant::now()),
            antwortet_nicht: i.sender.is_some() && i.api.is_none() && i.hello_fehlversuche >= HELLO_AUFGEBEN_NACH,
        }
    }
}

/// Laufzeit von PilotEars.exe, `None` = läuft nicht.
fn prozess_suchen() -> Option<Duration> {
    #[cfg(target_os = "windows")]
    {
        use sysinfo::{ProcessRefreshKind, RefreshKind, System};
        let sys = System::new_with_specifics(RefreshKind::new().with_processes(ProcessRefreshKind::new()));
        return sys
            .processes()
            .values()
            .filter(|p| p.name().eq_ignore_ascii_case("PilotEars.exe"))
            .map(|p| Duration::from_secs(p.run_time()))
            .max();
    }
    #[allow(unreachable_code)]
    None
}

/// `InstallPath` ist ein Ordner oder schon die EXE.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn exe_aus_installpfad(pfad: &str) -> PathBuf {
    let p = PathBuf::from(pfad.trim().trim_matches('"'));
    if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
        p
    } else {
        p.join("PilotEars.exe")
    }
}

#[cfg(target_os = "windows")]
fn exe_finden() -> Option<PathBuf> {
    let aus_registry = installpfad_lesen().map(|p| exe_aus_installpfad(&p)).filter(|p| p.is_file());
    aus_registry.or_else(|| {
        let p = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"PilotEars\current\PilotEars.exe");
        p.is_file().then_some(p)
    })
}

#[cfg(not(target_os = "windows"))]
fn exe_finden() -> Option<PathBuf> {
    None
}

/// `HKCU\Software\PilotEars\InstallPath` (REG_SZ, voller Pfad zur exe).
#[cfg(target_os = "windows")]
fn installpfad_lesen() -> Option<String> {
    super::vpilot::reg_sz(r"Software\PilotEars", "InstallPath")
}

/// Verbindungsschleife: Pilot Ears läuft oder eben nicht; alle 3 s neu versuchen.
#[cfg(target_os = "windows")]
pub async fn schleife(app: AppHandle) {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    use tokio::net::windows::named_pipe::ClientOptions;
    loop {
        let pipe = match ClientOptions::new().open(PIPE_NAME) {
            Ok(p) => p,
            Err(_) => {
                tokio::time::sleep(Duration::from_secs(3)).await;
                continue;
            }
        };
        tracing::info!("pilotears: verbunden");
        let (lesen, mut schreiben) = tokio::io::split(pipe);
        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        app.state::<PilotEarsHub>().verbunden(tx);
        let schreiber = tokio::spawn(async move {
            while let Some(mut zeile) = rx.recv().await {
                zeile.push('\n');
                if schreiben.write_all(zeile.as_bytes()).await.is_err() {
                    break;
                }
            }
        });
        let a = app.clone();
        // An diese Verbindung gebunden: endet sie, endet auch der hello-Versuch.
        let einrichten = tokio::spawn(async move { a.state::<PilotEarsHub>().einrichten().await });
        let mut leser = BufReader::new(lesen);
        let mut puffer = String::new();
        loop {
            puffer.clear();
            match (&mut leser).take(protokoll::MAX_ZEILE as u64 + 1).read_line(&mut puffer).await {
                Ok(0) => break,
                Ok(_) if !puffer.ends_with('\n') && puffer.len() > protokoll::MAX_ZEILE => break,
                Ok(_) => app.state::<PilotEarsHub>().zeile(&puffer),
                Err(_) => break,
            }
        }
        schreiber.abort();
        einrichten.abort();
        app.state::<PilotEarsHub>().getrennt();
        tracing::info!("pilotears: getrennt");
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

// ── Befehle ──────────────────────────────────────────────────────────────

#[tauri::command(async)]
pub fn pilotears_status(hub: tauri::State<'_, PilotEarsHub>) -> PilotEarsStatus {
    hub.status(cfg!(target_os = "windows"))
}

/// Pilot Ears ohne Fenster starten (`--headless`); läuft es schon, nichts tun.
#[tauri::command(async)]
pub fn pilotears_starten(hub: tauri::State<'_, PilotEarsHub>) -> Result<(), UiError> {
    if !cfg!(target_os = "windows") {
        return Err(UiError::new("nur_windows", "Pilot Ears gibt es nur unter Windows"));
    }
    // Prüfen und Starten in einem Stück, sonst starten zwei Klicks zweimal.
    static START: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _start = START.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    // Läuft schon (auch eine alte Version ohne Pipe): ein zweiter Start öffnete nur ihr Fenster.
    if hub.lock().sender.is_some() || prozess_suchen().is_some() {
        return Ok(());
    }
    let exe = hub.exe().ok_or_else(|| UiError::new("pilotears_nicht_gefunden", "Pilot Ears wurde nicht gefunden"))?;
    // Ohne geerbte Handles: sonst hielte Pilot Ears nach einem Neustart von
    // AeroACARS die Ports von HUD/Stream Deck und Sim-Tablet (14.12.2026).
    super::abgekoppelt::starten(&exe, &["--headless"])
        .map(|_| ())
        .map_err(|e| UiError::new("pilotears_start_fehlgeschlagen", e.to_string()))
}

/// Einen freigegebenen API-Befehl an Pilot Ears schicken (siehe `ERLAUBT`).
#[tauri::command]
pub async fn pilotears_befehl(app: AppHandle, cmd: String, args: Option<Value>) -> Result<Value, UiError> {
    if !ERLAUBT.contains(&cmd.as_str()) {
        return Err(UiError::new("pilotears_unbekannter_befehl", "Dieser Befehl ist für Pilot Ears nicht freigegeben"));
    }
    let hub = app.state::<PilotEarsHub>();
    let antwort = hub.anfrage(&cmd, args.unwrap_or_else(|| json!({}))).await?;
    if matches!(cmd.as_str(), "applyPreset" | "setConfig") {
        hub.presets_neu().await;
    }
    Ok(antwort)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pegelverlauf_glaettet_und_haelt_150_punkte() {
        let mut i = Innen::default();
        for _ in 0..200 {
            i.verlauf_anhaengen(&json!({ "inPeak": -10.0, "outPeak": -18.0, "discordLevel": 0.25 }));
        }
        assert_eq!((i.verlauf.len(), i.verlauf_nr), (VERLAUF_PUNKTE, 200));
        let p = *i.verlauf.back().unwrap();
        assert!((p[0] - -10.0).abs() < 0.01 && (p[1] - -18.0).abs() < 0.01 && (p[2] - 0.75).abs() < 0.001, "{p:?}");
        // Abfall nur sanft: ein Schritt auf Stille sinkt um 12 % der Differenz.
        i.verlauf_anhaengen(&json!({ "inPeak": -120.0, "outPeak": null }));
        let q = *i.verlauf.back().unwrap();
        assert!((q[0] - (-10.0 - 50.0 * 0.12)).abs() < 0.01, "{q:?}");
        assert!((q[1] - (-18.0 - 42.0 * 0.12)).abs() < 0.01, "{q:?}");
        assert_eq!(q[2], 0.0);
    }

    #[test]
    fn zu_alt_erst_nach_der_startfrist() {
        let t0 = Instant::now();
        let spaeter = t0 + ZU_ALT_NACH;
        assert!(!zu_alt(true, false, Some(t0), t0 + Duration::from_secs(3)), "gerade gestartet");
        assert!(zu_alt(true, false, Some(t0), spaeter), "läuft 10 s ohne Pipe");
        assert!(!zu_alt(true, true, Some(t0), spaeter), "Pipe da");
        assert!(!zu_alt(false, false, Some(t0), spaeter), "läuft nicht");
        assert!(!zu_alt(true, false, None, spaeter));
    }

    #[test]
    fn altes_pilotears_laeuft_schon_lange_gilt_sofort_als_zu_alt() {
        let jetzt = Instant::now() + Duration::from_secs(3600);
        let start = prozess_start(jetzt, Some(Duration::from_secs(600)));
        assert!(zu_alt(true, false, Some(start), jetzt), "läuft seit 10 min ohne Pipe");
        let frisch = prozess_start(jetzt, Some(Duration::from_secs(2)));
        assert!(!zu_alt(true, false, Some(frisch), jetzt), "gerade gestartet");
        assert_eq!(prozess_start(jetzt, None), jetzt);
    }

    #[test]
    fn offene_pipe_ist_nie_zu_alt() {
        let hub = PilotEarsHub::default();
        let (tx, _rx) = mpsc::unbounded_channel();
        hub.verbunden(tx); // Pipe offen, hello noch nicht beantwortet
        hub.lock().ohne_pipe_seit = Instant::now().checked_sub(ZU_ALT_NACH * 6);
        let st = hub.status(true);
        assert!(st.prozess_laeuft && !st.verbunden && !st.zu_alt, "Pipe = 2.0+, also „startet“, nie Update-Aufforderung");
    }

    #[tokio::test]
    async fn gescheitertes_hello_wird_wiederholt_bis_es_klappt() {
        let hub = std::sync::Arc::new(PilotEarsHub::default());
        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        hub.verbunden(tx);
        let h = hub.clone();
        let einrichten = tokio::spawn(async move { h.einrichten().await });
        let id = |z: &str| serde_json::from_str::<Value>(z).unwrap()["id"].as_u64().unwrap();
        let erstes = rx.recv().await.unwrap();
        assert!(erstes.contains("\"hello\""));
        hub.zeile(&json!({"id": id(&erstes), "ok": false, "error": {"code": "internal_error"}}).to_string());
        let zweites = rx.recv().await.unwrap();
        assert!(!hub.status(true).antwortet_nicht, "ein Fehlversuch ist noch kein Hängen");
        hub.lock().hello_fehlversuche = HELLO_AUFGEBEN_NACH;
        assert!(hub.status(true).antwortet_nicht, "wiederholt gescheitert: eigener Zustand statt ewig „startet“");
        assert!(zweites.contains("\"hello\""), "hello wird nach der Pause wiederholt");
        hub.zeile(&json!({"id": id(&zweites), "ok": true, "result": {"api": API, "appVersion": "2.0.0"}}).to_string());
        // Danach folgen subscribeMeters, listPresets, getStatus; abbrechen reicht.
        tokio::time::timeout(Duration::from_secs(2), async { while hub.lock().api.is_none() { tokio::task::yield_now().await } }).await.unwrap();
        let st = hub.status(true);
        assert_eq!(st.app_version.as_deref(), Some("2.0.0"));
        assert!(!st.antwortet_nicht, "nach Erfolg kein Hängen mehr");
        einrichten.abort();
    }

    #[test]
    fn installpfad_ordner_oder_exe() {
        assert!(exe_aus_installpfad(r"C:\Programme\PilotEars").ends_with("PilotEars.exe"));
        assert_eq!(exe_aus_installpfad(r#""C:\x\PilotEars.exe""#), PathBuf::from(r"C:\x\PilotEars.exe"));
    }

    #[tokio::test]
    async fn ohne_verbindung_klarer_fehler_und_nur_freigegebene_befehle() {
        let hub = PilotEarsHub::default();
        assert_eq!(hub.anfrage("getStatus", json!({})).await.unwrap_err().code, "pilotears_nicht_verbunden");
        assert!(!ERLAUBT.contains(&"shutdown"));
        assert!(!ERLAUBT.contains(&"subscribeMeters"));
    }

    #[tokio::test]
    async fn antworten_ereignisse_und_trennen() {
        let hub = std::sync::Arc::new(PilotEarsHub::default());
        let (tx, mut rx) = mpsc::unbounded_channel();
        hub.verbunden(tx);
        let h = hub.clone();
        let einrichten = tokio::spawn(async move { h.einrichten().await });
        // hello
        let z: Value = serde_json::from_str(&rx.recv().await.unwrap()).unwrap();
        assert_eq!(z["cmd"], "hello");
        assert_eq!(z["args"]["client"], "AeroACARS");
        hub.zeile(&format!(r#"{{"id":{},"ok":true,"result":{{"api":1,"appVersion":"2.1.0"}}}}"#, z["id"]));
        let z: Value = serde_json::from_str(&rx.recv().await.unwrap()).unwrap();
        assert_eq!((z["cmd"].as_str(), z["args"]["hz"].as_u64()), (Some("subscribeMeters"), Some(30)));
        hub.zeile(&format!(r#"{{"id":{},"ok":true,"result":{{"ok":true}}}}"#, z["id"]));
        let z: Value = serde_json::from_str(&rx.recv().await.unwrap()).unwrap();
        assert_eq!(z["cmd"], "listPresets");
        hub.zeile(&format!(r#"{{"id":{},"ok":true,"result":[{{"name":"VATSIM","builtIn":true}}]}}"#, z["id"]));
        let z: Value = serde_json::from_str(&rx.recv().await.unwrap()).unwrap();
        assert_eq!(z["cmd"], "getStatus");
        hub.zeile(&format!(r#"{{"id":{},"ok":true,"result":{{"running":false,"state":"off"}}}}"#, z["id"]));
        einrichten.await.unwrap();
        hub.zeile(r#"{"event":"meters","data":{"inPeak":-20.5}}"#);
        hub.zeile(r#"{"event":"status","data":{"running":true,"state":"running"}}"#);
        let s = hub.status(true);
        assert!(s.verbunden);
        assert_eq!((s.api, s.app_version.as_deref()), (Some(1), Some("2.1.0")));
        assert_eq!(s.status.unwrap()["state"], "running");
        assert_eq!(s.pegel.unwrap()["inPeak"], -20.5);
        // Verlauf geglättet wie im Programm: schnell hoch (0,55), sanft runter (0,12).
        assert_eq!(s.verlauf_nr, 1);
        assert!((s.verlauf[0][0] - (-60.0 + 39.5 * 0.55)).abs() < 0.01, "{:?}", s.verlauf[0]);
        assert_eq!(s.presets.unwrap()[0]["name"], "VATSIM");
        // Fehlerantwort kommt mit dem Code von Pilot Ears an
        let h = hub.clone();
        let anfrage = tokio::spawn(async move { h.anfrage("start", json!({})).await });
        let z: Value = serde_json::from_str(&rx.recv().await.unwrap()).unwrap();
        hub.zeile(&format!(r#"{{"id":{},"ok":false,"error":{{"code":"same_device","message":"x"}}}}"#, z["id"]));
        assert_eq!(anfrage.await.unwrap().unwrap_err().code, "same_device");
        // getrennt: alles verfällt, offene Anfragen enden
        let h = hub.clone();
        let offen = tokio::spawn(async move { h.anfrage("getStatus", json!({})).await });
        let _ = rx.recv().await;
        hub.getrennt();
        assert_eq!(offen.await.unwrap().unwrap_err().code, "pilotears_getrennt");
        let s = hub.status(true);
        assert!(!s.verbunden && s.status.is_none() && s.pegel.is_none());
    }
}
