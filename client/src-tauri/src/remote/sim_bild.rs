//! Sim-Tablet, Bildübertragung: die komplette App, gerendert in AeroACARS,
//! als Bild im Tablet des Simulators.
//!
//! Warum: Das Tablet im Sim rendert mit Coherent GT 2.0 (WebKit 604, Stand
//! Safari 11). Gemessen am 08.12.2026 im laufenden Sim: kein `?.`/`??`,
//! keine Klassenfelder, keine CSS-Variablen, kein `gap`, kein `Intl`, kein
//! WebGL — die App startet dort nicht. Bilder lädt dieselbe Engine dagegen
//! flüssig nach (gemessen: 22 JPEGs/s à 1280 px, ~90 KB). Also rendert die
//! App hier, in einem unsichtbaren Fenster mit WebView2 (Chromium), und das
//! Tablet zeigt nur das Bild (Thomas: „dass da überhaupt nichts gerendert
//! werden muss").
//!
//! Ablauf:
//! * Das Fenster [`FENSTER`] lädt die App von der Sim-Adresse
//!   (`http://127.0.0.1:47848`), also im Browser-Modus wie ein LAN-Tablet:
//!   gleiche Befehle, gleiche Sperren. Das Fenster ist stummgeschaltet
//!   (Töne kommen nur aus dem Hauptfenster), neue Fenster, JS-Dialoge und
//!   die Dateiauswahl werden abgefangen: Chromium zeichnete sie als eigene
//!   Fenster auf den Desktop, und im Tablet-Bild fehlten sie.
//! * WebView2 liefert per DevTools-Protokoll (`Page.startScreencast`) ein
//!   JPEG, sobald sich etwas ändert. [`bild_handler`] gibt es per Long-Poll
//!   ans Tablet: neue Antwort, sobald ein neueres Bild da ist, spätestens
//!   nach [`WARTEN`].
//! * Klicks, Rad, Text und Tasten kommen über [`eingabe_handler`] zurück
//!   und gehen als `Input.dispatch*` ins Fenster.
//! * Das Fenster entsteht bei der ersten Bildanfrage (mit dem Schlüssel aus
//!   [`schluessel_antwort`]) und schließt nach [`LEERLAUF`] ohne Anfrage —
//!   ohne geöffnetes Tablet kostet es nichts. Schließt der Pilot das
//!   Hauptfenster, geht es mit zu und entsteht nicht neu
//!   ([`hauptfenster_zu`]); sonst liefe AeroACARS unsichtbar weiter.
//!
//! Nur Windows (WebView2); andernorts startet das Lauschen gar nicht
//! (siehe `sim_tablet::spawn`).

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::{
    body::Bytes,
    http::{header, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

/// Kennung des unsichtbaren App-Fensters.
pub const FENSTER: &str = "simtablet";
/// Längste Wartezeit einer Bildanfrage ohne neues Bild.
const WARTEN: Duration = Duration::from_millis(1500);
/// Ohne Bildanfrage so lange → Fenster zu.
const LEERLAUF: Duration = Duration::from_secs(90);
/// Höchstens so viele Tablets (Sitzungen) werden gemerkt.
const MAX_SITZUNGEN: usize = 16;
/// Fenstergröße, bis das Tablet seine eigene meldet (Querformat).
const STANDARD_GROESSE: (u32, u32) = (1280, 800);
/// Erlaubte Fenstergröße in logischen Pixeln.
const GROESSE_MIN: u32 = 320;
const GROESSE_MAX: u32 = 2560;

#[derive(Default)]
struct Zustand {
    bild: Option<Bytes>,
    nr: u64,
    letzte_anfrage: Option<Instant>,
    groesse: (u32, u32),
    /// Sitzung → (zuletzt ausgeliefertes Bild, wann).
    sitzungen: HashMap<String, (u64, Instant)>,
    fenster_startet: bool,
    /// Steht in der App gerade ein Eingabefeld im Fokus? Das Tablet holt
    /// sich dann die Tastatur vom Sim (sonst steuern Tasten das Flugzeug).
    tippen: bool,
}

struct SimBild {
    z: Mutex<Zustand>,
    neu: tokio::sync::watch::Sender<u64>,
}

static SIM_BILD: OnceLock<SimBild> = OnceLock::new();

/// Hauptfenster zerstört (Pilot hat AeroACARS geschlossen): kein
/// Tablet-Fenster mehr bauen.
static HAUPT_ZU: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Bildschlüssel dieses Programmlaufs (siehe Modul-Doku von `sim_tablet`).
fn schluessel() -> &'static str {
    static S: OnceLock<String> = OnceLock::new();
    S.get_or_init(super::auth::gen_token_hex)
}

/// `GET /sim/schluessel` → `{"k": …}`. Nur wer das Tor besteht (kein
/// fremdes `Origin`), kommt bis hierher; lesen kann es per Skript nur eine
/// erlaubte Herkunft, weil ein fremder Abruf schon am Tor scheitert.
pub(crate) fn schluessel_antwort() -> Response {
    (
        StatusCode::OK,
        [
            (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        axum::Json(json!({ "k": schluessel() })),
    )
        .into_response()
}

/// Kennung dieses Programmlaufs, nicht geheim (steht in `/sim/zustand`).
/// Ändert sie sich, holt das Tablet den Bildschlüssel neu.
fn lauf_kennung() -> &'static str {
    static L: OnceLock<String> = OnceLock::new();
    L.get_or_init(|| super::auth::gen_token_hex()[..16].to_string())
}

fn schluessel_gilt(k: Option<&str>) -> bool {
    k == Some(schluessel())
}

/// Darf (noch) ein Tablet-Fenster entstehen?
fn fenster_erlaubt(haupt_zu: bool, zeigen_erlaubt: bool) -> bool {
    !haupt_zu && zeigen_erlaubt
}

/// Aus dem Fenster-Ereignis „Hauptfenster zerstört" (lib.rs): Tablet-Fenster
/// schließen und kein neues mehr bauen, damit Tauri die App beendet.
pub fn hauptfenster_zu(app: &AppHandle) {
    HAUPT_ZU.store(true, std::sync::atomic::Ordering::SeqCst);
    if let Some(win) = app.get_webview_window(FENSTER) {
        let _ = win.destroy();
    }
}

/// Sitzungstabelle voll: die am längsten ruhende Sitzung weicht (nicht
/// alle — sonst bekäme das echte Tablet ein schon gezeigtes Bild erneut).
fn platz_schaffen(sitzungen: &mut HashMap<String, (u64, Instant)>, neu: &str) {
    if sitzungen.len() < MAX_SITZUNGEN || sitzungen.contains_key(neu) {
        return;
    }
    if let Some(alt) = sitzungen.iter().min_by_key(|(_, (_, t))| *t).map(|(k, _)| k.clone()) {
        sitzungen.remove(&alt);
    }
}

fn sim_bild() -> &'static SimBild {
    SIM_BILD.get_or_init(|| SimBild {
        z: Mutex::new(Zustand { groesse: STANDARD_GROESSE, ..Default::default() }),
        neu: tokio::sync::watch::channel(0).0,
    })
}

fn zustand() -> std::sync::MutexGuard<'static, Zustand> {
    sim_bild().z.lock().unwrap_or_else(|e| e.into_inner())
}

/// Ein neues Bild aus der Übertragung ablegen und Wartende wecken. Ein
/// Bild, das Byte für Byte dem letzten gleicht, zählt nicht als neu: Die
/// Karte malt ohne Pause (gemessen 09.12.: ~100 gleiche Bilder je Sekunde),
/// und jedes neue Bild lädt das Tablet neu.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn bild_ablegen(jpeg: Vec<u8>) {
    let nr = {
        let mut z = zustand();
        if z.bild.as_deref() == Some(jpeg.as_slice()) {
            return;
        }
        z.nr += 1;
        z.bild = Some(Bytes::from(jpeg));
        z.nr
    };
    sim_bild().neu.send_replace(nr);
}

/// `Page.screencastFrame` auswerten: JPEG-Bytes und Sitzungsnummer (für
/// die Quittung, ohne die WebView2 keine weiteren Bilder schickt).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn frame_auswerten(json: &str) -> Option<(Vec<u8>, i64)> {
    use base64::Engine;
    let v: Value = serde_json::from_str(json).ok()?;
    let sitzung = v.get("sessionId")?.as_i64()?;
    let daten = base64::engine::general_purpose::STANDARD
        .decode(v.get("data")?.as_str()?)
        .ok()?;
    Some((daten, sitzung))
}

/// Sitzungskennung des Tablets: kurz und harmlos, sonst leer.
fn sitzung_aus(s: Option<&str>) -> String {
    match s {
        Some(s) if !s.is_empty() && s.len() <= 40 && s.bytes().all(|b| b.is_ascii_alphanumeric()) => {
            s.to_string()
        }
        _ => String::new(),
    }
}

/// `GET /sim/bild?s=<sitzung>&k=<schlüssel>` — das aktuelle Bild, sobald es
/// neuer ist als das zuletzt an diese Sitzung ausgelieferte; kommt binnen
/// [`WARTEN`] keins, `204` ohne Inhalt. Ohne gültigen Schlüssel `403`.
pub(crate) async fn bild_handler(app: AppHandle, s: Option<String>, k: Option<String>) -> Response {
    if !schluessel_gilt(k.as_deref()) {
        return (StatusCode::FORBIDDEN, "forbidden").into_response();
    }
    let sitzung = sitzung_aus(s.as_deref());
    let jetzt = Instant::now();
    let zuletzt = {
        let mut z = zustand();
        z.letzte_anfrage = Some(jetzt);
        z.sitzungen.retain(|_, (_, t)| jetzt.duration_since(*t) < LEERLAUF);
        platz_schaffen(&mut z.sitzungen, &sitzung);
        z.sitzungen.get(&sitzung).map(|e| e.0).unwrap_or(0)
    };
    fenster_sicherstellen(&app);

    let mut rx = sim_bild().neu.subscribe();
    if *rx.borrow() <= zuletzt {
        let _ = tokio::time::timeout(WARTEN, rx.wait_for(|n| *n > zuletzt)).await;
    }
    let (nr, daten) = {
        let mut z = zustand();
        let nr = z.nr;
        let daten = z.bild.clone();
        z.sitzungen.insert(sitzung, (nr, Instant::now()));
        (nr, daten)
    };
    if !neu_fuer_sitzung(zuletzt, nr) {
        return (StatusCode::NO_CONTENT, [(header::CACHE_CONTROL, "no-store")]).into_response();
    }
    match daten {
        Some(d) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, "image/jpeg".to_string()),
                (header::CACHE_CONTROL, "no-store".to_string()),
                (header::HeaderName::from_static("x-bild-nr"), nr.to_string()),
            ],
            d,
        )
            .into_response(),
        None => (StatusCode::SERVICE_UNAVAILABLE, "noch kein Bild").into_response(),
    }
}

/// Hat die Sitzung dieses Bild schon? Dann antwortet der Abruf mit 204 statt
/// das alte Bild erneut zu schicken: Jedes Bild, das das Tablet bekommt, malt
/// es neu (Test 09.12.: Flackern alle paar Sekunden ohne jede Änderung).
fn neu_fuer_sitzung(zuletzt: u64, nr: u64) -> bool {
    zuletzt == 0 || nr > zuletzt
}

/// Eine Eingabe vom Tablet. `x`/`y` sind relativ (0..1) zur Bildfläche.
#[derive(Debug, Deserialize, PartialEq)]
#[serde(tag = "a", rename_all = "lowercase")]
pub(crate) enum Eingabe {
    Druck { x: f64, y: f64 },
    Los { x: f64, y: f64 },
    /// `g`: linke Taste gehalten (Ziehen: Notizblock, Karte, Regler).
    Bewegt {
        x: f64,
        y: f64,
        #[serde(default)]
        g: bool,
    },
    Rad { x: f64, y: f64, dy: f64 },
    Text { t: String },
    Taste { k: String },
    Groesse { w: u32, h: u32 },
}

/// Sondertasten: (key, code, windowsVirtualKeyCode).
fn sondertaste(k: &str) -> Option<(&'static str, &'static str, i64)> {
    Some(match k {
        "Backspace" => ("Backspace", "Backspace", 8),
        "Tab" => ("Tab", "Tab", 9),
        "Enter" => ("Enter", "Enter", 13),
        "Escape" => ("Escape", "Escape", 27),
        "ArrowLeft" => ("ArrowLeft", "ArrowLeft", 37),
        "ArrowUp" => ("ArrowUp", "ArrowUp", 38),
        "ArrowRight" => ("ArrowRight", "ArrowRight", 39),
        "ArrowDown" => ("ArrowDown", "ArrowDown", 40),
        "Delete" => ("Delete", "Delete", 46),
        _ => return None,
    })
}

fn im_bild(v: f64) -> bool {
    v.is_finite() && (0.0..=1.0).contains(&v)
}

/// DevTools-Befehle für eine Eingabe, bei Fenstergröße `breite`×`hoehe`
/// (logische Pixel = CSS-Pixel). Leer bei ungültiger Eingabe und bei
/// `Groesse` (die ändert das Fenster, siehe [`groesse_setzen`]).
pub(crate) fn cdp_befehle(e: &Eingabe, breite: f64, hoehe: f64) -> Vec<(&'static str, Value)> {
    let maus = |typ: &str, x: f64, y: f64, gedrueckt: bool| -> Option<(&'static str, Value)> {
        if !im_bild(x) || !im_bild(y) {
            return None;
        }
        let mut p = json!({ "type": typ, "x": x * breite, "y": y * hoehe });
        if typ == "mouseMoved" {
            p["button"] = json!(if gedrueckt { "left" } else { "none" });
            p["buttons"] = json!(if gedrueckt { 1 } else { 0 });
        } else {
            p["button"] = json!("left");
            p["buttons"] = json!(if typ == "mousePressed" { 1 } else { 0 });
            p["clickCount"] = json!(1);
        }
        Some(("Input.dispatchMouseEvent", p))
    };
    match e {
        Eingabe::Druck { x, y } => maus("mousePressed", *x, *y, true).into_iter().collect(),
        Eingabe::Los { x, y } => maus("mouseReleased", *x, *y, false).into_iter().collect(),
        Eingabe::Bewegt { x, y, g } => maus("mouseMoved", *x, *y, *g).into_iter().collect(),
        Eingabe::Rad { x, y, dy } => {
            if !im_bild(*x) || !im_bild(*y) || !dy.is_finite() || dy.abs() > 5000.0 {
                return vec![];
            }
            vec![(
                "Input.dispatchMouseEvent",
                json!({ "type": "mouseWheel", "x": x * breite, "y": y * hoehe, "deltaX": 0, "deltaY": dy }),
            )]
        }
        Eingabe::Text { t } => {
            if t.is_empty() || t.chars().count() > 200 || t.chars().any(char::is_control) {
                return vec![];
            }
            // Eine einzelne Ziffer als echte Taste: Datums- und Zeitfelder
            // (manueller PIREP, Block-Zeiten) nehmen insertText nicht an,
            // Tastenereignisse schon; Textfelder nehmen beides (in Chrome
            // nachgestellt 09.12.2026).
            let mut zeichen = t.chars();
            if let (Some(c), None) = (zeichen.next(), zeichen.next()) {
                if c.is_ascii_digit() {
                    let key = c.to_string();
                    let code = format!("Digit{c}");
                    let vk = c as u32;
                    return vec![
                        (
                            "Input.dispatchKeyEvent",
                            json!({ "type": "keyDown", "key": key, "code": code, "windowsVirtualKeyCode": vk, "text": key }),
                        ),
                        (
                            "Input.dispatchKeyEvent",
                            json!({ "type": "keyUp", "key": key, "code": code, "windowsVirtualKeyCode": vk }),
                        ),
                    ];
                }
            }
            vec![("Input.insertText", json!({ "text": t }))]
        }
        Eingabe::Taste { k } => {
            let Some((key, code, vk)) = sondertaste(k) else { return vec![] };
            let mut runter = json!({ "type": "rawKeyDown", "key": key, "code": code, "windowsVirtualKeyCode": vk });
            if key == "Enter" {
                runter = json!({ "type": "keyDown", "key": key, "code": code, "windowsVirtualKeyCode": vk, "text": "\r" });
            }
            vec![
                ("Input.dispatchKeyEvent", runter),
                ("Input.dispatchKeyEvent", json!({ "type": "keyUp", "key": key, "code": code, "windowsVirtualKeyCode": vk })),
            ]
        }
        Eingabe::Groesse { .. } => vec![],
    }
}

/// `POST /sim/eingabe` (Rumpf: JSON als `text/plain`, damit das Tablet
/// ohne Preflight senden kann).
pub(crate) async fn eingabe_handler(app: AppHandle, rumpf: Bytes) -> Response {
    let Ok(e) = serde_json::from_slice::<Eingabe>(&rumpf) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if let Eingabe::Groesse { w, h } = e {
        groesse_setzen(&app, w, h);
        return StatusCode::NO_CONTENT.into_response();
    }
    let (b, h) = zustand().groesse;
    let befehle = cdp_befehle(&e, b as f64, h as f64);
    if befehle.is_empty() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    #[cfg(windows)]
    if let Some(win) = app.get_webview_window(FENSTER) {
        for (methode, params) in befehle {
            cdp::aufrufen(&win, methode, params);
        }
        if matches!(e, Eingabe::Los { .. } | Eingabe::Taste { .. }) {
            cdp::tippen_pruefen(&win);
        }
        return StatusCode::NO_CONTENT.into_response();
    }
    #[cfg(not(windows))]
    let _ = (&app, befehle);
    (StatusCode::SERVICE_UNAVAILABLE, "kein Tablet-Fenster").into_response()
}

/// `GET /sim/zustand` → `{"tippen": bool, "w": .., "h": .., "lauf": .., "v": ..}`. Für alle
/// Herkünfte lesbar (`Access-Control-Allow-Origin: *`): verrät nur, ob
/// gerade ein Textfeld aktiv ist und wie groß gezeichnet wird. An der Größe
/// erkennt das Tablet einen Neustart von AeroACARS (dann wieder Standard)
/// und meldet seine eigene erneut.
pub(crate) fn zustand_antwort() -> Response {
    let (tippen, (w, h)) = {
        let z = zustand();
        (z.tippen, z.groesse)
    };
    (
        StatusCode::OK,
        [
            (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        axum::Json(json!({
            "tippen": tippen,
            "w": w,
            "h": h,
            "lauf": lauf_kennung(),
            // Die Tablet-App trägt dieselbe Version (paket-bauen.mjs); weicht
            // sie ab, bittet sie um die passende Fassung aus dem Release.
            "v": env!("CARGO_PKG_VERSION"),
        })),
    )
        .into_response()
}

/// Ergebnis von `Runtime.evaluate` der Fokusprüfung auswerten.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn tippen_aus_antwort(json: &str) -> Option<bool> {
    serde_json::from_str::<Value>(json).ok()?.get("result")?.get("value")?.as_bool()
}

#[cfg_attr(not(windows), allow(dead_code))]
fn tippen_setzen(an: bool) {
    zustand().tippen = an;
}

/// Größe, die das Tablet meldet, begrenzt auf [`GROESSE_MIN`]..[`GROESSE_MAX`].
fn groesse_begrenzt(w: u32, h: u32) -> (u32, u32) {
    (w.clamp(GROESSE_MIN, GROESSE_MAX), h.clamp(GROESSE_MIN, GROESSE_MAX))
}

fn groesse_setzen(app: &AppHandle, w: u32, h: u32) {
    let neu = groesse_begrenzt(w, h);
    {
        let mut z = zustand();
        if z.groesse == neu {
            return;
        }
        z.groesse = neu;
    }
    if let Some(win) = app.get_webview_window(FENSTER) {
        #[cfg(windows)]
        {
            if let Err(e) = unsichtbar_zeigen(&win, neu.0, neu.1) {
                tracing::warn!(error = %e, "sim_bild: Größe nicht gesetzt");
            }
            cdp::uebertragung_starten(&win, neu.0, neu.1);
        }
        #[cfg(not(windows))]
        let _ = win;
    }
}

/// Startargumente des unsichtbaren Fensters. Es ist durchsichtig und liegt
/// außerhalb des Bildschirms; ohne diese Schalter hält Chromium es für verdeckt und malt
/// nicht mehr. Die ersten drei sind Tauris Standard (sie gehen sonst
/// verloren, weil eigene Argumente den Standard ersetzen).
#[cfg(windows)]
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,CalculateNativeWinOcclusion \
--disable-backgrounding-occluded-windows --disable-renderer-backgrounding --disable-background-timer-throttling";

fn fenster_sicherstellen(app: &AppHandle) {
    if app.get_webview_window(FENSTER).is_some() {
        return;
    }
    if !fenster_erlaubt(
        HAUPT_ZU.load(std::sync::atomic::Ordering::SeqCst),
        crate::beenden::fenster_zeigen_erlaubt(),
    ) {
        return;
    }
    {
        let mut z = zustand();
        if z.fenster_startet {
            return;
        }
        z.fenster_startet = true;
    }
    let app2 = app.clone();
    let geplant = app.run_on_main_thread(move || {
        if let Err(e) = fenster_bauen(&app2) {
            tracing::warn!(error = %e, "sim_bild: Tablet-Fenster ließ sich nicht öffnen");
        }
        zustand().fenster_startet = false;
    });
    if geplant.is_err() {
        zustand().fenster_startet = false;
    }
}

#[cfg(windows)]
fn fenster_bauen(app: &AppHandle) -> Result<(), String> {
    let (w, h) = zustand().groesse;
    let url: tauri::Url = format!("http://127.0.0.1:{}/?simbild=1", super::sim_tablet::SIM_TABLET_PORT)
        .parse()
        .map_err(|e| format!("{e}"))?;
    let ordner = app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("simtablet-webview");
    let win = tauri::WebviewWindowBuilder::new(app, FENSTER, tauri::WebviewUrl::External(url))
        .title("AeroACARS Sim-Tablet")
        .inner_size(w as f64, h as f64)
        .visible(false)
        .decorations(false)
        .resizable(false)
        .skip_taskbar(true)
        .focused(false)
        .shadow(false)
        .data_directory(ordner)
        .additional_browser_args(BROWSER_ARGS)
        .build()
        .map_err(|e| e.to_string())?;
    // Größe erst JETZT verbindlich lesen: meldet das Tablet seine Größe,
    // während das Fenster noch gebaut wird, findet `groesse_setzen` kein
    // Fenster und merkt sie sich nur. Ohne dieses Nachlesen zeichnete das
    // Fenster nach einem Neustart in der Standardgröße, obwohl `/sim/zustand`
    // schon die Tablet-Größe meldete (Test 09.12.2026). Meldungen ab hier
    // erreichen das fertige Fenster direkt.
    cdp::einrichten(&win);
    let (w, h) = zustand().groesse;
    unsichtbar_zeigen(&win, w, h)?;
    tracing::info!(w, h, "sim_bild: Tablet-Fenster offen");
    cdp::uebertragung_starten(&win, w, h);
    Ok(())
}

/// Das Zeichenfenster darf auf dem Desktop nie zu sehen oder zu bedienen
/// sein (Test 08.12.: Windows setzte es trotz Position weit außerhalb mitten
/// auf den Bildschirm, nicht verschieb- oder schließbar). Darum vor dem
/// Zeigen: völlig durchsichtig (Deckkraft 0), Klicks gehen durch, nie im
/// Vordergrund, nicht in Taskleiste/Alt-Tab, und zusätzlich links neben
/// alle Bildschirme geschoben. Ganz verstecken geht nicht: ein verstecktes
/// WebView2 malt nicht mehr, dann gäbe es kein Bild.
#[cfg(windows)]
fn unsichtbar_zeigen(win: &tauri::WebviewWindow, w: u32, h: u32) -> Result<(), String> {
    use windows::Win32::Foundation::{COLORREF, HWND};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, GetWindowLongPtrW, SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos,
        ShowWindow, GWL_EXSTYLE, HWND_BOTTOM, LWA_ALPHA, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SWP_NOACTIVATE,
        SW_SHOWNOACTIVATE, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    };
    let roh = win.hwnd().map_err(|e| e.to_string())?;
    let hwnd = HWND(roh.0 as _);
    let faktor = win.scale_factor().unwrap_or(1.0);
    let (bw, bh) = ((w as f64 * faktor) as i32, (h as f64 * faktor) as i32);
    unsafe {
        let alt = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let neu = (alt & !WS_EX_APPWINDOW.0)
            | WS_EX_LAYERED.0
            | WS_EX_TRANSPARENT.0
            | WS_EX_NOACTIVATE.0
            | WS_EX_TOOLWINDOW.0;
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, neu as isize);
        SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA).map_err(|e| e.to_string())?;
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN) - bw - 400;
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        SetWindowPos(hwnd, Some(HWND_BOTTOM), x, y, bw, bh, SWP_NOACTIVATE).map_err(|e| e.to_string())?;
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    Ok(())
}

#[cfg(not(windows))]
fn fenster_bauen(_app: &AppHandle) -> Result<(), String> {
    Err("Bildübertragung gibt es nur unter Windows (WebView2)".into())
}

/// Schließt das Fenster nach [`LEERLAUF`] ohne Bildanfrage. Einmal beim
/// Start des Sim-Tablets gestartet; endet mit dem Stopp-Signal.
pub(crate) fn spawn_aufraeumer(app: AppHandle, mut stop: tokio::sync::watch::Receiver<bool>) {
    tauri::async_runtime::spawn(async move {
        let mut takt = tokio::time::interval(Duration::from_secs(15));
        loop {
            tokio::select! {
                r = stop.changed() => { if r.is_err() || *stop.borrow() { break; } }
                _ = takt.tick() => {
                    let leer = zustand().letzte_anfrage.map(|t| t.elapsed() > LEERLAUF).unwrap_or(true);
                    if leer {
                        if let Some(win) = app.get_webview_window(FENSTER) {
                            tracing::info!("sim_bild: kein Tablet mehr — Fenster zu");
                            let _ = win.destroy();
                            let mut z = zustand();
                            z.bild = None;
                            z.sitzungen.clear();
                        }
                    }
                }
            }
        }
    });
}

#[cfg(windows)]
mod cdp {
    use serde_json::{json, Value};
    use tauri::Manager;
    use webview2_com::{
        CallDevToolsProtocolMethodCompletedHandler, DevToolsProtocolEventReceivedEventHandler,
        Microsoft::Web::WebView2::Win32::{ICoreWebView2, ICoreWebView2_8},
        NewWindowRequestedEventHandler,
    };
    use windows::core::{Interface, HSTRING, PCWSTR, PWSTR};

    fn senden(core: &ICoreWebView2, methode: &str, params: &str) {
        let m = HSTRING::from(methode);
        let p = HSTRING::from(params);
        let fertig = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|_, _| Ok(())));
        // SAFETY: COM-Aufruf auf dem UI-Faden (aus `with_webview` bzw. dem
        // Ereignis-Rückruf der WebView); beide Zeichenketten leben bis zum
        // Ende des Aufrufs.
        let _ = unsafe { core.CallDevToolsProtocolMethod(PCWSTR(m.as_ptr()), PCWSTR(p.as_ptr()), &fertig) };
    }

    /// Einen DevTools-Befehl im Tablet-Fenster ausführen (UI-Faden).
    pub(super) fn aufrufen(win: &tauri::WebviewWindow, methode: &'static str, params: Value) {
        let p = params.to_string();
        let _ = win.with_webview(move |wv| unsafe {
            if let Ok(core) = wv.controller().CoreWebView2() {
                senden(&core, methode, &p);
            }
        });
    }

    /// Steht im Fenster ein Eingabefeld im Fokus? Ergebnis landet im
    /// Zustand (`/sim/zustand`).
    pub(super) fn tippen_pruefen(win: &tauri::WebviewWindow) {
        const AUSDRUCK: &str = "(function(){var e=document.activeElement;return !!e&&(e.isContentEditable||/^(INPUT|TEXTAREA|SELECT)$/.test(e.tagName))})()";
        let _ = win.with_webview(move |wv| unsafe {
            let Ok(core) = wv.controller().CoreWebView2() else { return };
            let m = HSTRING::from("Runtime.evaluate");
            let p = HSTRING::from(json!({ "expression": AUSDRUCK, "returnByValue": true }).to_string());
            let fertig = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|ergebnis, antwort| {
                if ergebnis.is_ok() {
                    if let Some(an) = super::tippen_aus_antwort(&antwort) {
                        super::tippen_setzen(an);
                    }
                }
                Ok(())
            }));
            let _ = core.CallDevToolsProtocolMethod(PCWSTR(m.as_ptr()), PCWSTR(p.as_ptr()), &fertig);
        });
    }

    /// Einmal je neu gebautem Fenster (aus `fenster_bauen`, UI-Faden):
    /// * Bild-Empfänger anhängen. Quittiert wird über den `sender` des
    ///   Ereignisses, nicht über eine gemerkte WebView — der Handler hält
    ///   so keine WebView fest (kein Kreis, kein Leck), und je Fenster gibt
    ///   es genau einen Empfänger, ohne Zeiger-Merker.
    /// * Stumm: Chat-Ton und Hoppie-Gong spielt nur das Hauptfenster.
    /// * Neue Fenster (`window.open`, `target=_blank`) öffnen im
    ///   Standard-Browser des PCs statt als Chromium-Fenster auf dem Desktop.
    /// * JS-Dialoge (`alert`/`confirm`) nicht als eigenes Fenster zeigen.
    pub(super) fn einrichten(win: &tauri::WebviewWindow) {
        let app = win.app_handle().clone();
        let _ = win.with_webview(move |wv| unsafe {
            let Ok(core) = wv.controller().CoreWebView2() else { return };
            let name = HSTRING::from("Page.screencastFrame");
            if let Ok(empf) = core.GetDevToolsProtocolEventReceiver(PCWSTR(name.as_ptr())) {
                let handler = DevToolsProtocolEventReceivedEventHandler::create(Box::new(
                    move |sender, args| {
                        let (Some(sender), Some(args)) = (sender, args) else { return Ok(()) };
                        let mut p = PWSTR::null();
                        args.ParameterObjectAsJson(&mut p)?;
                        let json = webview2_com::take_pwstr(p);
                        if let Some((jpeg, sitzung)) = super::frame_auswerten(&json) {
                            super::bild_ablegen(jpeg);
                            senden(&sender, "Page.screencastFrameAck", &json!({ "sessionId": sitzung }).to_string());
                        }
                        Ok(())
                    },
                ));
                let mut token = Default::default();
                let _ = empf.add_DevToolsProtocolEventReceived(&handler, &mut token);
            }
            if let Ok(c8) = core.cast::<ICoreWebView2_8>() {
                let _ = c8.SetIsMuted(true);
            }
            if let Ok(einst) = core.Settings() {
                let _ = einst.SetAreDefaultScriptDialogsEnabled(false);
            }
            let fenster = NewWindowRequestedEventHandler::create(Box::new(move |_sender, args| {
                let Some(args) = args else { return Ok(()) };
                args.SetHandled(true)?;
                let mut p = PWSTR::null();
                args.Uri(&mut p)?;
                let uri = webview2_com::take_pwstr(p);
                if super::extern_oeffnen_erlaubt(&uri) {
                    use tauri_plugin_opener::OpenerExt;
                    let _ = app.opener().open_url(uri, None::<&str>);
                }
                Ok(())
            }));
            let mut token = Default::default();
            let _ = core.add_NewWindowRequested(&fenster, &mut token);
        });
    }

    /// Übertragung in der gewünschten Größe (neu) starten. Dazu die
    /// Dateiauswahl abfangen: sie wäre ein Desktop-Dialog.
    pub(super) fn uebertragung_starten(win: &tauri::WebviewWindow, w: u32, h: u32) {
        let _ = win.with_webview(move |wv| unsafe {
            let Ok(core) = wv.controller().CoreWebView2() else { return };
            senden(&core, "Page.setInterceptFileChooserDialog", r#"{"enabled":true}"#);
            senden(&core, "Page.stopScreencast", "{}");
            senden(
                &core,
                "Page.startScreencast",
                &json!({ "format": "jpeg", "quality": 70, "maxWidth": w, "maxHeight": h, "everyNthFrame": 1 })
                    .to_string(),
            );
        });
    }
}

/// Nur Web-Adressen gehen an den Standard-Browser (kein `file:`,
/// `javascript:` o. Ä. aus einer Seite heraus).
#[cfg_attr(not(windows), allow(dead_code))]
fn extern_oeffnen_erlaubt(uri: &str) -> bool {
    let u = uri.trim().to_ascii_lowercase();
    u.starts_with("https://") || u.starts_with("http://")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_wird_ausgewertet() {
        use base64::Engine;
        let daten = base64::engine::general_purpose::STANDARD.encode([0xFFu8, 0xD8, 0xFF]);
        let json = format!(r#"{{"data":"{daten}","sessionId":7,"metadata":{{}}}}"#);
        assert_eq!(frame_auswerten(&json), Some((vec![0xFF, 0xD8, 0xFF], 7)));
        assert_eq!(frame_auswerten(r#"{"data":"%%%","sessionId":1}"#), None);
        assert_eq!(frame_auswerten(r#"{"data":"AA=="}"#), None);
    }

    #[test]
    fn klick_wird_auf_fensterpixel_umgerechnet() {
        let e: Eingabe = serde_json::from_str(r#"{"a":"druck","x":0.5,"y":0.25}"#).unwrap();
        let b = cdp_befehle(&e, 1280.0, 800.0);
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].0, "Input.dispatchMouseEvent");
        assert_eq!(b[0].1["type"], "mousePressed");
        assert_eq!(b[0].1["x"], 640.0);
        assert_eq!(b[0].1["y"], 200.0);
        assert_eq!(b[0].1["buttons"], 1);
        let los: Eingabe = serde_json::from_str(r#"{"a":"los","x":0.5,"y":0.25}"#).unwrap();
        assert_eq!(cdp_befehle(&los, 1280.0, 800.0)[0].1["buttons"], 0);
    }

    #[test]
    fn ziehen_haelt_die_taste() {
        let ziehen: Eingabe = serde_json::from_str(r#"{"a":"bewegt","x":0.5,"y":0.5,"g":true}"#).unwrap();
        let b = cdp_befehle(&ziehen, 1000.0, 500.0);
        assert_eq!(b[0].1["type"], "mouseMoved");
        assert_eq!(b[0].1["button"], "left");
        assert_eq!(b[0].1["buttons"], 1, "ohne gehaltene Taste malt der Notizblock nicht");
        let schweben: Eingabe = serde_json::from_str(r#"{"a":"bewegt","x":0.5,"y":0.5}"#).unwrap();
        let b = cdp_befehle(&schweben, 1000.0, 500.0);
        assert_eq!(b[0].1["button"], "none");
        assert_eq!(b[0].1["buttons"], 0);
    }

    #[test]
    fn ungueltige_eingaben_erzeugen_nichts() {
        for roh in [
            r#"{"a":"druck","x":1.5,"y":0.2}"#,
            r#"{"a":"rad","x":0.5,"y":0.5,"dy":99999}"#,
            r#"{"a":"text","t":""}"#,
            r#"{"a":"text","t":"a\u0007b"}"#,
            r#"{"a":"taste","k":"F12"}"#,
        ] {
            let e: Eingabe = serde_json::from_str(roh).unwrap();
            assert!(cdp_befehle(&e, 1000.0, 1000.0).is_empty(), "{roh}");
        }
        assert!(serde_json::from_str::<Eingabe>(r#"{"a":"befehl","x":1}"#).is_err());
    }

    /// Datumsfelder nehmen Ziffern nur als Taste an (in Chrome nachgestellt):
    /// eine einzelne Ziffer wird keyDown mit Text plus keyUp.
    #[test]
    fn einzelne_ziffer_geht_als_taste() {
        let t: Eingabe = serde_json::from_str(r#"{"a":"text","t":"7"}"#).unwrap();
        let b = cdp_befehle(&t, 1.0, 1.0);
        assert_eq!(b.len(), 2);
        assert_eq!(b[0].0, "Input.dispatchKeyEvent");
        assert_eq!(b[0].1, json!({"type":"keyDown","key":"7","code":"Digit7","windowsVirtualKeyCode":55,"text":"7"}));
        assert_eq!(b[1].1, json!({"type":"keyUp","key":"7","code":"Digit7","windowsVirtualKeyCode":55}));
        // Buchstaben, Umlaute und Ziffern in anderen Schriften bleiben insertText.
        for z in ["a", "ä", "٣"] {
            let t: Eingabe = serde_json::from_value(json!({"a":"text","t":z})).unwrap();
            assert_eq!(cdp_befehle(&t, 1.0, 1.0)[0].0, "Input.insertText", "{z}");
        }
    }

    #[test]
    fn text_und_tasten() {
        let t: Eingabe = serde_json::from_str(r#"{"a":"text","t":"EDDF"}"#).unwrap();
        assert_eq!(cdp_befehle(&t, 1.0, 1.0), vec![("Input.insertText", json!({"text":"EDDF"}))]);
        // Mehrere Ziffern am Stück (Einfügen) bleiben insertText.
        let t: Eingabe = serde_json::from_str(r#"{"a":"text","t":"1530"}"#).unwrap();
        assert_eq!(cdp_befehle(&t, 1.0, 1.0), vec![("Input.insertText", json!({"text":"1530"}))]);
        let k: Eingabe = serde_json::from_str(r#"{"a":"taste","k":"Enter"}"#).unwrap();
        let b = cdp_befehle(&k, 1.0, 1.0);
        assert_eq!(b.len(), 2);
        assert_eq!(b[0].1["text"], "\r");
        assert_eq!(b[1].1["type"], "keyUp");
    }

    #[test]
    fn groesse_wird_begrenzt_und_sitzung_geprueft() {
        assert_eq!(groesse_begrenzt(10, 99999), (GROESSE_MIN, GROESSE_MAX));
        assert_eq!(groesse_begrenzt(1024, 768), (1024, 768));
        assert_eq!(sitzung_aus(Some("ab12")), "ab12");
        assert_eq!(sitzung_aus(Some("a/b")), "");
        assert_eq!(sitzung_aus(None), "");
    }

    #[test]
    fn bild_nur_mit_schluessel() {
        assert!(schluessel_gilt(Some(schluessel())));
        assert!(!schluessel_gilt(None));
        assert!(!schluessel_gilt(Some("")));
        assert!(!schluessel_gilt(Some("0000")));
        assert_eq!(schluessel().len(), 64);
        assert_eq!(lauf_kennung().len(), 16);
        // Das Tablet vergleicht "v" mit der Version aus tauri.conf.json, die
        // paket-bauen.mjs einträgt: beide müssen gleich sein.
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../../tauri.conf.json")).expect("tauri.conf.json");
        assert_eq!(conf["version"].as_str(), Some(env!("CARGO_PKG_VERSION")));
        assert!(!schluessel().starts_with(lauf_kennung()), "Laufkennung verrät den Schlüssel nicht");
    }

    #[test]
    fn volle_sitzungstabelle_verdraengt_nur_die_aelteste() {
        let t0 = Instant::now();
        let mut m: HashMap<String, (u64, Instant)> = (0..MAX_SITZUNGEN)
            .map(|i| (format!("s{i}"), (i as u64, t0 + Duration::from_millis(i as u64))))
            .collect();
        platz_schaffen(&mut m, "neu");
        assert_eq!(m.len(), MAX_SITZUNGEN - 1);
        assert!(!m.contains_key("s0"), "die älteste weicht");
        assert!(m.contains_key("s1") && m.contains_key(&format!("s{}", MAX_SITZUNGEN - 1)));
        // Bekannte Sitzung: nichts verdrängen.
        let mut voll: HashMap<String, (u64, Instant)> =
            (0..MAX_SITZUNGEN).map(|i| (format!("s{i}"), (0, t0))).collect();
        platz_schaffen(&mut voll, "s3");
        assert_eq!(voll.len(), MAX_SITZUNGEN);
    }

    #[test]
    fn kein_tablet_fenster_nach_dem_hauptfenster() {
        assert!(fenster_erlaubt(false, true));
        assert!(!fenster_erlaubt(true, true), "Hauptfenster zu → nicht neu bauen");
        assert!(!fenster_erlaubt(false, false), "Beenden läuft → nicht neu bauen");
    }

    #[test]
    fn nur_webadressen_gehen_an_den_browser() {
        assert!(extern_oeffnen_erlaubt("https://german-sky-group.eu/x"));
        assert!(extern_oeffnen_erlaubt("HTTP://example.org"));
        for u in ["file:///C:/Windows", "javascript:alert(1)", "ms-settings:", "about:blank", ""] {
            assert!(!extern_oeffnen_erlaubt(u), "{u}");
        }
    }

    /// Beide Tests teilen den globalen Bild-Zustand.
    static TEST_SPERRE: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn gleiches_bild_zaehlt_nicht_als_neu() {
        let _sperre = TEST_SPERRE.lock().unwrap_or_else(|e| e.into_inner());
        bild_ablegen(vec![1, 2, 3]);
        let nr = zustand().nr;
        bild_ablegen(vec![1, 2, 3]);
        assert_eq!(zustand().nr, nr, "gleiches Bild darf das Tablet nicht neu laden lassen");
        bild_ablegen(vec![1, 2, 4]);
        assert_eq!(zustand().nr, nr + 1);
    }

    #[test]
    fn schon_gesehenes_bild_wird_nicht_wiederholt() {
        assert!(neu_fuer_sitzung(0, 0), "neue Sitzung bekommt das aktuelle Bild");
        assert!(neu_fuer_sitzung(0, 5));
        assert!(neu_fuer_sitzung(4, 5));
        assert!(!neu_fuer_sitzung(5, 5), "ohne neues Bild nichts schicken");
    }

    #[test]
    fn fokus_antwort_wird_gelesen() {
        assert_eq!(tippen_aus_antwort(r#"{"result":{"type":"boolean","value":true}}"#), Some(true));
        assert_eq!(tippen_aus_antwort(r#"{"result":{"type":"boolean","value":false}}"#), Some(false));
        assert_eq!(tippen_aus_antwort(r#"{"exceptionDetails":{}}"#), None);
    }

    #[test]
    fn neues_bild_weckt_wartende() {
        let _sperre = TEST_SPERRE.lock().unwrap_or_else(|e| e.into_inner());
        let mut rx = sim_bild().neu.subscribe();
        let vorher = *rx.borrow();
        bild_ablegen(vec![7, 7, 7]);
        let rt = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
        rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(1), rx.wait_for(|n| *n > vorher))
                .await
                .expect("geweckt")
                .unwrap();
        });
        assert_eq!(zustand().bild.as_deref(), Some(&[7u8, 7, 7][..]));
    }
}
