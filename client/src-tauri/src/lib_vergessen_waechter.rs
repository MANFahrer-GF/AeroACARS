// Vergessen-Wächter (Thomas 13.12.2026).
//
// Ein Pilot hat einen Flug gebucht, sitzt im Simulator, aber AeroACARS
// zeichnet nicht auf: Auto-Start aus, oder er greift nicht, weil die
// Triebwerke schon laufen. Das AeroACARS-Fenster liegt hinter dem Sim, der
// Hinweis darin sieht niemand. In der Luft laesst sich der Flug dann nicht
// mehr starten (`flight_start` lehnt mit `not_on_ground` ab).
//
// Der Waechter laeuft unabhaengig vom Auto-Start-Schalter und meldet sich
// ausserhalb des Fensters: Taskleiste blinkt (Windows) bzw. Dock-Symbol
// huepft (macOS), System-Mitteilung, kurze Tonfolge.
//   * Triebwerke an, am Boden, kein Flug, Buchung vorhanden → einmal.
//   * Rollen (> 5 kt, Position aendert sich wirklich) → sofort und dann
//     jede Minute, bis der Flug laeuft oder der Pilot „nicht aufzeichnen“
//     waehlt.
// Bewusst NICHT: das Fenster nach vorn holen. Das nimmt dem Sim den Fokus,
// im Vollbild wird MSFS dabei minimiert — beim Rollen gefaehrlich.

/// Ab dieser Geschwindigkeit rollt das Flugzeug (wie der Auto-Start).
const VERGESSEN_ROLLT_KT: f32 = 5.0;
/// Abstand der Wiederholung, solange das Flugzeug rollt.
const VERGESSEN_WIEDERHOLUNG_S: i64 = 60;
/// Wie oft der Waechter hinsieht.
const VERGESSEN_TAKT_S: u64 = 3;
/// Wie lange eine gelesene Buchungsliste gilt — nur abgefragt, solange das
/// Flugzeug wach ist, und dann hoechstens einmal je Minute.
const VERGESSEN_BIDS_GUELTIG_S: i64 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum VergessenStufe {
    /// Triebwerke laufen, das Flugzeug steht.
    Triebwerke,
    /// Das Flugzeug rollt.
    Rollt,
}

impl VergessenStufe {
    fn code(self) -> &'static str {
        match self {
            VergessenStufe::Triebwerke => "triebwerke",
            VergessenStufe::Rollt => "rollt",
        }
    }
}

/// Was der Waechter in einem Takt sieht.
#[derive(Debug, Clone, Copy, PartialEq)]
enum VergessenLage {
    /// Kein Simulator oder ein Flug laeuft: alles vergessen, auch „stumm“.
    Zuruecksetzen,
    /// Sim laedt, ist pausiert oder ein Start ist unterwegs: nichts tun.
    Warten,
    /// In der Luft: zu spaet, bis das Flugzeug wieder ruht schweigen.
    Luft,
    /// Am Boden, steht, Triebwerke aus: neuer Anfang.
    Ruhe,
    /// Am Boden und wach.
    Wach(VergessenStufe),
}

/// Ordnet einen Takt ein. Reine Funktion, damit sie pruefbar ist.
fn vergessen_lage(
    snap: Option<&SimSnapshot>,
    sim_verbunden: bool,
    flug_aktiv: bool,
    start_unterwegs: bool,
    sim_ruhig: bool,
) -> VergessenLage {
    // Ohne Verbindung haelt der Adapter womoeglich noch den letzten
    // Schnappschuss (Sim beendet, Triebwerke liefen) — der ist kein Flugzeug.
    if flug_aktiv || !sim_verbunden {
        return VergessenLage::Zuruecksetzen;
    }
    let Some(s) = snap else {
        return VergessenLage::Zuruecksetzen;
    };
    if start_unterwegs || s.paused || !sim_ruhig {
        return VergessenLage::Warten;
    }
    if !s.on_ground {
        return VergessenLage::Luft;
    }
    if s.groundspeed_kt > VERGESSEN_ROLLT_KT {
        VergessenLage::Wach(VergessenStufe::Rollt)
    } else if s.engines_running > 0 {
        VergessenLage::Wach(VergessenStufe::Triebwerke)
    } else {
        VergessenLage::Ruhe
    }
}

/// Merkt sich, was schon gemeldet ist, damit der Pilot nicht alle 3 s
/// angeblinkt wird.
#[derive(Debug, Default)]
struct VergessenWaechter {
    /// Hoechste bisher gemeldete Stufe seit der letzten Ruhe.
    gemeldet: Option<VergessenStufe>,
    letzte_meldung: Option<DateTime<Utc>>,
    /// Pilot hat „nicht aufzeichnen“ gewaehlt — gilt bis zur naechsten Ruhe.
    stumm: bool,
    /// Ohne Aufzeichnung abgehoben: bis zur naechsten Ruhe schweigen, auch
    /// beim Rollen nach der Landung (dort hilft ein Start nicht mehr).
    war_in_luft: bool,
    letzte_pos: Option<(f64, f64)>,
}

impl VergessenWaechter {
    fn zuruecksetzen(&mut self) {
        *self = VergessenWaechter::default();
    }

    /// Ein Takt. `hat_bid` nur bei `Wach` von Bedeutung. Liefert die Stufe,
    /// die jetzt gemeldet werden soll.
    fn takt(
        &mut self,
        lage: VergessenLage,
        hat_bid: bool,
        pos: Option<(f64, f64)>,
        jetzt: DateTime<Utc>,
    ) -> Option<VergessenStufe> {
        let vorige_pos = std::mem::replace(&mut self.letzte_pos, pos);
        match lage {
            VergessenLage::Zuruecksetzen | VergessenLage::Ruhe => {
                self.zuruecksetzen();
                self.letzte_pos = pos;
                None
            }
            VergessenLage::Warten => None,
            VergessenLage::Luft => {
                self.war_in_luft = true;
                None
            }
            VergessenLage::Wach(stufe) => {
                if self.stumm || self.war_in_luft || !hat_bid {
                    return None;
                }
                // Ein eingefrorener Schnappschuss darf nicht minuetlich weiter
                // melden: Rollen zaehlt nur, wenn sich die Position seit dem
                // vorigen Takt bewegt hat. Ohne vorigen Takt (Waechter wird erst
                // beim Rollen wach) gilt die gemeldete Geschwindigkeit.
                let bewegt = match (vorige_pos, pos) {
                    (Some(a), Some(b)) => (a.0 - b.0).abs() > 1e-7 || (a.1 - b.1).abs() > 1e-7,
                    _ => true,
                };
                let stufe = if stufe == VergessenStufe::Rollt && !bewegt {
                    VergessenStufe::Triebwerke
                } else {
                    stufe
                };
                let neu = self.gemeldet.is_none_or(|g| stufe > g);
                let wiederholen = stufe == VergessenStufe::Rollt
                    && self
                        .letzte_meldung
                        .is_some_and(|t| (jetzt - t).num_seconds() >= VERGESSEN_WIEDERHOLUNG_S);
                if neu || wiederholen {
                    self.gemeldet = Some(self.gemeldet.map_or(stufe, |g| g.max(stufe)));
                    self.letzte_meldung = Some(jetzt);
                    Some(stufe)
                } else {
                    None
                }
            }
        }
    }

    /// Steht gerade eine Warnung an (fuer die Leiste im Fenster)?
    fn anstehend(&self) -> Option<VergessenStufe> {
        if self.stumm || self.war_in_luft {
            None
        } else {
            self.gemeldet
        }
    }
}

/// Abflughafen naeher als das: Diese Buchung ist gemeint (wie der Auto-Start).
const VERGESSEN_AM_PLATZ_M: f64 = 5_000.0;

/// Name des Flugs fuer die Mitteilung, z. B. „GSG1234“: die eine Buchung,
/// bei mehreren die eine, deren Abflughafen hier liegt. Sonst `None`
/// (dann allgemeiner Text).
fn vergessen_flugname(bids: &[Bid], pos: Option<(f64, f64)>) -> Option<String> {
    let bid = match bids {
        [bid] => bid,
        _ => {
            let (lat, lon) = pos?;
            let mut am_platz = bids.iter().filter(|b| {
                b.flight.dpt_airport.as_ref().is_some_and(|a| match (a.lat, a.lon) {
                    (Some(alat), Some(alon)) => ::geo::distance_m(lat, lon, alat, alon) <= VERGESSEN_AM_PLATZ_M,
                    _ => false,
                })
            });
            let eine = am_platz.next()?;
            if am_platz.next().is_some() {
                return None;
            }
            eine
        }
    };
    let nummer = bid.flight.flight_number.trim();
    if nummer.is_empty() {
        return None;
    }
    let icao = bid.flight.airline.as_ref().map(|a| a.icao.trim()).unwrap_or("");
    if icao.is_empty() || nummer.to_ascii_uppercase().starts_with(&icao.to_ascii_uppercase()) {
        Some(nummer.to_string())
    } else {
        Some(format!("{icao}{nummer}"))
    }
}

/// Titel und Text der System-Mitteilung.
fn vergessen_mitteilung(stufe: VergessenStufe, flug: Option<&str>) -> (String, String) {
    let welcher = flug.map_or_else(|| "dein gebuchter Flug".to_string(), |f| format!("Flug {f}"));
    let text = match stufe {
        VergessenStufe::Triebwerke => format!(
            "Die Triebwerke laufen, aber {welcher} wird nicht aufgezeichnet. \
             Jetzt in AeroACARS „Flug starten“ drücken, solange du am Boden bist."
        ),
        VergessenStufe::Rollt => format!(
            "Du rollst, aber {welcher} wird nicht aufgezeichnet. Vor dem Abheben \
             in AeroACARS „Flug starten“ drücken, in der Luft geht es nicht mehr."
        ),
    };
    ("AeroACARS: Flug nicht gestartet".to_string(), text)
}

/// Tonfolge: drei aufsteigende Töne (G5, H5, D6), zweimal. Deutlich anders
/// als der Kabinen-Gong, damit niemand sie fuer eine Ansage haelt.
fn vergessen_tonfolge(rate: u32) -> Vec<f32> {
    let r = f64::from(rate);
    let ton_s = 0.16;
    let abstand_s = 0.2;
    let folge_s = 3.0 * abstand_s + 0.35;
    let gesamt_s = 2.0 * folge_s;
    let n = (gesamt_s * r) as usize;
    let toene = [784.0_f64, 987.77, 1174.66];
    let ein = |t: f64, f: f64| -> f64 {
        if !(0.0..ton_s).contains(&t) {
            return 0.0;
        }
        let huelle = if t < 0.01 { t / 0.01 } else { (-(t - 0.01) / 0.05).exp() };
        0.3 * huelle * (2.0 * std::f64::consts::PI * f * t).sin()
    };
    (0..n)
        .map(|j| {
            let t = j as f64 / r;
            let in_folge = t % folge_s;
            toene
                .iter()
                .enumerate()
                .map(|(i, f)| ein(in_folge - i as f64 * abstand_s, *f))
                .sum::<f64>() as f32
        })
        .collect()
}

/// Was die Leiste im Fenster zeigt. `None` = nichts anstehend.
#[derive(Debug, Clone, serde::Serialize)]
struct VergessenStatusDto {
    stufe: &'static str,
    flug: Option<String>,
}

static VERGESSEN_STATUS: std::sync::Mutex<Option<VergessenStatusDto>> = std::sync::Mutex::new(None);
/// „Nicht aufzeichnen“ gedrueckt; der Waechter holt es im naechsten Takt ab.
static VERGESSEN_STUMM_ANFRAGE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[tauri::command]
fn vergessen_waechter_status() -> Option<VergessenStatusDto> {
    VERGESSEN_STATUS.lock().expect("vergessen status").clone()
}

/// Pilot will diesen Flug nicht aufzeichnen: bis das Flugzeug wieder ruht,
/// keine Warnung mehr.
#[tauri::command]
fn vergessen_waechter_stumm() {
    VERGESSEN_STUMM_ANFRAGE.store(true, Ordering::SeqCst);
    *VERGESSEN_STATUS.lock().expect("vergessen status") = None;
}

fn vergessen_melden(app: &AppHandle, stufe: VergessenStufe, flug: Option<&str>) {
    let (titel, text) = vergessen_mitteilung(stufe, flug);
    let zeile = akt("activity.vergessen.titel", &[]);
    let zeile = match (stufe, flug) {
        (VergessenStufe::Triebwerke, Some(f)) => zeile.und("activity.vergessen.triebwerke", &[("flug", &f)]),
        (VergessenStufe::Triebwerke, None) => zeile.und("activity.vergessen.triebwerke_allgemein", &[]),
        (VergessenStufe::Rollt, Some(f)) => zeile.und("activity.vergessen.rollt", &[("flug", &f)]),
        (VergessenStufe::Rollt, None) => zeile.und("activity.vergessen.rollt_allgemein", &[]),
    };
    log_activity_handle_t(app, ActivityLevel::Info, zeile, titel.clone(), Some(text.clone()));
    // Taskleiste blinken (Windows: bis das Fenster den Fokus bekommt) bzw.
    // Dock-Symbol huepfen (macOS). Ohne Fokus-Diebstahl.
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.request_user_attention(Some(tauri::UserAttentionType::Critical));
    }
    {
        use tauri_plugin_notification::NotificationExt;
        let _ = app.notification().builder().title(&titel).body(&text).show();
    }
    // Ton ueber die Ausgabe der Kabinenansagen (Systemstandard-Geraet).
    let stand = kabinenansagen::ausgabe::stopp_stand();
    tauri::async_runtime::spawn_blocking(move || {
        let rate = kabinenansagen::ausgabe::CHIME_RATE;
        let proben = vergessen_tonfolge(rate);
        if let Err(e) = kabinenansagen::ausgabe::spielen(
            None,
            rate,
            &proben,
            stand,
            kabinenansagen::ausgabe::Klang::Klar,
        ) {
            tracing::info!(error = %e, "vergessen-waechter: Ton nicht abspielbar");
        }
    });
}

fn spawn_vergessen_waechter(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tracing::info!("vergessen-waechter started");
        let mut waechter = VergessenWaechter::default();
        let mut sim_ruhe = SimRuhe::default();
        let mut bids: Option<(DateTime<Utc>, Vec<Bid>)> = None;
        loop {
            tokio::time::sleep(Duration::from_secs(VERGESSEN_TAKT_S)).await;
            let state = app.state::<AppState>();
            if VERGESSEN_STUMM_ANFRAGE.swap(false, Ordering::SeqCst) {
                waechter.stumm = true;
            }
            let jetzt = Utc::now();
            let flug_aktiv = state.active_flight.lock().expect("active_flight lock").is_some();
            let start_unterwegs = state.flight_setup_in_progress.load(Ordering::SeqCst)
                || state.auto_start_laeuft_bid.lock().expect("auto_start_laeuft_bid lock").is_some();
            let sim_verbunden = sim_verbindung_und_fassung(&state, read_sim_config(&app).kind).0;
            let snap = if flug_aktiv || !sim_verbunden { None } else { current_snapshot(&app) };
            let sim_ruhig = match &snap {
                Some(s) => sim_ruhe.pruefen(s, jetzt).is_none(),
                None => {
                    sim_ruhe = SimRuhe::default();
                    false
                }
            };
            let lage = vergessen_lage(snap.as_ref(), sim_verbunden, flug_aktiv, start_unterwegs, sim_ruhig);
            if !matches!(lage, VergessenLage::Wach(_)) {
                bids = None;
            }
            // Buchungen nur abfragen, wenn das Flugzeug wach ist und eine
            // Warnung ueberhaupt in Frage kommt.
            let wach_und_offen = matches!(lage, VergessenLage::Wach(_)) && !waechter.stumm && !waechter.war_in_luft;
            if wach_und_offen
                && bids
                    .as_ref()
                    .is_none_or(|(t, _)| (jetzt - *t).num_seconds() >= VERGESSEN_BIDS_GUELTIG_S)
            {
                let client = state.client.lock().expect("client lock").clone();
                if let Some(client) = client {
                    // Auch ein Fehlschlag gilt eine Minute: ohne Netz nicht alle
                    // 3 s nachfragen. Ohne gelesene Buchung keine Warnung.
                    let liste = client.get_bids().await.unwrap_or_default();
                    bids = Some((jetzt, liste));
                }
            }
            let hat_bid = bids.as_ref().is_some_and(|(_, l)| !l.is_empty());
            let pos = snap.as_ref().map(|s| (s.lat, s.lon));
            let flug = bids.as_ref().and_then(|(_, l)| vergessen_flugname(l, pos));
            if let Some(stufe) = waechter.takt(lage, hat_bid, pos, jetzt) {
                // Zwischen Takt-Anfang und hier lag die Netzabfrage.
                if state.active_flight.lock().expect("active_flight lock").is_none() {
                    vergessen_melden(&app, stufe, flug.as_deref());
                }
            }
            *VERGESSEN_STATUS.lock().expect("vergessen status") = waechter
                .anstehend()
                .filter(|_| matches!(lage, VergessenLage::Wach(_)))
                .map(|s| VergessenStatusDto { stufe: s.code(), flug: flug.clone() });
        }
    });
}

#[cfg(test)]
#[path = "tests_lib/vergessen_waechter_tests.rs"]
mod vergessen_waechter_tests;
