//! Wächter für den Hauptfaden (Ereignisschleife der Oberfläche).
//!
//! v1.9.24, Anlass Adrian (04.10.2026): Das Fenster fror ein, während Funk,
//! Positionen und Heartbeats im Hintergrund weiterliefen. Im Diagnose-Log
//! stand davon NICHTS — die Ursache (Deadlock beim Sichern der Fensterlage)
//! ließ sich nur aus dem Fehlen einer Zeile erschließen. Damit der nächste
//! Hänger, gleich welcher Ursache, ohne Pilotenmeldung sichtbar ist:
//!
//! Ein Nebenfaden schickt jede Sekunde eine winzige Aufgabe an den
//! Hauptfaden (`run_on_main_thread`) und schaut, ob sie ausgeführt wurde.
//! Bleibt sie länger als [`SCHWELLE_MS`] liegen, steht das im Log und geht
//! an GlitchTip; kommt der Hauptfaden zurück, steht die Dauer im Log.
//!
//! Immer nur EINE Aufgabe unterwegs — ein hängender Hauptfaden sammelt
//! keine Warteschlange an. Schlief der Rechner (der Wächter selbst kam viel
//! zu spät dran), zählt die Pause nicht als Hänger.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Runtime};

/// Ab dem endgültigen Ende schweigt der Wächter: Tauris eigener Abbau darf
/// den Hauptfaden halten. Seit 3.1.2 räumt die App im Nebenfaden auf
/// (`beenden.rs`); während des Aufräumens bleibt der Hauptfaden frei und der
/// Wächter wach — ein Hänger dort wird jetzt gemeldet.
static BEENDEN: AtomicBool = AtomicBool::new(false);

/// Beim durchgelassenen `ExitRequested` und bei `RunEvent::Exit`. Die App
/// bricht ein Beenden nie ab.
pub(crate) fn beenden_beginnt() {
    BEENDEN.store(true, Ordering::Release);
}

/// Ab hier gilt der Hauptfaden als hängend. Großzügig: echte Arbeit auf dem
/// Hauptfaden dauert Millisekunden, ein Hänger dauert, bis der Pilot die
/// App abschießt.
pub(crate) const SCHWELLE_MS: u64 = 8_000;
const TAKT: Duration = Duration::from_secs(1);
/// Kam der Wächter um so viel später dran als geplant, hat der Rechner
/// geschlafen (oder stand still) — dann ist auch der Hauptfaden entschuldigt.
const VERSCHLAFEN_AB_MS: u64 = 5_000;

/// Welcher Befehl den Hauptfaden gerade beschäftigt. Synchrone Befehle laufen
/// dort bis zum Ende; `async`-Befehle geben ihn sofort zurück.
static BEFEHL: Mutex<Option<(String, Instant)>> = Mutex::new(None);

struct Spur;

impl Drop for Spur {
    fn drop(&mut self) {
        *BEFEHL.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

fn spur(befehl: &str) -> Spur {
    *BEFEHL.lock().unwrap_or_else(PoisonError::into_inner) = Some((befehl.to_string(), Instant::now()));
    Spur
}

/// Legt um die Befehlsverteilung die Spur für den Wächter. Bis 3.3.15 stand
/// in der Meldung nur DASS der Hauptfaden hing, nie woran (31.12.2026).
pub(crate) fn mit_spur<R: Runtime>(
    verteilen: impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static,
) -> impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static {
    move |aufruf| {
        let _spur = spur(aufruf.message.command());
        verteilen(aufruf)
    }
}

/// Text für Log und GlitchTip: Dauer, Befehl und wie eng der Rechner war.
/// `verspaetung_ms`: So viel kam der Wächter selbst seit dem Absenden zu spät;
/// viel heißt, der ganze Rechner stockte, nicht nur unser Fenster.
fn umstaende(seit_ms: u64, verspaetung_ms: u64, befehl: Option<(String, u64)>, cpu: f32, frei_mb: u64) -> String {
    let befehl = match befehl {
        Some((name, ms)) => format!("Befehl {name} seit {ms} ms"),
        None => "kein eigener Befehl".to_string(),
    };
    format!("seit {seit_ms} ms · {befehl} · Wächter {verspaetung_ms} ms zu spät · CPU {cpu:.0} % · {frei_mb} MB frei")
}

/// CPU-Last und freier Speicher, nur beim Hänger gemessen (dauert ~0,25 s).
fn rechnerlast() -> (f32, u64) {
    let mut sys = sysinfo::System::new();
    sys.refresh_cpu_usage();
    std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL + Duration::from_millis(50));
    sys.refresh_cpu_usage();
    sys.refresh_memory();
    (sys.global_cpu_usage(), sys.available_memory() / (1024 * 1024))
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Bericht {
    Haengt { seit_ms: u64 },
    WiederDa { nach_ms: u64 },
}

/// Reiner Zustand, ohne Uhr und ohne Tauri — testbar.
#[derive(Debug, Default)]
pub(crate) struct Waechter {
    gesendet_seq: u64,
    gesendet_ms: u64,
    gemeldet: bool,
}

impl Waechter {
    /// Ein Takt. `beantwortet_seq`: zuletzt vom Hauptfaden ausgeführte
    /// Aufgabe. `verschlafen`: der Takt selbst kam viel zu spät.
    /// Rückgabe: ggf. ein Bericht und ggf. die Nummer einer neu zu
    /// sendenden Aufgabe.
    pub(crate) fn takt(
        &mut self,
        jetzt_ms: u64,
        beantwortet_seq: u64,
        verschlafen: bool,
    ) -> (Option<Bericht>, Option<u64>) {
        let ausstehend = beantwortet_seq < self.gesendet_seq;
        if ausstehend {
            if verschlafen && !self.gemeldet {
                // Die Pause gehört dem Rechner, nicht dem Hauptfaden.
                self.gesendet_ms = jetzt_ms;
                return (None, None);
            }
            let seit = jetzt_ms.saturating_sub(self.gesendet_ms);
            if seit >= SCHWELLE_MS && !self.gemeldet {
                self.gemeldet = true;
                return (Some(Bericht::Haengt { seit_ms: seit }), None);
            }
            return (None, None);
        }
        let bericht = if self.gemeldet {
            self.gemeldet = false;
            Some(Bericht::WiederDa {
                nach_ms: jetzt_ms.saturating_sub(self.gesendet_ms),
            })
        } else {
            None
        };
        self.gesendet_seq += 1;
        self.gesendet_ms = jetzt_ms;
        (bericht, Some(self.gesendet_seq))
    }
}

/// Startet den Wächter-Faden. Einmal, im Setup.
pub(crate) fn starten<R: Runtime>(app: AppHandle<R>) {
    let beantwortet = Arc::new(AtomicU64::new(0));
    let gestartet = std::thread::Builder::new()
        .name("hauptfaden-waechter".into())
        .spawn(move || {
            let start = Instant::now();
            let mut w = Waechter::default();
            let mut letzter_takt = Instant::now();
            let mut verspaetung_ms = 0u64;
            loop {
                std::thread::sleep(TAKT);
                if BEENDEN.load(Ordering::Acquire) {
                    break;
                }
                let verspaetung = letzter_takt.elapsed().saturating_sub(TAKT);
                letzter_takt = Instant::now();
                let verschlafen = verspaetung.as_millis() as u64 >= VERSCHLAFEN_AB_MS;
                // Schlief der Rechner, beginnt auch diese Zählung neu (wie `takt`).
                verspaetung_ms = if verschlafen { 0 } else { verspaetung_ms + verspaetung.as_millis() as u64 };
                let jetzt_ms = start.elapsed().as_millis() as u64;
                let (bericht, senden) =
                    w.takt(jetzt_ms, beantwortet.load(Ordering::Acquire), verschlafen);
                match bericht {
                    Some(Bericht::Haengt { seit_ms }) => {
                        // Befehl zuerst lesen: Die Lastmessung dauert.
                        let befehl = BEFEHL
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .as_ref()
                            .map(|(name, ab)| (name.clone(), ab.elapsed().as_millis() as u64));
                        let (cpu, frei_mb) = rechnerlast();
                        let umstaende = umstaende(seit_ms, verspaetung_ms, befehl, cpu, frei_mb);
                        tracing::warn!(
                            seit_ms,
                            umstaende = %umstaende,
                            "Hauptfaden reagiert nicht — Oberfläche eingefroren"
                        );
                        crate::sentry_init::capture_activity(
                            "Hauptfaden reagiert nicht (Oberfläche eingefroren)",
                            Some(&umstaende),
                            sentry::Level::Warning,
                        );
                    }
                    Some(Bericht::WiederDa { nach_ms }) => {
                        tracing::warn!(nach_ms, "Hauptfaden reagiert wieder");
                    }
                    None => {}
                }
                if let Some(seq) = senden {
                    verspaetung_ms = 0;
                    let antwort = beantwortet.clone();
                    if app
                        .run_on_main_thread(move || antwort.store(seq, Ordering::Release))
                        .is_err()
                    {
                        // Ereignisschleife beendet: App geht zu.
                        break;
                    }
                }
            }
        });
    if let Err(e) = gestartet {
        tracing::warn!(error = %e, "Hauptfaden-Wächter ließ sich nicht starten");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gesunder_hauptfaden_bleibt_still() {
        let mut w = Waechter::default();
        let mut beantwortet = 0;
        for t in 1..=60u64 {
            let (b, s) = w.takt(t * 1000, beantwortet, false);
            assert_eq!(b, None, "Takt {t}");
            beantwortet = s.expect("jeden Takt eine neue Aufgabe");
        }
    }

    #[test]
    fn haenger_wird_einmal_gemeldet_und_die_erholung_mit_dauer() {
        let mut w = Waechter::default();
        let (_, s) = w.takt(1_000, 0, false);
        assert_eq!(s, Some(1));
        // Aufgabe 1 wird nie ausgeführt.
        for t in 2..=8u64 {
            assert_eq!(
                w.takt(t * 1000, 0, false),
                (None, None),
                "vor der Schwelle, Takt {t}"
            );
        }
        assert_eq!(
            w.takt(9_000, 0, false),
            (Some(Bericht::Haengt { seit_ms: 8_000 }), None)
        );
        // Weiter hängend: keine zweite Meldung, keine neue Aufgabe (keine Warteschlange).
        for t in 10..=30u64 {
            assert_eq!(w.takt(t * 1000, 0, false), (None, None));
        }
        // Hauptfaden kommt zurück.
        assert_eq!(
            w.takt(31_000, 1, false),
            (Some(Bericht::WiederDa { nach_ms: 30_000 }), Some(2))
        );
    }

    #[test]
    fn rechnerschlaf_ist_kein_haenger() {
        let mut w = Waechter::default();
        w.takt(1_000, 0, false);
        // Rechner schlief 1 h; der Wächter kommt spät dran, Aufgabe 1 noch offen.
        assert_eq!(w.takt(3_601_000, 0, true), (None, None));
        // Danach normal beantwortet: nichts zu melden.
        assert_eq!(w.takt(3_602_000, 1, false), (None, Some(2)));
    }

    #[test]
    fn haenger_nach_dem_schlaf_wird_ab_dem_aufwachen_gezaehlt() {
        let mut w = Waechter::default();
        w.takt(1_000, 0, false);
        w.takt(3_601_000, 0, true);
        assert_eq!(w.takt(3_608_000, 0, false), (None, None));
        assert_eq!(
            w.takt(3_609_000, 0, false),
            (Some(Bericht::Haengt { seit_ms: 8_000 }), None)
        );
    }

    #[test]
    fn meldung_nennt_befehl_und_rechnerlast() {
        assert_eq!(
            umstaende(8_598, 598, Some(("vatsim_status".into(), 8_500)), 97.4, 812),
            "seit 8598 ms · Befehl vatsim_status seit 8500 ms · Wächter 598 ms zu spät · CPU 97 % · 812 MB frei"
        );
        assert!(umstaende(8_000, 0, None, 5.0, 9_000).contains("kein eigener Befehl"));
    }

    #[test]
    fn spur_steht_nur_waehrend_des_befehls() {
        let name = || BEFEHL.lock().unwrap().as_ref().map(|(n, _)| n.clone());
        {
            let _spur = spur("probe");
            assert_eq!(name().as_deref(), Some("probe"));
        }
        assert_eq!(name(), None);
    }

    /// Diese Befehle dürfen auf dem Hauptfaden laufen: kurze Setter, deren
    /// Reihenfolge zählt, und reine Speicherzugriffe. Alles, was auf die
    /// Flugdaten-Sperre wartet, Dateien liest oder Programme sucht, gehört
    /// nach `#[tauri::command(async)]` — sonst steht das Fenster, sobald der
    /// Rechner eng wird (23.11., 14.12. und 31.12.2026).
    const AUF_DEM_HAUPTFADEN: &[&str] = &[
        "app_info",
        "auto_start_get_enabled",
        "auto_start_set_enabled",
        "bordbuch_einstellungen_holen",
        "bordbuch_einstellungen_setzen",
        "error_reporting_set_consent",
        "flight_logs_auto_purge_set",
        "hoppie_get_settings",
        "hoppie_list_elements",
        "huelle_einstellungen",
        "kabinen_boarding_musik",
        "kabinen_einstellungen_lesen",
        "kabinen_einstellungen_setzen",
        "kabinen_fenster",
        "kabinen_lautstaerke",
        "kabinen_musik_lautstaerke",
        "kabinen_musik_probe_stopp",
        "kabinen_stumm",
        "kabinen_ton_stoppen",
        "netz_messung",
        "panel_server_set_enabled",
        "set_auto_file_enabled",
        "set_minimize_to_tray",
        "set_simbrief_settings",
        "shell_auftraege",
        "shell_auftrag_beantworten",
        "telemetrie_halten",
        "telemetrie_start",
        "telemetrie_stop",
        "ui_state_seed",
        "ui_state_set",
        "vatsim_auto_wetter_setzen",
        "vatsim_autostart_setzen",
        "vatsim_geteilt_setzen",
        "vatsim_selcal_quittieren",
        "vergessen_waechter_status",
        "vergessen_waechter_stumm",
        "vermessung_schritt_neu",
        "xplane_band_set_enabled",
    ];

    #[test]
    fn neue_befehle_laufen_nicht_auf_dem_hauptfaden() {
        let mut gefunden = Vec::new();
        let mut ordner = vec![std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/src"))];
        while let Some(o) = ordner.pop() {
            for e in std::fs::read_dir(o).unwrap().flatten() {
                let pfad = e.path();
                if pfad.is_dir() {
                    ordner.push(pfad);
                } else if pfad.extension().is_some_and(|x| x == "rs") {
                    let text = std::fs::read_to_string(&pfad).unwrap();
                    let zeilen: Vec<&str> = text.lines().map(str::trim).collect();
                    for (i, _) in zeilen.iter().enumerate().filter(|(_, z)| **z == "#[tauri::command]") {
                        let kopf = zeilen[i + 1..].iter().find(|z| z.contains("fn ")).expect("Befehl ohne fn");
                        if !kopf.contains("async fn ") {
                            let ab = zeilen[i..].iter().take_while(|z| **z != "#[cfg(test)]");
                            let koerper: Vec<&str> = text.lines().skip(i).take(ab.count()).take_while(|z| *z != "}").collect();
                            for verboten in ["active_flight", "aktiver_flug(", "stats.lock("] {
                                assert!(!koerper.iter().any(|z| z.contains(verboten)), "{kopf} greift auf dem Hauptfaden auf {verboten} zu");
                            }
                            let name = kopf.split("fn ").nth(1).unwrap().split(['(', '<']).next().unwrap();
                            gefunden.push(name.to_string());
                        }
                    }
                }
            }
        }
        assert!(gefunden.len() > 20, "Suche findet nichts mehr — Test anpassen");
        let neu: Vec<_> = gefunden.iter().filter(|n| !AUF_DEM_HAUPTFADEN.contains(&n.as_str())).collect();
        assert!(neu.is_empty(), "laufen auf dem Hauptfaden, bitte #[tauri::command(async)]: {neu:?}");
    }

    /// 14.12.2026: `flight_status` suchte den Platz unter der Flugdaten-Sperre
    /// (19 s). Die Suche steht jetzt zwischen zwei kurzen Sperren.
    #[test]
    fn flight_status_sucht_den_platz_ohne_sperre() {
        let quelle = include_str!("lib_flug_info_befehle.rs");
        let ab = quelle.find("fn flight_status(").expect("flight_status umbenannt — Test anpassen");
        let koerper = &quelle[ab..ab + quelle[ab..].find("\n}\n").expect("Ende")];
        let suche = koerper.find("arrival::locate(").expect("Suche verschoben — Test anpassen");
        for zeile in koerper[..suche].lines().filter(|z| z.contains(".lock()")) {
            assert!(
                zeile.contains(".planned_arr_ref_pos;") || zeile.contains(".map(Arc::clone)"),
                "Sperre bleibt über die Suche gehalten: {zeile}"
            );
        }
    }
}
