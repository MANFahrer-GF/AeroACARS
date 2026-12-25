//! PMDG-Freischaltung (Thomas 25.12.2026): PMDG gibt seine Cockpit-Daten nur
//! heraus, wenn in der Options-Datei der Variante `[SDK]` mit
//! `EnableDataBroadcast=1` steht. Der Pilot stimmt einmal zu, AeroACARS
//! traegt die Zeile ein und haelt sie nach.
//!
//! # Warum ein Vormerken noetig ist
//!
//! - Die Datei gibt es erst, wenn die Variante einmal geladen war. Selbst
//!   anlegen hilft vermutlich nicht: PMDG schreibt seine eigene.
//! - PMDG schreibt sie beim Entladen neu. Eingetragen wird deshalb nur, wenn
//!   kein MSFS laeuft.
//! - Eine frische, fast leere Datei setzt PMDG manchmal zurueck, und ein
//!   PMDG-Update kann den Eintrag loeschen. Also wird nachgesehen und
//!   nachgetragen; `schreibungen` zaehlt, wie oft hintereinander.
//!
//! Ohne gespeicherte Zustimmung wird keine Datei angefasst.
//! Einstellung und Merker: `pmdg_freischaltung.json` im Konfigurationsordner.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sim_core::pmdg_paket::{ist_paket, PAKETE, VORSATZ};
use tauri::{AppHandle, Manager};

const CONFIG_FILE: &str = "pmdg_freischaltung.json";
const TAKT: Duration = Duration::from_secs(30);
/// Groesser ist keine Options-Datei; dann lieber nicht anfassen.
const MAX_BYTES: u64 = 1024 * 1024;

const SCHLUESSEL: &str = "EnableDataBroadcast";
const EINTRAG: &str = "EnableDataBroadcast=1";
const BOM: &[u8] = b"\xEF\xBB\xBF";

/// `ng3`/`x777` samt Dateinamen (heutiger zuerst, dann der alte); `None` =
/// kein PMDG-737/777-Paket, auch Bemalungsordner (`738-liveries`).
fn familie(kuerzel: &str) -> Option<(&'static str, [&'static str; 2])> {
    if !ist_paket(kuerzel) {
        return None;
    }
    match &kuerzel[..2] {
        "73" => Some(("ng3", ["737_Options.ini", "737NG3_Options.ini"])),
        "77" => Some(("x777", ["777_Options.ini", "777X_Options.ini"])),
        _ => None,
    }
}

// ─── Dateiinhalt (rein) ─────────────────────────────────────────────────

/// Zeilen samt Zeilenende, Byte fuer Byte (die Kodierung ist PMDGs Sache).
fn zeilen(inhalt: &[u8]) -> Vec<&[u8]> {
    inhalt.split_inclusive(|b| *b == b'\n').collect()
}

fn ohne_rand(zeile: &[u8]) -> String {
    String::from_utf8_lossy(zeile).trim_start_matches('\u{feff}').trim().to_string()
}

fn ist_schluessel(zeile: &str) -> bool {
    zeile
        .split_once('=')
        .is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case(SCHLUESSEL))
}

/// Erster `[SDK]`-Abschnitt: Kopfzeile und Ende (Zeilennummern).
fn sdk_abschnitt(z: &[&[u8]]) -> Option<(usize, usize)> {
    let kopf = z.iter().position(|l| ohne_rand(l).eq_ignore_ascii_case("[SDK]"))?;
    let ende = z[kopf + 1..]
        .iter()
        .position(|l| ohne_rand(l).starts_with('['))
        .map_or(z.len(), |n| kopf + 1 + n);
    Some((kopf, ende))
}

/// Steht der Eintrag so da, wie PMDG ihn liest? Leerzeichen hinter `[SDK]`
/// zaehlen als „nein“ (PMDG erkennt den Abschnitt dann nicht), ebenso ein
/// Eintrag als letzte Zeile ohne Zeilenende (PMDG verwirft ihn).
pub(crate) fn ist_freigeschaltet(inhalt: &[u8]) -> bool {
    let z = zeilen(inhalt);
    let Some((kopf, ende)) = sdk_abschnitt(&z) else {
        return false;
    };
    let kopf_sauber = String::from_utf8_lossy(z[kopf]).trim_start_matches('\u{feff}').trim_end_matches(['\r', '\n']) == "[SDK]";
    let mut werte = z[kopf + 1..ende].iter().filter(|l| ist_schluessel(&ohne_rand(l))).peekable();
    kopf_sauber
        && werte.peek().is_some()
        && werte.all(|l| l.ends_with(b"\n") && ohne_rand(l).split_once('=').is_some_and(|(_, w)| w.trim() == "1"))
}

/// Der Inhalt mit Eintrag; alles andere bleibt Byte fuer Byte stehen.
pub(crate) fn mit_eintrag(inhalt: &[u8]) -> Vec<u8> {
    if ist_freigeschaltet(inhalt) {
        return inhalt.to_vec();
    }
    let nl: &str = if inhalt.contains(&b'\n') && !inhalt.windows(2).any(|w| w == b"\r\n") { "\n" } else { "\r\n" };
    let z = zeilen(inhalt);
    let mut aus: Vec<u8> = Vec::with_capacity(inhalt.len() + 64);
    let eintrag = format!("{EINTRAG}{nl}");
    let Some((kopf, ende)) = sdk_abschnitt(&z) else {
        aus.extend_from_slice(inhalt);
        if !inhalt.is_empty() && !inhalt.ends_with(b"\n") {
            aus.extend_from_slice(nl.as_bytes());
        }
        if !inhalt.is_empty() {
            aus.extend_from_slice(nl.as_bytes());
        }
        aus.extend_from_slice(format!("[SDK]{nl}{eintrag}{nl}").as_bytes());
        return aus;
    };
    let vorhanden = z[kopf + 1..ende].iter().any(|l| ist_schluessel(&ohne_rand(l)));
    for (i, l) in z.iter().enumerate() {
        if i == kopf {
            if l.starts_with(BOM) {
                aus.extend_from_slice(BOM);
            }
            aus.extend_from_slice(format!("[SDK]{nl}").as_bytes());
            if !vorhanden {
                aus.extend_from_slice(eintrag.as_bytes());
            }
        } else if i > kopf && i < ende && ist_schluessel(&ohne_rand(l)) {
            aus.extend_from_slice(eintrag.as_bytes());
        } else {
            aus.extend_from_slice(l);
        }
    }
    // Leerzeile am Dateiende, sonst verwirft PMDG den letzten Eintrag.
    if ende == z.len() {
        if !aus.ends_with(b"\n") {
            aus.extend_from_slice(nl.as_bytes());
        }
        if !aus.ends_with(b"\n\n") && !aus.ends_with(b"\r\n\r\n") {
            aus.extend_from_slice(nl.as_bytes());
        }
    }
    aus
}

// ─── Ablagen und Varianten ──────────────────────────────────────────────

/// Eine MSFS-Installation: Name (wie in `aircraft_scan`), PMDG-Ablage und
/// Community-Ordner.
#[derive(Debug, Clone)]
pub(crate) struct Ablage {
    simulator: &'static str,
    /// Meist eine; MSFS 2024 fuehrt fuer 2020er Flugzeuge eine zweite.
    wurzeln: Vec<PathBuf>,
    /// Community und Marktplatz-Ordner.
    pakete: Vec<PathBuf>,
}

fn ablagen() -> Vec<Ablage> {
    let installiert = crate::aircraft_scan::paketordner_je_simulator();
    let lokal = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let roaming = std::env::var_os("APPDATA").map(PathBuf::from);
    let store24 = "Packages/Microsoft.Limitless_8wekyb3d8bbwe/LocalState/WASM";
    let steam24 = "Microsoft Flight Simulator 2024/WASM";
    let store20 = "Packages/Microsoft.FlightSimulator_8wekyb3d8bbwe/LocalState/packages";
    let steam20 = "Microsoft Flight Simulator/Packages";
    [
        ("MSFS 2024 (Microsoft Store)", &lokal, store24, &["MSFS2024", "MSFS2020"][..]),
        ("MSFS 2024 (Steam)", &roaming, steam24, &["MSFS2024", "MSFS2020"][..]),
        ("MSFS 2020 (Microsoft Store)", &lokal, store20, &[""][..]),
        ("MSFS 2020 (Steam)", &roaming, steam20, &[""][..]),
    ]
    .into_iter()
    .filter_map(|(simulator, basis, rest, unter)| {
        let basis = basis.as_ref()?.join(rest);
        Some(Ablage {
            simulator,
            wurzeln: unter.iter().map(|u| basis.join(u)).collect(),
            pakete: installiert.iter().filter(|(_, l)| *l == simulator).map(|(p, _)| p.clone()).collect(),
        })
    })
    .collect()
}

/// Was die Oberflaeche je Variante zeigt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Lage {
    /// Installiert, aber die Options-Datei gibt es noch nicht.
    NieGeladen,
    Aus,
    An,
    /// Datei da, aber nicht lesbar oder keine Textdatei.
    Unlesbar,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Variante {
    id: String,
    /// Kuerzel wie `paket` in `pmdg_status`.
    paket: String,
    name: String,
    /// Weitere Ausfuehrungen im selben Paket („BBJ2, BCF, BDSF“).
    auch: &'static str,
    /// `ng3` / `x777` wie in `pmdg_status`.
    familie: &'static str,
    simulator: &'static str,
    lage: Lage,
    /// Wie oft hintereinander eingetragen, ohne dass es gehalten hat.
    schreibungen: u32,
    /// Von uns eingetragen und seither nicht bestaetigt (Unix-Sekunden).
    eingetragen_am: Option<i64>,
    /// Seit unserem Eintrag kamen Cockpit-Daten an.
    daten_gesehen: bool,
    /// Letzter Versuch gescheitert (Schreibschutz, Rechte).
    fehler: bool,
    #[serde(skip)]
    datei: Option<PathBuf>,
}

fn lesen(datei: &Path) -> Option<Vec<u8>> {
    let meta = std::fs::metadata(datei).ok()?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return None;
    }
    let inhalt = std::fs::read(datei).ok()?;
    // UTF-16 (oder gar keine Textdatei): nicht anfassen.
    (!inhalt.contains(&0)).then_some(inhalt)
}

/// Kuerzel aller PMDG-Pakete in einem Ordner.
fn kuerzel_in(ordner: &Path) -> Vec<String> {
    let Ok(inhalt) = std::fs::read_dir(ordner) else { return Vec::new() };
    inhalt
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_lowercase();
            let k = name.strip_prefix(VORSATZ)?;
            familie(k).is_some().then(|| k.to_string())
        })
        .collect()
}

fn finden(ablagen: &[Ablage], merker: &Merker) -> Vec<Variante> {
    let mut aus = Vec::new();
    for a in ablagen {
        let installiert: BTreeSet<String> = a.pakete.iter().flat_map(|p| kuerzel_in(p)).collect();
        let mut alle = installiert.clone();
        alle.extend(a.wurzeln.iter().flat_map(|w| kuerzel_in(w)));
        let mut alle: Vec<String> = alle.into_iter().collect();
        alle.sort_by_key(|k| PAKETE.iter().position(|(p, _, _)| p == k).unwrap_or(PAKETE.len()));
        for paket in alle {
            let Some((fam, namen)) = familie(&paket) else { continue };
            let dateien: Vec<(usize, PathBuf)> = a
                .wurzeln
                .iter()
                .enumerate()
                .filter_map(|(n, w)| {
                    let work = w.join(format!("{VORSATZ}{paket}")).join("work");
                    namen.iter().map(|d| work.join(d)).find(|p| p.exists()).map(|p| (n, p))
                })
                .collect();
            let mut melden = |id: String, lage: Lage, datei: Option<PathBuf>| {
                let bekannt = PAKETE.iter().find(|(p, _, _)| *p == paket);
                let e = merker.eintraege.get(&id);
                aus.push(Variante {
                    paket: paket.clone(),
                    name: bekannt.map_or_else(|| format!("{VORSATZ}{paket}"), |(_, n, _)| n.to_string()),
                    auch: bekannt.map_or("", |(_, _, a)| a),
                    familie: fam,
                    simulator: a.simulator,
                    lage,
                    schreibungen: e.map_or(0, |e| e.schreibungen),
                    eingetragen_am: e.map(|e| e.am),
                    daten_gesehen: e.is_some_and(|e| e.daten_gesehen),
                    fehler: merker.fehler.contains(&id),
                    datei,
                    id,
                });
            };
            if dateien.is_empty() {
                // Ein uebrig gebliebener Ablageordner ohne Paket zaehlt nicht.
                if installiert.contains(&paket) {
                    melden(format!("{}|{paket}", a.simulator), Lage::NieGeladen, None);
                }
                continue;
            }
            for (n, p) in dateien {
                let lage = match lesen(&p) {
                    None => Lage::Unlesbar,
                    Some(i) if ist_freigeschaltet(&i) => Lage::An,
                    Some(_) => Lage::Aus,
                };
                let zusatz = if n == 0 { String::new() } else { format!("|{n}") };
                melden(format!("{}|{paket}{zusatz}", a.simulator), lage, Some(p));
            }
        }
    }
    aus
}

// ─── Merker ─────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Eintrag {
    schreibungen: u32,
    am: i64,
    /// Aenderungszeit der Datei nach unserem Schreiben. Eine andere heisst:
    /// PMDG hat sie seither angefasst, das Flugzeug war also geladen.
    datei_ns: u64,
    #[serde(default)]
    daten_gesehen: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Merker {
    /// `None` = noch nie gefragt.
    #[serde(default)]
    zustimmung: Option<bool>,
    #[serde(default)]
    eintraege: BTreeMap<String, Eintrag>,
    /// Nur im Speicher: beim naechsten Start wird neu versucht.
    #[serde(skip)]
    fehler: BTreeSet<String>,
}

fn aenderungszeit(datei: &Path) -> u64 {
    std::fs::metadata(datei)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos() as u64)
}

/// Ersetzt eine Datei in einem Zug (Zwischendatei, dann umbenennen): Bricht
/// der Rechner mittendrin ab, steht noch der alte Inhalt da, nie ein halber.
fn ersetzen(ziel: &Path, inhalt: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let mut neben = ziel.as_os_str().to_owned();
    neben.push(".aeroacars-neu");
    let neben = PathBuf::from(neben);
    let ergebnis = std::fs::File::create(&neben)
        .and_then(|mut f| {
            f.write_all(inhalt)?;
            f.sync_all()
        })
        .and_then(|()| std::fs::rename(&neben, ziel))
        .map_err(|e| e.to_string());
    if ergebnis.is_err() {
        let _ = std::fs::remove_file(&neben);
    }
    ergebnis
}

/// Sichert die Datei daneben und traegt ein. Eine schreibgeschuetzte Datei
/// bleibt, wie sie ist: das hat jemand so gewollt.
fn eintragen(datei: &Path) -> Result<(), String> {
    if std::fs::metadata(datei).map_err(|e| e.to_string())?.permissions().readonly() {
        return Err("schreibgeschuetzt".into());
    }
    let alt = lesen(datei).ok_or("nicht lesbar")?;
    let mut sicherung = datei.as_os_str().to_owned();
    sicherung.push(".aeroacars-sicherung");
    ersetzen(Path::new(&sicherung), &alt).map_err(|e| format!("Sicherung: {e}"))?;
    ersetzen(datei, &mit_eintrag(&alt))
}

/// Ein Durchgang. `msfs_laeuft` wird erst gefragt, wenn etwas ansteht, und
/// vor jedem Schreiben noch einmal; `None` (unbekannt) zaehlt als „laeuft“.
/// Liefert `true`, wenn sich der gespeicherte Merker geaendert hat.
fn durchgang(ablagen: &[Ablage], merker: &mut Merker, paket_live: Option<&str>, jetzt: i64, msfs_laeuft: &dyn Fn() -> Option<bool>) -> bool {
    if merker.zustimmung != Some(true) {
        return false;
    }
    let vorher = merker.clone();
    let varianten = finden(ablagen, merker);
    // Dasselbe Paket in zwei Simulatoren: Die Daten sagen nicht, aus welchem
    // sie kommen, dann zaehlt nur die Datei.
    let eindeutig = |paket: &str| varianten.iter().filter(|v| v.paket == paket).count() == 1;
    for v in &varianten {
        let Some(datei) = &v.datei else { continue };
        match v.lage {
            Lage::An => {
                merker.fehler.remove(&v.id);
                // Gehalten ist der Eintrag erst, wenn er nach einem Flug noch
                // steht: PMDG schreibt die Datei beim Entladen neu. Dass das
                // Flugzeug geladen war, zeigen Daten oder die Aenderungszeit.
                let Some(e) = merker.eintraege.get_mut(&v.id) else { continue };
                match msfs_laeuft() {
                    Some(true) if paket_live == Some(v.paket.as_str()) && eindeutig(&v.paket) => e.daten_gesehen = true,
                    Some(false) if e.daten_gesehen || aenderungszeit(datei) != e.datei_ns => {
                        merker.eintraege.remove(&v.id);
                    }
                    _ => {}
                }
            }
            Lage::Aus => {
                if msfs_laeuft() != Some(false) {
                    continue;
                }
                match eintragen(datei) {
                    Ok(()) => {
                        tracing::info!(variante = %v.id, "PMDG-Freischaltung eingetragen");
                        merker.fehler.remove(&v.id);
                        let schreibungen = merker.eintraege.get(&v.id).map_or(0, |e| e.schreibungen) + 1;
                        let eintrag = Eintrag { schreibungen, am: jetzt, datei_ns: aenderungszeit(datei), daten_gesehen: false };
                        merker.eintraege.insert(v.id.clone(), eintrag);
                    }
                    Err(e) => {
                        if merker.fehler.insert(v.id.clone()) {
                            tracing::warn!(variante = %v.id, fehler = %e, "PMDG-Freischaltung nicht eingetragen");
                        }
                    }
                }
            }
            Lage::NieGeladen | Lage::Unlesbar => {}
        }
    }
    merker.zustimmung != vorher.zustimmung || merker.eintraege != vorher.eintraege
}

// ─── Anbindung ──────────────────────────────────────────────────────────

/// Merker im Speicher; die Sperre haelt auch Durchgang und Abschalten
/// auseinander: nach „aus“ schreibt kein laufender Durchgang mehr.
static MERKER: Mutex<Option<Merker>> = Mutex::new(None);

fn config_path(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|d| d.join(CONFIG_FILE))
}

fn merker_lesen(pfad: &Path) -> Merker {
    std::fs::read(pfad).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn merker_schreiben(pfad: &Path, m: &Merker) -> std::io::Result<()> {
    if let Some(ordner) = pfad.parent() {
        std::fs::create_dir_all(ordner)?;
    }
    std::fs::write(pfad, serde_json::to_vec_pretty(m).expect("Merker serialisiert immer"))
}

fn mit_merker<T>(app: &AppHandle, f: impl FnOnce(&mut Merker, Option<&Path>) -> T) -> T {
    let pfad = config_path(app);
    let mut g = MERKER.lock().unwrap_or_else(|e| e.into_inner());
    let m = g.get_or_insert_with(|| pfad.as_deref().map(merker_lesen).unwrap_or_default());
    f(m, pfad.as_deref())
}

/// Verbunden heisst „laeuft“, auch wenn die Prozessliste schweigt.
fn msfs_laeuft(app: &AppHandle) -> Option<bool> {
    #[cfg(target_os = "windows")]
    {
        let state = app.state::<crate::AppState>();
        let verbunden = state.msfs.lock().expect("msfs lock").state() == sim_msfs::ConnectionState::Connected;
        if verbunden {
            return Some(true);
        }
    }
    let _ = app;
    sim_core::process_probe::laufende_simulatoren().map(|l| l.msfs)
}

/// Kuerzel des geladenen PMDG-Pakets, wenn seine Daten ankommen.
fn paket_live(app: &AppHandle) -> Option<String> {
    let s = crate::pmdg_status(app.state::<crate::AppState>());
    s.paket.filter(|_| s.ever_received)
}

fn ausfuehren(app: &AppHandle) {
    let live = paket_live(app);
    mit_merker(app, |m, pfad| {
        if durchgang(&ablagen(), m, live.as_deref(), chrono::Utc::now().timestamp(), &|| msfs_laeuft(app)) {
            if let Some(Err(e)) = pfad.map(|p| merker_schreiben(p, m)) {
                tracing::warn!(fehler = %e, "PMDG-Freischaltung: Merker nicht gespeichert");
            }
        }
    });
}

/// Nur unter Windows: PMDG gibt es nur dort.
pub fn spawn(app: AppHandle) {
    if !cfg!(target_os = "windows") {
        return;
    }
    let gestartet = std::thread::Builder::new().name("pmdg-freischaltung".into()).spawn(move || loop {
        ausfuehren(&app);
        std::thread::sleep(TAKT);
    });
    if let Err(e) = gestartet {
        tracing::warn!(fehler = %e, "PMDG-Freischaltung: Takt nicht gestartet");
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Stand {
    /// `false` ausserhalb von Windows: die Oberflaeche zeigt dann nichts.
    unterstuetzt: bool,
    zustimmung: Option<bool>,
    varianten: Vec<Variante>,
}

pub fn stand(app: &AppHandle) -> Stand {
    if !cfg!(target_os = "windows") {
        return Stand { unterstuetzt: false, zustimmung: None, varianten: Vec::new() };
    }
    mit_merker(app, |m, _| Stand { unterstuetzt: true, zustimmung: m.zustimmung, varianten: finden(&ablagen(), m) })
}

/// Zustimmung setzen. „Aus“ laesst vorhandene Eintraege stehen, sie koennen
/// anderen Programmen gehoeren.
pub fn setzen(app: &AppHandle, an: bool) -> Result<Stand, String> {
    mit_merker(app, |m, pfad| {
        let mut neu = m.clone();
        neu.zustimmung = Some(an);
        merker_schreiben(pfad.ok_or("kein Konfigurationsverzeichnis")?, &neu).map_err(|e| e.to_string())?;
        *m = neu;
        Ok::<(), String>(())
    })?;
    tracing::info!(an, "PMDG-Freischaltung: Einstellung geaendert");
    if an && cfg!(target_os = "windows") {
        ausfuehren(app);
    }
    Ok(stand(app))
}

#[cfg(test)]
#[path = "pmdg_freischaltung_tests.rs"]
mod tests;
