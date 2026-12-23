//! Regelschicht (`flugzeugregeln-1`): laesst `module/regeln.wasm` der
//! Generation laufen. Schnittstelle: `sim_core::regelschicht`, Anleitung:
//! `docs/flugzeugregeln.md`.
//!
//! Die Adapter rufen [`Regelwerk::schritt`] am Ende von `snapshot()`. Dort
//! wird nie gerechnet: Ein eigener Faden bearbeitet den juengsten Stand, der
//! Snapshot bekommt das letzte Ergebnis. Ein langsames oder kaputtes Modul
//! haelt so weder Streamer noch Landeerkennung auf.
//!
//! Rueckfall je Flugzeug: Modul des Pakets → eingebautes Modul → keine
//! Regeln (dann gilt die eingebaute Logik der Adapter wie vorher).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use bewertung_host::{Host, Instanz};
use serde_json::{Map, Value};
use sim_core::regelschicht::{self, Anzeige, Ausgabe, Eingabe, Flugzeug, Meldung, Quelle, Regelstand, Umfeld, Wert};
use sim_core::{AircraftProfile, SimSnapshot};

/// Rechenzeitgrenze je Takt. Gemessen 23.12.2026: Laeuft die ganze Auswertung
/// des Clients im Modul (Abnahmefall 3, 565 Felder), braucht ein Takt 31 Mio.
/// Schritte, rund 3 ms.
const FUEL_GRENZE: u64 = 200_000_000;
const EXPORTE: &[&str] = &["memory", "alloc", "regeln"];
const TAKT: Duration = Duration::from_millis(100);
const TAKT_MIN_MS: u32 = 50;
const TAKT_MAX_MS: u32 = 60_000;
/// Haengt ein Auftrag laenger, gilt das letzte Ergebnis nicht mehr.
const ERGEBNIS_HAELT: Duration = Duration::from_secs(5);
/// Eine Meldung wartet hoechstens so lange auf einen laufenden Flug.
const MELDUNG_HAELT: Duration = Duration::from_secs(30);
/// Hoechstens so viele Protokollzeilen je Minute.
const MELDUNGEN_JE_MINUTE: usize = 30;
const TEXT_MAX: usize = 300;
/// So lange gilt die zuletzt genannte Flugphase.
const PHASE_HAELT: Duration = Duration::from_secs(60);

/// Welches Flugzeug geladen ist. Aendert sich etwas davon, beginnt das Modul
/// von vorn.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Schluessel {
    sim: String,
    titel: Option<String>,
    icao: Option<String>,
    pfad: Option<String>,
    /// Kommt einen Block nach dem Pfad, wenn nur der Ordner das Flugzeug verraet.
    profil: AircraftProfile,
    lauf: u64,
}

struct Auftrag {
    nr: u64,
    eingabe: Eingabe,
}

#[derive(Default)]
struct Innen {
    schluessel: Option<Schluessel>,
    /// Zaehlt die Flugzeuge; ein Ergebnis mit alter Nummer gilt nicht.
    nr: u64,
    auftrag: Option<Auftrag>,
    /// Seit wann ein Auftrag unbearbeitet ist.
    offen_seit: Option<Instant>,
    letzter: Option<Instant>,
    takt: Duration,
    quellen: Arc<Vec<Quelle>>,
    braucht: Vec<String>,
    felder: Map<String, Value>,
    werte: BTreeMap<String, Wert>,
    stand: Option<Regelstand>,
    gemeldet: BTreeSet<String>,
    meldungen: VecDeque<(Instant, Meldung)>,
    /// Zeitpunkte der letzten angenommenen Meldungen.
    meldezeiten: VecDeque<Instant>,
    phase: Option<(Instant, String)>,
}

impl Innen {
    fn meldungen_aufnehmen(&mut self, neu: Vec<Meldung>, jetzt: Instant) {
        for mut m in neu {
            while self.meldezeiten.front().is_some_and(|t| jetzt.duration_since(*t) >= Duration::from_secs(60)) {
                self.meldezeiten.pop_front();
            }
            m.text = kuerzen(&m.text);
            m.detail = m.detail.as_deref().map(kuerzen);
            if m.text.is_empty() {
                continue;
            }
            if self.meldezeiten.len() >= MELDUNGEN_JE_MINUTE {
                if self.gemeldet.insert("\0meldungen".into()) {
                    tracing::warn!(text = %m.text, "Flugzeugregeln: zu viele Meldungen, weitere entfallen");
                }
                return;
            }
            self.meldezeiten.push_back(jetzt);
            self.meldungen.push_back((jetzt, m));
        }
    }
}

fn kuerzen(t: &str) -> String {
    t.trim().chars().take(TEXT_MAX).collect()
}

/// Ein Modul und woher es kommt.
struct Modul {
    weg: &'static str,
    wasm: &'static [u8],
    host: Option<Host>,
}

/// Der rechnende Teil; gehoert dem Faden.
struct Rechner {
    module: Vec<Modul>,
    /// Flugzeug, zu dem `instanz` gehoert.
    nr: u64,
    /// Stufe in `module`; hinter dem Ende laufen keine Regeln.
    stufe: usize,
    instanz: Option<Instanz>,
}

impl Rechner {
    fn neu(module: Vec<(&'static str, &'static [u8])>) -> Self {
        let module = module.into_iter().map(|(weg, wasm)| Modul { weg, wasm, host: None }).collect();
        Self { module, nr: 0, stufe: 0, instanz: None }
    }

    /// Einen Takt rechnen. `None`: Fuer dieses Flugzeug laufen keine Regeln.
    fn takt(&mut self, a: Auftrag) -> Option<(&'static str, Ausgabe)> {
        let mut e = a.eingabe;
        if a.nr != self.nr {
            (self.nr, self.stufe, self.instanz) = (a.nr, 0, None);
        }
        while let Some(m) = self.module.get_mut(self.stufe) {
            e.neu = self.instanz.is_none();
            if e.neu {
                // Die Quellen kennt eine frische Instanz noch nicht.
                e.werte.clear();
                e.unbestaetigt.clear();
            }
            match rufen(m, &mut self.instanz, &e) {
                Ok(aus) => return Some((m.weg, aus)),
                Err(grund) => {
                    tracing::warn!(weg = m.weg, %grund, titel = ?e.flugzeug.titel, "Flugzeugregeln: Modul gescheitert");
                    self.instanz = None;
                    self.stufe += 1;
                }
            }
        }
        None
    }
}

fn rufen(m: &mut Modul, instanz: &mut Option<Instanz>, e: &Eingabe) -> Result<Ausgabe, String> {
    if m.host.is_none() {
        m.host = Some(Host::neu_mit(m.wasm, EXPORTE).map_err(|e| e.to_string())?);
    }
    let i = match (instanz, &m.host) {
        (Some(i), _) => i,
        (leer, Some(h)) => leer.insert(h.instanz("regeln", FUEL_GRENZE).map_err(|e| e.to_string())?),
        _ => return Err("kein Modul".into()),
    };
    let json = serde_json::to_string(e).map_err(|e| e.to_string())?;
    let (aus, _) = i.aufrufen(&json, FUEL_GRENZE).map_err(|e| e.to_string())?;
    serde_json::from_str(&aus).map_err(|e| format!("Antwort ungueltig: {e}"))
}

/// Selbsttest eines Paketstands: Das Modul laedt und beantwortet je Simulator
/// zwei Takte.
pub(crate) fn pruefen(wasm: &[u8]) -> Result<(), String> {
    let wasm: &'static [u8] = Box::leak(wasm.to_vec().into_boxed_slice());
    for sim in ["Msfs2024", "XPlane12"] {
        let mut m = Modul { weg: "paket", wasm, host: None };
        let mut instanz = None;
        for neu in [true, false] {
            let e = Eingabe { schnittstelle: regelschicht::SCHNITTSTELLE, neu, sim: sim.into(), ..Default::default() };
            rufen(&mut m, &mut instanz, &e)?;
        }
    }
    Ok(())
}

pub(crate) struct Regelwerk {
    innen: Mutex<Innen>,
    wecker: Condvar,
}

impl Regelwerk {
    fn neu() -> Self {
        Self { innen: Mutex::default(), wecker: Condvar::new() }
    }

    fn innen(&self) -> std::sync::MutexGuard<'_, Innen> {
        self.innen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn schritt_um(&self, snap: &mut SimSnapshot, umfeld: Umfeld, jetzt: Instant) -> Arc<Vec<Quelle>> {
        let sim = kennung(&snap.simulator);
        let neu = Schluessel {
            sim: sim.clone(),
            titel: snap.aircraft_title.clone(),
            icao: snap.aircraft_icao.clone(),
            pfad: umfeld.pfad.clone(),
            profil: snap.aircraft_profile,
            lauf: umfeld.lauf,
        };
        let mut sperre = self.innen();
        let i = &mut *sperre;
        if i.schluessel.as_ref() != Some(&neu) {
            // Ein gleichzeitig laufender Aufruf, der noch das vorige Flugzeug
            // in der Hand hat, dreht nichts zurueck.
            if i.schluessel.as_ref().is_some_and(|a| a.sim == neu.sim && neu.lauf < a.lauf) {
                return Arc::clone(&i.quellen);
            }
            let alt = std::mem::take(i);
            *i = Innen {
                schluessel: Some(neu),
                nr: alt.nr + 1,
                takt: TAKT,
                // Nur die Mengengrenze bleibt; Zeilen und Phase gehoeren zum
                // vorigen Flugzeug.
                meldezeiten: alt.meldezeiten,
                ..Default::default()
            };
        }
        if i.letzter.is_none_or(|t| jetzt.duration_since(t) >= i.takt) {
            i.letzter = Some(jetzt);
            let mut werte = umfeld.werte;
            let bestellt: BTreeSet<&str> = i.quellen.iter().map(Quelle::id).collect();
            werte.retain(|id, _| bestellt.contains(id.as_str()));
            let mut felder = Map::new();
            if !i.braucht.is_empty() {
                let mut alle = regelschicht::als_objekt(snap).unwrap_or_default();
                for name in &i.braucht {
                    if let Some(v) = feld_nehmen(&mut alle, name) {
                        felder.insert(name.clone(), v);
                    }
                }
            }
            let eingabe = Eingabe {
                schnittstelle: regelschicht::SCHNITTSTELLE,
                neu: false,
                jetzt_ms: snap.timestamp.timestamp_millis(),
                sim,
                flugzeug: Flugzeug {
                    titel: snap.aircraft_title.clone(),
                    ui_name: snap.aircraft_ui_name.clone(),
                    icao: snap.aircraft_icao.clone(),
                    kennzeichen: snap.aircraft_registration.clone(),
                    pfad: umfeld.pfad,
                    profil: kennung(&snap.aircraft_profile),
                },
                phase: i.phase.as_ref().filter(|(t, _)| jetzt.duration_since(*t) < PHASE_HAELT).map(|(_, p)| p.clone()),
                felder,
                werte,
                unbestaetigt: umfeld.unbestaetigt,
            };
            let nr = i.nr;
            i.auftrag = Some(Auftrag { nr, eingabe });
            i.offen_seit.get_or_insert(jetzt);
            self.wecker.notify_one();
        }
        if i.stand.is_some() && i.offen_seit.is_none_or(|t| jetzt.duration_since(t) < ERGEBNIS_HAELT) {
            for name in regelschicht::anwenden(snap, &i.felder) {
                if i.gemeldet.insert(name.clone()) {
                    tracing::warn!(feld = %name, "Flugzeugregeln: Feld nicht setzbar");
                }
            }
            snap.freie_anzeigen = (!i.werte.is_empty()).then(|| i.werte.clone());
            snap.regelstand.clone_from(&i.stand);
        }
        Arc::clone(&i.quellen)
    }

    /// Den juengsten Auftrag rechnen und das Ergebnis ablegen. `false`, wenn
    /// keiner da ist.
    fn arbeiten(&self, r: &mut Rechner, jetzt: Instant) -> bool {
        let Some(a) = self.innen().auftrag.take() else { return false };
        let nr = a.nr;
        let ergebnis = r.takt(a);
        let mut i = self.innen();
        if i.nr != nr {
            return true;
        }
        if i.auftrag.is_none() {
            i.offen_seit = None;
        }
        let Some((weg, aus)) = ergebnis else {
            // Keine Regeln fuer dieses Flugzeug: Quellen abbestellen.
            i.quellen = Arc::default();
            i.braucht.clear();
            i.stand = None;
            i.takt = Duration::from_millis(u64::from(TAKT_MAX_MS));
            return true;
        };
        if let Some(q) = aus.quellen {
            let q = regelschicht::quellen_pruefen(q);
            if q != *i.quellen {
                i.quellen = Arc::new(q);
            }
        }
        if let Some(b) = aus.braucht {
            i.braucht = b;
        }
        if let Some(ms) = aus.takt_ms {
            i.takt = Duration::from_millis(u64::from(ms.clamp(TAKT_MIN_MS, TAKT_MAX_MS)));
        }
        let mut stand = i.stand.take().unwrap_or_default();
        if stand.weg != weg || stand.name != aus.name {
            tracing::info!(weg, regeln = ?aus.name, quellen = i.quellen.len(), "Flugzeugregeln");
        }
        (stand.weg, stand.name) = (weg.to_string(), aus.name);
        if let Some(a) = aus.anzeigen {
            stand.anzeigen = anzeigen_pruefen(a);
        }
        i.werte = aus.werte;
        i.werte.retain(|id, w| {
            stand.anzeigen.iter().any(|a| a.id == *id) && !matches!(w, Wert::Zahl(z) if !z.is_finite())
        });
        i.stand = Some(stand);
        i.felder = aus.felder;
        i.meldungen_aufnehmen(aus.meldungen, jetzt);
        true
    }

    fn faden(&self, mut r: Rechner) {
        loop {
            if !self.arbeiten(&mut r, Instant::now()) {
                let i = self.innen();
                if i.auftrag.is_none() {
                    drop(self.wecker.wait(i).unwrap_or_else(PoisonError::into_inner));
                }
            }
        }
    }

    fn meldungen(&self, phase: &str, jetzt: Instant) -> Vec<Meldung> {
        let mut i = self.innen();
        i.phase = Some((jetzt, phase.to_string()));
        i.meldungen.drain(..).filter(|(t, _)| jetzt.duration_since(*t) < MELDUNG_HAELT).map(|(_, m)| m).collect()
    }
}

/// Name eines Aufzaehlungswerts wie im Flugprotokoll (`ini_a350`).
pub(crate) fn kennung<T: serde::Serialize>(t: &T) -> String {
    serde_json::to_value(t).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
}

/// `name` oder `teil.feld` aus dem Snapshot holen.
fn feld_nehmen(alle: &mut Map<String, Value>, name: &str) -> Option<Value> {
    match name.split_once('.') {
        None => alle.get(name).cloned(),
        Some((teil, feld)) => alle.get(teil)?.get(feld).cloned(),
    }
}

fn anzeigen_pruefen(a: Vec<Anzeige>) -> Vec<Anzeige> {
    let mut ids = BTreeSet::new();
    a.into_iter()
        .filter(|a| !a.id.is_empty() && a.id.len() <= 64 && ids.insert(a.id.clone()))
        .take(regelschicht::ANZEIGEN_MAX)
        .collect()
}

impl regelschicht::Regelwerk for &'static Regelwerk {
    fn schritt(&self, snap: &mut SimSnapshot, umfeld: Umfeld) -> Arc<Vec<Quelle>> {
        self.schritt_um(snap, umfeld, Instant::now())
    }
}

static REGELWERK: OnceLock<Regelwerk> = OnceLock::new();

/// Beim Start, sobald der Paketstand feststeht.
pub(crate) fn starten(paket: Option<&'static [u8]>, eingebaut: Option<&'static [u8]>) {
    if REGELWERK.get().is_some() {
        return;
    }
    let w = REGELWERK.get_or_init(Regelwerk::neu);
    let module = paket.map(|m| ("paket", m)).into_iter().chain(eingebaut.map(|m| ("eingebaut", m))).collect();
    let gestartet = std::thread::Builder::new().name("flugzeugregeln".into()).spawn(move || w.faden(Rechner::neu(module)));
    match gestartet {
        Ok(_) => {
            regelschicht::setzen(Box::new(w));
        }
        Err(e) => tracing::error!(error = %e, "Flugzeugregeln: Faden startet nicht"),
    }
}

/// Protokollzeilen der Regeln fuer den laufenden Flug abholen; nennt ihnen
/// zugleich die Flugphase.
pub(crate) fn meldungen_holen(phase: &str) -> Vec<Meldung> {
    REGELWERK.get().map(|w| w.meldungen(phase, Instant::now())).unwrap_or_default()
}

#[cfg(test)]
#[path = "tests_lib/regelwerk_tests.rs"]
mod tests;
