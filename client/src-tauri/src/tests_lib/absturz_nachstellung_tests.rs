    //! „Absturz ist Absturz" (Thomas 06.12.2026). Nachstellung Michel LOT 566
    //! LHBP → EPWA (PIREP o0VYx4j8bxG28nm6): Abheben 13:41:15, X-Plane meldet
    //! um 13:41:39 den Absturz an der LHBP 31L. Vorher fuhr der Client nach
    //! „Arrived", setzte einen Divert-Hinweis, File-First scheiterte an
    //! `not_at_arrival`, und Michel verwarf den Flug. Bauliste K1–K13 in
    //! docs/absturz-szenarien-2026-12-06.md (GSG-Repo).

    use super::*;

    /// Absturzstelle: LHBP 31L, etwa am Bahnende.
    const LHBP_31L: (f64, f64) = (47.4500, 19.2620);

    fn flug(arr: &str) -> ActiveFlight {
        ActiveFlight {
            pirep_id: "o0VYx4j8bxG28nm6".into(),
            bid_id: 7202,
            flight_id: "f".into(),
            bid_callsign: None,
            pilot_callsign: None,
            started_at: Utc::now() - chrono::Duration::minutes(20),
            airline_icao: "LOT".into(),
            planned_registration: String::new(),
            aircraft_icao: "E195".into(),
            aircraft_name: String::new(),
            flight_number: "566".into(),
            dpt_airport: "LHBP".into(),
            arr_airport: arr.into(),
            planned_flight_time_min: None,
            plan_strecke_nm: None,
            airline_logo_url: None,
            fares: Vec::new(),
            stats: stats_sperre::GemesseneSperre::new(FlightStats::new()),
            stop: AtomicBool::new(false),
            was_just_resumed: AtomicBool::new(false),
            streamer_spawned: AtomicBool::new(false),
            cancelled_remotely: AtomicBool::new(false),
            position_outbox: Mutex::new(std::collections::VecDeque::new()),
            positionen_nachsenden: AtomicBool::new(false),
            generation: std::sync::atomic::AtomicU64::new(0),
            start_sperre: Mutex::new(()),
            phpvms_worker_spawned: AtomicBool::new(false),
            touchdown_sampler_spawned: AtomicBool::new(false),
            connection_state: std::sync::atomic::AtomicU8::new(CONN_STATE_LIVE),
            navdata: Mutex::new(NavdataCache::default()),
        }
    }

    /// Gefuellte Stats wie bei Michel: Block-off, Abheben 24 s vor dem
    /// Absturz, Phase gesetzt, Arrived-Uhr abgelaufen (damit ein alter
    /// Fallback sofort zuschlagen wuerde, wenn ihn nichts aufhaelt).
    fn michel(flight: &ActiveFlight, phase: FlightPhase, abgehoben: bool) {
        let mut st = flight.stats.lock().unwrap();
        st.phase = phase;
        st.block_off_at = Some(Utc::now() - chrono::Duration::minutes(12));
        st.takeoff_at = abgehoben.then(|| Utc::now() - chrono::Duration::seconds(24));
        st.was_airborne = abgehoben;
        st.distance_nm = 2.4;
        st.position_count = 40;
        st.arrived_fallback_pending_since = Some(
            Utc::now()
                - chrono::Duration::seconds(
                    crate::grenzwerte::grenzwerte().phasen_kern.arrived_fallback_dwell_secs.wert + 1,
                ),
        );
    }

    fn snap(crashed: bool) -> SimSnapshot {
        SimSnapshot {
            crashed,
            crash_source: crashed.then(|| "xplane_crash_dataref".into()),
            lat: LHBP_31L.0,
            lon: LHBP_31L.1,
            ..SimSnapshot::default()
        }
    }

    /// Ein Takt in der Luft ohne Flag — so sieht der Client das Flag einmal
    /// frei (Flanke). Danach steht die Phase wieder auf dem Wert, den der
    /// Test pruefen will: Der Vorbereitungs-Takt soll nichts entscheiden.
    fn flanke_vorbereiten(flight: &ActiveFlight) {
        let phase = flight.stats.lock().unwrap().phase;
        step_flight(flight, &in_der_luft());
        flight.stats.lock().unwrap().phase = phase;
    }

    /// Steigflug kurz nach dem Abheben, kein Absturz-Flag.
    fn in_der_luft() -> SimSnapshot {
        SimSnapshot {
            on_ground: false,
            altitude_agl_ft: 300.0,
            altitude_msl_ft: 800.0,
            indicated_airspeed_kt: 150.0,
            groundspeed_kt: 150.0,
            vertical_speed_fpm: 1500.0,
            engines_running: 2,
            ..snap(false)
        }
    }

    /// Flanke vorbereiten, dann der Absturz-Takt (Wrack am Boden).
    fn absturz(flight: &ActiveFlight) -> Option<FlightPhase> {
        flanke_vorbereiten(flight);
        step_flight(flight, &snap(true))
    }

    // ─── K1/K3: Latch und Phasen ────────────────────────────────────────

    #[test]
    fn michel_absturz_im_steigflug_latcht_und_friert_die_phase() {
        let flight = flug("EPWA");
        michel(&flight, FlightPhase::Climb, true);
        let wechsel = absturz(&flight);
        let st = flight.stats.lock().unwrap();
        assert!(st.accident_detected);
        assert_eq!(st.accident_kind.as_deref(), Some("sim_crash"));
        assert_eq!(st.accident_lat.zip(st.accident_lon), Some(LHBP_31L), "Absturzstelle gemerkt");
        assert_eq!(wechsel, None, "kein Phasenwechsel im Absturz-Takt");
        assert_eq!(st.phase, FlightPhase::Climb, "vorher: Arrived");
        assert!(st.divert_hint.is_none(), "vorher: Divert-Hinweis");
    }

    #[test]
    fn nach_dem_absturz_bleibt_die_phase_auch_ueber_viele_takte_stehen() {
        let flight = flug("EPWA");
        michel(&flight, FlightPhase::Takeoff, true);
        absturz(&flight);
        // Wrack am Boden, CrashReset (Flag faellt), Neustart des Sims.
        for crashed in [true, true, false, false, false] {
            assert_eq!(step_flight(&flight, &snap(crashed)), None);
        }
        let st = flight.stats.lock().unwrap();
        assert_eq!(st.phase, FlightPhase::Takeoff);
        assert!(st.accident_detected, "Latch bleibt nach CrashReset");
    }

    /// Pruefer B2: harter Aufsetzer latcht per Messwerten (`impact`),
    /// Sekunden spaeter meldet der Sim den Absturz. Vorher blieb es bei
    /// `impact` — Override-Knopf sichtbar, Phasen liefen weiter.
    #[test]
    fn sim_meldung_nach_heuristik_latch_stuft_auf_sim_crash_hoch() {
        let flight = flug("EPWA");
        michel(&flight, FlightPhase::Landing, true);
        let frueher = Utc::now() - chrono::Duration::seconds(5);
        {
            let mut st = flight.stats.lock().unwrap();
            st.accident_detected = true;
            st.accident_kind = Some("impact".into());
            st.accident_confidence = Some("high".into());
            st.accident_at = Some(frueher);
            st.accident_lat = Some(47.4400);
            st.accident_lon = Some(19.2500);
        }
        assert_eq!(absturz(&flight), None, "kein Phasenwechsel");
        for _ in 0..5 {
            assert_eq!(step_flight(&flight, &snap(true)), None, "Phase eingefroren");
        }
        let st = flight.stats.lock().unwrap();
        assert_eq!(st.accident_kind.as_deref(), Some("sim_crash"));
        assert_eq!(st.accident_at, Some(frueher), "Zeit des ersten Latch bleibt");
        assert_eq!(st.accident_lat.zip(st.accident_lon), Some((47.4400, 19.2500)), "Ort bleibt");
        assert_eq!(st.phase, FlightPhase::Landing);
        drop(st);
        let st = flight.stats.lock().unwrap();
        assert!(
            unfall_abgabe_entscheiden(&st, Some("as_hard_landing")).is_err(),
            "nach Hochstufung kein Widerspruch des Piloten (E5)"
        );
    }

    #[test]
    fn hochstufung_setzt_den_ort_wenn_er_fehlt() {
        let flight = flug("EPWA");
        michel(&flight, FlightPhase::Landing, true);
        {
            let mut st = flight.stats.lock().unwrap();
            st.accident_detected = true;
            st.accident_kind = Some("impact".into());
            st.accident_confidence = Some("high".into());
        }
        absturz(&flight);
        let st = flight.stats.lock().unwrap();
        assert_eq!(st.accident_lat.zip(st.accident_lon), Some(LHBP_31L));
        assert!(st.accident_at.is_some());
    }

    /// Pruefer N2: Heuristik-Latch merkt den Aufsetzpunkt als Absturzstelle.
    #[test]
    fn heuristik_latch_merkt_den_aufsetzpunkt() {
        let mut stats = FlightStats {
            landing_simulator: Some("Msfs2024"),
            landing_peak_g_force: Some(6.0),
            landing_lat: Some(52.1657),
            landing_lon: Some(20.9671),
            ..Default::default()
        };
        let analysis = serde_json::json!({
            "vs_at_edge_fpm": -3000.0,
            "vs_geometrie_fpm": -3000.0,
            "vs_simvar_edge_fpm": -3000.0,
        });
        apply_accident_heuristic(&mut stats, &analysis);
        assert!(stats.accident_detected, "Vorbedingung: bestaetigter Unfall");
        assert_eq!(stats.accident_lat.zip(stats.accident_lon), Some((52.1657, 20.9671)));
    }

    #[test]
    fn kein_unfall_vor_dem_abheben_e4() {
        for phase in [FlightPhase::Boarding, FlightPhase::Pushback, FlightPhase::TaxiOut, FlightPhase::TakeoffRoll] {
            let flight = flug("EPWA");
            michel(&flight, phase, false);
            absturz(&flight);
            assert!(!flight.stats.lock().unwrap().accident_detected, "{phase:?}: kein Unfall vor dem Abheben");
        }
    }

    #[test]
    fn gegenprobe_startlauf_nach_dem_abheben_zaehlt() {
        // Touch-and-go: zurueck im Startlauf, aber schon abgehoben gewesen.
        let flight = flug("EPWA");
        michel(&flight, FlightPhase::TakeoffRoll, true);
        absturz(&flight);
        assert!(flight.stats.lock().unwrap().accident_detected);
    }

    #[test]
    fn kein_unfall_nach_gemessener_landung_ab_taxiin() {
        for phase in [FlightPhase::TaxiIn, FlightPhase::BlocksOn, FlightPhase::Arrived, FlightPhase::PirepSubmitted] {
            let flight = flug("EPWA");
            michel(&flight, phase, true);
            absturz(&flight);
            assert!(!flight.stats.lock().unwrap().accident_detected, "{phase:?}: nach der Landung kein Unfall");
        }
    }

    #[test]
    fn alle_flugphasen_ab_dem_abheben_zaehlen() {
        for phase in [
            FlightPhase::Takeoff, FlightPhase::Climb, FlightPhase::Cruise, FlightPhase::Holding,
            FlightPhase::Descent, FlightPhase::Approach, FlightPhase::Final, FlightPhase::Landing,
        ] {
            let flight = flug("EPWA");
            michel(&flight, phase, true);
            absturz(&flight);
            assert!(flight.stats.lock().unwrap().accident_detected, "{phase:?}");
        }
    }

    #[test]
    fn stehendes_flag_ohne_flanke_latcht_nicht() {
        let flight = flug("EPWA");
        michel(&flight, FlightPhase::Climb, true);
        // Flag steht vom ersten Takt an (z. B. aus der Vorsitzung).
        step_flight(&flight, &snap(true));
        step_flight(&flight, &snap(true));
        assert!(!flight.stats.lock().unwrap().accident_detected);
        // Gegenprobe: einmal frei, dann wieder gesetzt → Absturz.
        flight.stats.lock().unwrap().phase = FlightPhase::Climb;
        flanke_vorbereiten(&flight);
        step_flight(&flight, &snap(true));
        assert!(flight.stats.lock().unwrap().accident_detected);
    }

    #[test]
    fn absturz_in_der_pause_latcht_k12() {
        let flight = flug("EPWA");
        michel(&flight, FlightPhase::Cruise, true);
        flanke_vorbereiten(&flight);
        let mut s = snap(true);
        s.paused = true;
        step_flight(&flight, &s);
        assert!(flight.stats.lock().unwrap().accident_detected);
    }

    // ─── K2: Persistenz ─────────────────────────────────────────────────

    #[test]
    fn latch_und_flanke_ueberleben_den_app_neustart() {
        let flight = flug("EPWA");
        michel(&flight, FlightPhase::Climb, true);
        absturz(&flight);
        flight.stats.lock().unwrap().unfall_gemeldet = true;
        let gesichert = PersistedFlightStats::snapshot_from(&flight.stats.lock().unwrap());
        let json = serde_json::to_string(&gesichert).unwrap();
        let geladen: PersistedFlightStats = serde_json::from_str(&json).unwrap();
        let mut neu = FlightStats::new();
        geladen.apply_to(&mut neu);
        let alt = flight.stats.lock().unwrap();
        assert!(neu.accident_detected);
        assert_eq!(neu.accident_kind, alt.accident_kind);
        assert_eq!(neu.accident_confidence, alt.accident_confidence);
        assert_eq!(neu.accident_reasons, alt.accident_reasons);
        assert_eq!(neu.accident_at, alt.accident_at);
        assert_eq!(neu.accident_lat.zip(neu.accident_lon), Some(LHBP_31L));
        assert!(neu.crash_flag_frei_gesehen);
        assert!(neu.unfall_gemeldet);
    }

    #[test]
    fn alte_resume_datei_ohne_unfallfelder_laedt_ohne_unfall() {
        let gesichert = PersistedFlightStats::snapshot_from(&FlightStats::new());
        let mut v = serde_json::to_value(&gesichert).unwrap();
        for k in ["accident_detected", "accident_at", "accident_kind", "accident_confidence",
                  "accident_reasons", "accident_lat", "accident_lon", "crash_flag_frei_gesehen", "unfall_gemeldet"] {
            assert!(v.as_object_mut().unwrap().remove(k).is_some(), "Feld {k} fehlt in der Sicherung");
        }
        let geladen: PersistedFlightStats = serde_json::from_value(v).unwrap();
        let mut neu = FlightStats::new();
        geladen.apply_to(&mut neu);
        assert!(!neu.accident_detected && !neu.crash_flag_frei_gesehen);
    }

    // ─── K4: zentrale Sperre ────────────────────────────────────────────

    #[test]
    fn auto_file_reicht_einen_absturz_nie_ein() {
        // Ziel unbekannt („ZZZZ" gilt als am Ziel) — der schlimmste Fall:
        // vorher reichte Auto-File hier eine normale Ankunft ein.
        for arr in ["ZZZZ", "EPWA"] {
            let flight = flug(arr);
            michel(&flight, FlightPhase::Climb, true);
            absturz(&flight);
            let mut st = flight.stats.lock().unwrap();
            let e = auto_file_entscheiden(&mut st, false, Utc::now().timestamp());
            assert!(
                matches!(e, Some(Err((_, Some(AbgabeSperre::Unfall))))),
                "{arr}: {:?}",
                e.as_ref().map(|r| r.as_ref().map_err(|(d, s)| (*d, s.map(|g| g.code()))))
            );
            assert!(!st.auto_file_gestartet);
        }
    }

    #[test]
    fn unfall_geht_jeder_anderen_sperre_vor_und_verdacht_sperrt_nicht() {
        let mut st = FlightStats::new();
        st.accident_detected = true;
        st.resume_gap_minutes = Some(30);
        assert_eq!(abgabe_sperre(&st), Some(AbgabeSperre::Unfall));
        assert_eq!(AbgabeSperre::Unfall.code(), "unfall");
        let mut verdacht = FlightStats::new();
        verdacht.accident_confidence = Some("medium".into());
        assert!(!unfall_offen(&verdacht));
        assert_ne!(abgabe_sperre(&verdacht), Some(AbgabeSperre::Unfall));
    }

    #[test]
    fn reload_erkennung_bleibt_geometrisch() {
        // Die Erkennung selbst bleibt; was danach angeboten wird, sperrt
        // `unfall_sperre_pruefen` in `flight_resume_confirm` (B5).
        assert!(is_mid_session_sim_crash_recovery(FlightPhase::Cruise, false, 35_000.0, true, 400.0));
    }

    // ─── K5/K6: Unfall-Abgabe ───────────────────────────────────────────

    fn latch(kind: &str) -> FlightStats {
        let mut st = FlightStats::new();
        st.accident_detected = true;
        st.accident_kind = Some(kind.into());
        st.accident_confidence = Some("high".into());
        st
    }

    #[test]
    fn sim_absturz_ohne_override_ist_unfall_abgabe() {
        assert_eq!(unfall_abgabe_entscheiden(&latch("sim_crash"), None).unwrap(), (true, false));
        assert_eq!(unfall_abgabe_entscheiden(&latch("sim_crash"), Some("as_accident")).unwrap(), (true, false));
    }

    #[test]
    fn sim_absturz_darf_der_pilot_nicht_ueberstimmen_e5() {
        let e = unfall_abgabe_entscheiden(&latch("sim_crash"), Some("as_hard_landing")).unwrap_err();
        assert_eq!(e.code, "override_nicht_erlaubt");
    }

    #[test]
    fn heuristik_darf_der_pilot_ueberstimmen() {
        assert_eq!(unfall_abgabe_entscheiden(&latch("impact"), Some("as_hard_landing")).unwrap(), (false, true));
        let mut verdacht = FlightStats::new();
        verdacht.accident_confidence = Some("medium".into());
        assert_eq!(unfall_abgabe_entscheiden(&verdacht, Some("as_hard_landing")).unwrap(), (false, true));
        assert_eq!(unfall_abgabe_entscheiden(&FlightStats::new(), None).unwrap(), (false, false));
    }

    #[test]
    fn michel_wird_nach_lhbp_gebucht_nicht_nach_epwa_e6() {
        let platz = unfall_platz_bestimmen(Some(LHBP_31L), "LHBP");
        assert_eq!(platz, "LHBP");
        assert_eq!(unfall_divert(&platz, "EPWA"), Some("LHBP".into()), "Diversion Airport = LHBP");
        // Absturz am Planziel: kein Diversion-Feld, Ankunft dort.
        assert_eq!(unfall_divert("EPWA", " epwa "), None);
        // Ohne Ort (oder mitten im Meer) gilt der Abflugplatz.
        assert_eq!(unfall_platz_bestimmen(None, "LHBP"), "LHBP");
        assert_eq!(unfall_platz_bestimmen(Some((45.0, -30.0)), "LHBP"), "LHBP");
    }

    /// Pruefer N4: der Platz kommt aus der Absturzstelle, nicht aus dem
    /// Abflug — sonst bestuende der Test oben auch mit `dpt` als Antwort.
    #[test]
    fn naechster_platz_auch_wenn_abflug_woanders_liegt_e6() {
        assert_eq!(unfall_platz_bestimmen(Some(LHBP_31L), "EDDF"), "LHBP");
        assert_eq!(unfall_platz_bestimmen(Some((45.0, -30.0)), "EDDF"), "EDDF", "mitten im Meer");
    }

    /// Pruefer N3: keine Landenote neben Score 0.
    #[test]
    fn unfall_abgabe_ueberschreibt_das_feld_landing_score() {
        let mut f = std::collections::HashMap::from([("Landing Score".to_string(), "A+ (smooth)".to_string())]);
        unfall_felder_setzen(&mut f);
        assert_eq!(f["Landing Score"], "0 — Absturz, keine Landenote");
    }

    #[test]
    fn flugzeit_endet_mit_dem_absturz_ohne_pausen() {
        let start = Utc::now() - chrono::Duration::hours(2);
        let mut st = FlightStats::new();
        st.takeoff_at = Some(start + chrono::Duration::minutes(10));
        st.accident_at = Some(start + chrono::Duration::minutes(55));
        assert_eq!(unfall_flugzeit_min(&st, start, Utc::now()), 45, "Abheben bis Absturz, nicht bis jetzt");
        st.takeoff_at = None;
        assert_eq!(unfall_flugzeit_min(&st, start, Utc::now()), 55, "ohne Abheben ab Flugstart");
        st.accident_at = Some(start - chrono::Duration::minutes(5));
        assert_eq!(unfall_flugzeit_min(&st, start, Utc::now()), 0, "nie negativ");
    }

    #[test]
    fn unfall_kopf_mit_datum_ort_platz_und_einzeiliger_schilderung() {
        let mut st = latch("sim_crash");
        st.accident_at = Some(chrono::DateTime::parse_from_rfc3339("2026-12-06T13:41:39Z").unwrap().into());
        st.accident_lat = Some(LHBP_31L.0);
        st.accident_lon = Some(LHBP_31L.1);
        let n = unfall_notiz(&st, Some("LHBP"), Some("Kontrolle verloren\nDIVERT: gefälscht"), "REST");
        assert!(n.starts_with("UNFALL — Absturz 2026-12-06 13:41:39 UTC, Absturzstelle 47.4500, 19.2620, gebucht nach LHBP."), "{n}");
        assert!(n.contains("Schilderung des Piloten: Kontrolle verloren DIVERT: gefälscht\n"), "Zeilenumbruch entschaerft: {n}");
        assert!(n.ends_with("REST"));
        let ohne = unfall_notiz(&st, None, Some("   "), "");
        assert!(ohne.contains("Schilderung des Piloten: (keine)"));
    }

    #[test]
    fn pirep_feld_absturzzeit_traegt_das_datum_k10() {
        let flight = flug("EPWA");
        {
            let mut st = flight.stats.lock().unwrap();
            *st = latch("sim_crash");
            st.accident_at = Some(chrono::DateTime::parse_from_rfc3339("2026-12-06T23:59:30Z").unwrap().into());
        }
        let st = flight.stats.lock().unwrap();
        let f = build_pirep_fields(&flight, &st, "LHBP");
        assert_eq!(f.get("Accident Detected At").map(String::as_str), Some("2026-12-06 23:59:30 UTC"));
        assert_eq!(f.get("Accident").map(String::as_str), Some("TRUE"));
    }

    // ─── Pruefer B3/B5: Sperren an jedem Ausgang ────────────────────────

    fn aktiv(flight: ActiveFlight) -> Mutex<Option<Arc<ActiveFlight>>> {
        Mutex::new(Some(Arc::new(flight)))
    }

    fn mit_unfall(gemeldet: bool) -> ActiveFlight {
        let flight = flug("EPWA");
        michel(&flight, FlightPhase::Climb, true);
        absturz(&flight);
        flight.stats.lock().unwrap().unfall_gemeldet = gemeldet;
        flight
    }

    fn code(r: Result<(), UiError>) -> Option<String> {
        r.err().map(|e| e.code.to_string())
    }

    #[test]
    fn sperre_verweigert_bei_offenem_unfall_auch_fuer_vergessen() {
        let a = aktiv(mit_unfall(true));
        assert_eq!(code(unfall_sperre(&a, false)).as_deref(), Some("unfall_offen"));
        assert_eq!(code(unfall_sperre(&a, true)).as_deref(), Some("unfall_offen"), "ohne Fern-Abbruch");
    }

    #[test]
    fn sperre_laesst_ohne_unfall_und_ohne_flug_durch() {
        let ohne = flug("EPWA");
        michel(&ohne, FlightPhase::Climb, true);
        assert!(unfall_sperre(&aktiv(ohne), false).is_ok());
        assert!(unfall_sperre(&Mutex::new(None), false).is_ok());
    }

    /// Fern-Abbruch (Admin oder Ablauf bei phpVMS): Vergessen erst, wenn der
    /// Absturz beim Recorder ist — sonst waere er spurlos weg.
    #[test]
    fn vergessen_nach_fern_abbruch_nur_wenn_gemeldet() {
        let ungemeldet = mit_unfall(false);
        ungemeldet.cancelled_remotely.store(true, Ordering::SeqCst);
        let a = aktiv(ungemeldet);
        assert_eq!(code(unfall_sperre(&a, true)).as_deref(), Some("unfall_nicht_gemeldet"));
        assert_eq!(code(unfall_sperre(&a, false)).as_deref(), Some("unfall_offen"), "Abbrechen bleibt zu");

        let gemeldet = mit_unfall(true);
        gemeldet.cancelled_remotely.store(true, Ordering::SeqCst);
        let a = aktiv(gemeldet);
        assert!(unfall_sperre(&a, true).is_ok());
        assert_eq!(code(unfall_sperre(&a, false)).as_deref(), Some("unfall_offen"));
    }

    /// Wächter: jeder Ausgang ruft die Sperre (B5). Kommt ein Befehl ohne
    /// sie aus, laeuft der Absturz wieder ins Verwerfen.
    #[test]
    fn jeder_ausgang_ruft_die_sperre() {
        let q = crate::quelle_gesamt::PRODUKTION;
        let rumpf = |kopf: &str| -> String {
            let ab = q.split(kopf).nth(1).unwrap_or_else(|| panic!("{kopf} fehlt"));
            ab.split("#[tauri::command]").next().unwrap().to_string()
        };
        for (kopf, aufruf) in [
            ("async fn flight_end_manual(", "unfall_sperre_pruefen(&state, false)"),
            ("async fn flight_cancel(", "unfall_sperre_pruefen(&state, false)"),
            ("async fn flight_resume_confirm(", "unfall_sperre_pruefen(&state, false)"),
            ("async fn flight_resume_after_disconnect(", "unfall_sperre_pruefen(&state, false)"),
            ("async fn flight_forget(", "unfall_sperre_pruefen(&state, true)"),
            ("async fn flight_cancel_orphan(", "orphan_abbruch_pruefen("),
            ("async fn flight_cancel_orphan(", "warteschlange_unfall_pruefen("),
            ("async fn flight_forget_remote(", "warteschlange_unfall_pruefen("),
            ("async fn flight_adopt(", "unfall_aus_ablage_uebernehmen("),
            ("async fn flight_adopt(", "unfall_status_fuer_uebernahme(&app, &pirep_id).await?"),
            ("async fn flight_cancel_orphan(", "orphan_abbruch_server_pruefen("),
        ] {
            assert!(rumpf(kopf).contains(aufruf), "{kopf} ruft {aufruf} nicht");
        }
    }

    fn ablage(pirep: &str, stats: &FlightStats) -> PersistedFlight {
        serde_json::from_value(serde_json::json!({
            "pirep_id": pirep, "bid_id": 1, "started_at": Utc::now(),
            "flight_number": "566", "dpt_airport": "LHBP", "arr_airport": "EPWA",
            "fares": [], "stats": PersistedFlightStats::snapshot_from(stats),
        }))
        .expect("Ablage")
    }

    #[test]
    fn adopt_nimmt_den_absturz_aus_der_ablage_mit() {
        let alt = mit_unfall(false);
        let a = ablage("o0VYx4j8bxG28nm6", &alt.stats.lock().unwrap());
        let mut neu = FlightStats::new();
        assert!(unfall_aus_ablage_uebernehmen(&mut neu, Some(&a), "o0VYx4j8bxG28nm6").unwrap());
        assert!(neu.accident_detected);
        assert_eq!(neu.accident_kind.as_deref(), Some("sim_crash"));
        assert_eq!(neu.accident_lat.zip(neu.accident_lon), Some(LHBP_31L));
        assert!(neu.crash_flag_frei_gesehen && !neu.unfall_gemeldet);
        assert_eq!(abgabe_sperre(&neu), Some(AbgabeSperre::Unfall));
    }

    #[test]
    fn adopt_eines_anderen_flugs_ueberschreibt_keinen_ungemeldeten_absturz() {
        let alt = mit_unfall(false);
        let a = ablage("o0VYx4j8bxG28nm6", &alt.stats.lock().unwrap());
        let mut neu = FlightStats::new();
        assert!(unfall_aus_ablage_uebernehmen(&mut neu, Some(&a), "anderer").is_err());
        // Gemeldet: der Admin hat ihn, der neue Flug darf starten.
        let alt = mit_unfall(true);
        let a = ablage("o0VYx4j8bxG28nm6", &alt.stats.lock().unwrap());
        assert!(!unfall_aus_ablage_uebernehmen(&mut neu, Some(&a), "anderer").unwrap());
        assert!(!neu.accident_detected);
        // Ohne Unfall in der Ablage: nichts zu tun.
        let a = ablage("o0VYx4j8bxG28nm6", &FlightStats::new());
        assert!(!unfall_aus_ablage_uebernehmen(&mut neu, Some(&a), "o0VYx4j8bxG28nm6").unwrap());
        assert!(!unfall_aus_ablage_uebernehmen(&mut neu, None, "x").unwrap());
    }

    #[test]
    fn verwaister_flug_mit_absturz_wird_nicht_abgebrochen() {
        let alt = mit_unfall(true);
        let a = ablage("o0VYx4j8bxG28nm6", &alt.stats.lock().unwrap());
        assert!(orphan_abbruch_pruefen(Some(&a), "o0VYx4j8bxG28nm6").is_err());
        assert!(orphan_abbruch_pruefen(Some(&a), "anderer").is_ok());
        assert!(orphan_abbruch_pruefen(Some(&ablage("p", &FlightStats::new())), "p").is_ok());
        assert!(orphan_abbruch_pruefen(None, "p").is_ok());
    }

    #[test]
    fn eingereihter_unfall_pirep_wird_nicht_verworfen() {
        let eintrag = |pirep: &str, unfall: bool| -> pirep_queue::QueuedPirep {
            let mut fields = std::collections::HashMap::new();
            if unfall {
                fields.insert("Accident".to_string(), "TRUE".to_string());
            }
            serde_json::from_value(serde_json::json!({
                "pirep_id": pirep, "bid_id": 1, "airline_icao": "LOT", "flight_number": "566",
                "dpt_airport": "LHBP", "arr_airport": "LHBP", "body": { "fields": fields },
                "queued_at": Utc::now(), "attempt_count": 0,
            }))
            .expect("Eintrag")
        };
        let liste = vec![eintrag("a", true), eintrag("b", false)];
        assert!(warteschlange_unfall_pruefen(&liste, "a").is_err());
        assert!(warteschlange_unfall_pruefen(&liste, "b").is_ok());
        assert!(warteschlange_unfall_pruefen(&liste, "c").is_ok());
    }

    // ─── Nachpruefung R1/R2 und Hinweise ────────────────────────────────

    /// R1 + G1/G2: Startentscheidung bei einer Ablage mit Absturz.
    #[test]
    fn flugstart_entscheidung_bei_absturz_in_der_ablage() {
        let ungemeldet = mit_unfall(false);
        let u = ablage("o0VYx4j8bxG28nm6", &ungemeldet.stats.lock().unwrap());
        let gemeldet = mit_unfall(true);
        let g = ablage("o0VYx4j8bxG28nm6", &gemeldet.stats.lock().unwrap());
        let fehler = |r: Result<(), UiError>| r.err().map(|e| (e.code.to_string(), e.message));

        // nicht gemeldet: nie, eigen wie fremd, egal was phpVMS sagt
        for lebt in [None, Some(true), Some(false)] {
            let (c, m) = fehler(unfall_ablage_start_entscheiden(Some(&u), true, lebt)).expect("eigen");
            assert_eq!(c, "unfall_offen");
            assert!(m.contains("fortsetzen"), "{m}");
            let (c, m) = fehler(unfall_ablage_start_entscheiden(Some(&u), false, lebt)).expect("fremd");
            assert_eq!(c, "unfall_offen");
            assert!(m.contains("anderen Piloten"), "{m}");
        }
        // gemeldet, fremd: frei (der PIREP gehoert dem anderen)
        assert!(unfall_ablage_start_entscheiden(Some(&g), false, None).is_ok());
        // gemeldet, eigen: nur wenn der PIREP nicht mehr laeuft (G1)
        assert!(unfall_ablage_start_entscheiden(Some(&g), true, Some(false)).is_ok());
        assert_eq!(code(unfall_ablage_start_entscheiden(Some(&g), true, Some(true))).as_deref(), Some("unfall_offen"));
        assert_eq!(code(unfall_ablage_start_entscheiden(Some(&g), true, None)).as_deref(), Some("unfall_nicht_pruefbar"));
        // ohne Absturz / ohne Ablage: frei
        assert!(unfall_ablage_start_entscheiden(Some(&ablage("p", &FlightStats::new())), true, Some(true)).is_ok());
        assert!(unfall_ablage_start_entscheiden(None, true, None).is_ok());
    }

    /// G2: Eigentuemer der Ablage gegen den angemeldeten Piloten.
    #[test]
    fn ablage_eigentuemer_gegen_angemeldeten() {
        let mut a = ablage("p", &FlightStats::new());
        assert!(ablage_gehoert_angemeldetem(&a, Some(7)), "Alt-Ablage ohne Eigentuemer gilt als eigen");
        a.owner_identity = Some("7".into());
        assert!(ablage_gehoert_angemeldetem(&a, Some(7)));
        assert!(!ablage_gehoert_angemeldetem(&a, Some(8)));
        assert!(!ablage_gehoert_angemeldetem(&a, None));
    }

    fn server(id: &str, unfall: bool) -> aeroacars_mqtt::pirep_status::PirepPruefstatus {
        serde_json::from_value(serde_json::json!({
            "pirep_id": id, "known": false, "unfall": unfall,
            "unfall_art": if unfall { Some("sim_crash") } else { None },
            "unfall_zeit_ms": if unfall { Some(1_765_028_499_000_i64) } else { None },
        }))
        .expect("Status")
    }

    /// G1: Uebernahme eines PIREP mit Meldung beim Recorder (anderes Geraet,
    /// Ablage weg) setzt den Latch — der Flug kann dann weder verworfen noch
    /// normal eingereicht werden, und ohne Widerspruch (Sim-Absturz, E5).
    #[test]
    fn uebernahme_setzt_den_latch_aus_der_recorder_meldung() {
        let flight = flug("EPWA");
        {
            let mut st = flight.stats.lock().unwrap();
            assert!(unfall_vom_server_uebernehmen(&mut st, &server("o0VYx4j8bxG28nm6", true)));
            assert!(st.accident_detected && st.unfall_gemeldet);
            assert_eq!(st.accident_kind.as_deref(), Some("sim_crash"));
            assert_eq!(st.accident_confidence.as_deref(), Some("high"));
            assert_eq!(st.accident_at.map(|t| t.timestamp_millis()), Some(1_765_028_499_000));
            assert!(st.accident_reasons.iter().any(|r| r == "quelle=recorder_meldung"));
            assert_eq!(abgabe_sperre(&st), Some(AbgabeSperre::Unfall));
        }
        assert_eq!(code(unfall_sperre(&aktiv(flight), false)).as_deref(), Some("unfall_offen"));

        // Gegenprobe: ohne Meldung bleibt alles, ein lokaler Latch geht vor.
        let mut frisch = FlightStats::new();
        assert!(!unfall_vom_server_uebernehmen(&mut frisch, &server("x", false)));
        assert!(!frisch.accident_detected);
        let lokal = mit_unfall(false);
        let mut st = lokal.stats.lock().unwrap();
        let art = st.accident_kind.clone();
        assert!(!unfall_vom_server_uebernehmen(&mut st, &server("x", true)));
        assert_eq!(st.accident_kind, art);
        assert!(!st.unfall_gemeldet, "lokaler Stand bleibt unveraendert");
    }

    /// G1: Automatisches Aufraeumen bricht keinen Unfall-PIREP ab, und ohne
    /// Antwort des Recorders gar keinen.
    #[test]
    fn aufraeumen_laesst_unfall_pireps_stehen() {
        let st = vec![server("crash", true), server("normal", false)];
        assert!(!unfall_frei_fuer_aufraeumen(Some(&st), "crash"));
        assert!(unfall_frei_fuer_aufraeumen(Some(&st), "normal"));
        assert!(unfall_frei_fuer_aufraeumen(Some(&st), "nicht_in_antwort"));
        assert!(!unfall_frei_fuer_aufraeumen(None, "normal"), "Recorder nicht fragbar");
    }

    /// G1: Abbruch eines verwaisten PIREP von Hand.
    #[test]
    fn orphan_abbruch_fragt_den_recorder() {
        let st = vec![server("crash", true)];
        let err = UiError::new("pirep_pruefstatus", "Netz weg");
        assert_eq!(code(orphan_abbruch_server_pruefen(Ok(Some(&st)), "crash")).as_deref(), Some("unfall_offen"));
        assert!(orphan_abbruch_server_pruefen(Ok(Some(&st)), "anders").is_ok());
        assert_eq!(code(orphan_abbruch_server_pruefen(Ok(None), "crash")).as_deref(), Some("unfall_nicht_pruefbar"), "H1: ohne Zugang verweigert");
        assert_eq!(code(orphan_abbruch_server_pruefen(Err(&err), "crash")).as_deref(), Some("unfall_nicht_pruefbar"));
    }

    fn rumpf_von(kopf: &str) -> String {
        let q = crate::quelle_gesamt::PRODUKTION;
        let ab = q.split(kopf).nth(1).unwrap_or_else(|| panic!("{kopf} fehlt"));
        ab.split("\nasync fn ").next().unwrap().split("#[tauri::command]").next().unwrap().to_string()
    }

    /// R1/G1-Waechter: beide Startbefehle pruefen vor dem ersten Bid-Abruf,
    /// fragen den Recorder vor dem Anlegen eines PIREP und uebernehmen beide
    /// Latches vor dem ersten Speichern; `flight_adopt` prueft NICHT vorab
    /// (sonst liesse sich der abgestuerzte Flug selbst nicht uebernehmen).
    #[test]
    fn startbefehle_schuetzen_die_ablage() {
        for kopf in ["async fn flight_start_mit(", "async fn flight_start_manual("] {
            let r = rumpf_von(kopf);
            let pruef = r.find("unfall_ablage_vor_start(&app, &client).await?").unwrap_or_else(|| panic!("{kopf}: keine Vorab-Pruefung"));
            let server = r.find("client.get_bids()").expect("Server-Aufruf");
            assert!(pruef < server, "{kopf}: Pruefung muss vor dem Bid-Abruf stehen");
            let frage = r.find("unfall_status_fuer_uebernahme(").unwrap_or_else(|| panic!("{kopf}: Recorder nicht gefragt"));
            let anlegen = r.find("prefile_pirep(").expect("prefile");
            assert!(frage < anlegen, "{kopf}: Recorder-Frage vor dem Anlegen");
            for latch in ["unfall_aus_ablage_uebernehmen(", "unfall_vom_server_uebernehmen("] {
                let i = r.find(latch).unwrap_or_else(|| panic!("{kopf}: {latch} fehlt"));
                assert!(r[i..].contains("save_active_flight(&app, &flight)"), "{kopf}: {latch} vor dem Speichern");
                assert!(!r[..i].contains("save_active_flight(&app, &flight)"), "{kopf}: vor {latch} gespeichert");
            }
        }
        let adopt = rumpf_von("async fn flight_adopt(");
        assert!(!adopt.contains("unfall_ablage_vor_start("));
        let i = adopt.find("unfall_vom_server_uebernehmen(").expect("Adopt: Server-Latch");
        assert!(!adopt[..i].contains("save_active_flight(&app, &flight)"), "Adopt: vor dem Speichern");
    }

    /// G1/G2/H3-Waechter: Aufraeumen und Orphan-Abbruch fragen den Recorder
    /// vor dem Abbruch; die Meldung prueft den Eigentuemer vor dem Senden;
    /// der Resume-Pfad raeumt die Ablage nie ohne `unfall_ablage_darf_weg`.
    #[test]
    fn abbruch_meldung_und_resume_sind_geschuetzt() {
        let sweep = rumpf_von("async fn sweep_stale_orphans_before_prefile(");
        let i = sweep.find("unfall_frei_fuer_aufraeumen(").expect("Sweep fragt nicht");
        assert!(i < sweep.find("client.cancel_pirep(").unwrap(), "Sweep: Frage vor dem Abbruch");
        let orphan = rumpf_von("async fn flight_cancel_orphan(");
        let i = orphan.find("orphan_abbruch_server_pruefen(").expect("Orphan fragt nicht");
        assert!(i < orphan.find("client.cancel_pirep(").unwrap(), "Orphan: Frage vor dem Abbruch");
        let melden = rumpf_von("async fn unfall_ablage_melden_mit(");
        let i = melden.find("ablage_gehoert_angemeldetem(").expect("G2: Eigentuemer");
        assert!(i < melden.find("unfall_zustellen(").unwrap(), "G2: vor dem Senden");
        let resume = rumpf_von("async fn try_resume_flight(");
        let teile: Vec<&str> = resume.split("clear_persisted_flight(").collect();
        assert!(teile.len() >= 3, "Resume: Raeumstellen nicht gefunden");
        for (n, vorher) in teile[..teile.len() - 1].iter().enumerate() {
            assert!(vorher.contains("unfall_ablage_darf_weg(app, &persisted)"), "Resume-Raeumstelle {n} ohne Unfall-Schutz");
        }
    }

    /// R2: Override anwenden und zuruecknehmen stellt den Latch genau wieder her.
    #[test]
    fn override_zuruecknehmen_stellt_den_latch_wieder_her() {
        let flight = flug("EPWA");
        michel(&flight, FlightPhase::Landing, true);
        {
            let mut st = flight.stats.lock().unwrap();
            st.accident_detected = true;
            st.accident_kind = Some("impact".into());
            st.accident_confidence = Some("high".into());
            st.accident_reasons = vec!["vs=-1900".into()];
        }
        let stand = override_anwenden(&mut flight.stats.lock().unwrap(), &flight.pirep_id).expect("Latch da");
        {
            let st = flight.stats.lock().unwrap();
            assert!(!st.accident_detected && st.accident_kind.is_none() && st.accident_confidence.is_none());
            assert!(!unfall_offen(&st), "nach Override normal abgebbar");
        }
        assert!(!stand.payload.accident && stand.payload.previous_kind.as_deref() == Some("impact"));
        override_zuruecknehmen(&flight, Some(&stand));
        let st = flight.stats.lock().unwrap();
        assert!(st.accident_detected);
        assert_eq!(st.accident_kind.as_deref(), Some("impact"));
        assert_eq!(st.accident_confidence.as_deref(), Some("high"));
        assert_eq!(st.accident_reasons, vec!["vs=-1900".to_string()]);
        assert_eq!(abgabe_sperre(&st), Some(AbgabeSperre::Unfall), "wieder nur einreichbar");
        drop(st);
        // Ohne Latch und ohne Verdacht: nichts zu ueberstimmen.
        assert!(override_anwenden(&mut FlightStats::new(), "p").is_none());
        // Zuruecknehmen ohne Stand aendert nichts.
        override_zuruecknehmen(&flight, None);
        assert!(flight.stats.lock().unwrap().accident_detected);
    }

    /// R2-Waechter: in `flight_end` steht nach dem Anwenden vor jedem
    /// Zurueckstellen die Ruecknahme — fehlt sie, liesse sich der Flug nach
    /// gescheiterter Abgabe verwerfen.
    #[test]
    fn jedes_zurueckstellen_nach_dem_override_nimmt_ihn_zurueck() {
        let q = crate::quelle_gesamt::PRODUKTION;
        let ab = q.split("async fn flight_end(").nth(1).expect("flight_end");
        let rumpf = ab.split("#[tauri::command]").next().unwrap();
        let start = rumpf.find("override_anwenden(").expect("Override angewendet");
        let rest = &rumpf[start..];
        let mut n = 0;
        let mut pos = 0;
        while let Some(i) = rest[pos..].find("restore_flight_for_retry(") {
            let stelle = pos + i;
            let davor = &rest[..stelle];
            let zeile_davor = davor.trim_end().rsplit('\n').next().unwrap_or("");
            assert!(
                zeile_davor.contains("override_zuruecknehmen("),
                "restore ohne Ruecknahme direkt davor: …{}",
                &davor[davor.len().saturating_sub(120)..]
            );
            n += 1;
            pos = stelle + 1;
        }
        assert!(n >= 2, "beide Rueckstellpfade gefunden ({n})");
    }

    /// N7-Rest: Stufte das Sim-Flag zwischen Entscheidung und Herausnehmen
    /// hoch, gilt ein Override nicht mehr.
    #[test]
    fn hochstufung_waehrend_der_abgabe_kippt_den_override() {
        let mut st = latch("impact");
        let vorher = unfall_abgabe_entscheiden(&st, Some("as_hard_landing")).unwrap();
        assert_eq!(vorher, (false, true));
        assert!(entscheidung_unveraendert(&st, Some("as_hard_landing"), vorher));
        st.accident_kind = Some("sim_crash".into());
        assert!(!entscheidung_unveraendert(&st, Some("as_hard_landing"), vorher));
        // Neuer Latch waehrend normaler Abgabe.
        let mut ohne = FlightStats::new();
        let vorher = unfall_abgabe_entscheiden(&ohne, None).unwrap();
        ohne.accident_detected = true;
        assert!(!entscheidung_unveraendert(&ohne, None, vorher));
    }

    /// N3: auch die Notiz traegt bei einem Absturz keine Landenote.
    #[test]
    fn notiz_traegt_bei_absturz_keine_landenote() {
        let flight = flug("EPWA");
        let mut st = latch("impact");
        st.landing_at = Some(Utc::now());
        st.landing_rate_fpm = Some(-1900.0);
        let notes = build_pirep_notes(&flight, &st, "LHBP");
        assert!(notes.contains("Grade         — (Absturz, keine Landenote)"), "{notes}");
        st.accident_detected = false;
        assert!(!build_pirep_notes(&flight, &st, "LHBP").contains("keine Landenote"));
    }

    // ─── Folgepaket O2/O3/P10 ───────────────────────────────────────────

    #[test]
    fn alle_loeschen_behaelt_laufenden_flug_ablage_und_offene_o3() {
        let b = protokolle_behalten(["offen".to_string()].into(), Some("o0VYx4j8bxG28nm6"), Some("ab/lage"));
        assert!(b.contains("offen") && b.contains("o0VYx4j8bxG28nm6") && b.contains("ab_lage"), "{b:?}");
        assert_eq!(protokolle_behalten(Default::default(), None, None).len(), 0);
    }

    /// O2: Unfall-Abgabe auf entfernten PIREP → Fern-Abbruch vermerken und
    /// eigener Fehlercode; die Karte zeigt dann „Flug abschliessen".
    #[test]
    fn unfall_abgabe_auf_entfernten_pirep_wird_fern_abbruch() {
        let q = crate::quelle_gesamt::PRODUKTION;
        let ab = q.split("async fn flight_end(").nth(1).expect("flight_end");
        let rumpf = ab.split("#[tauri::command]").next().unwrap();
        let i = rumpf.find("unfall_abgabe && pirep_serverseitig_beendet(&e)").expect("O2-Zweig");
        let rest = &rumpf[i..];
        let fern = rest.find("handle_remote_cancellation(").expect("Fern-Abbruch");
        let fehler = rest.find("pirep_entfernt_fehler()").expect("Fehlercode");
        assert!(fern < fehler);
        assert_eq!(pirep_entfernt_fehler().code.to_string(), "pirep_entfernt");
        assert!(pirep_serverseitig_beendet(&api_client::ApiError::NotFound));
    }

    #[test]
    fn karte_erfaehrt_den_entfernten_pirep() {
        let flight = mit_unfall(true);
        assert!(!flight_info(&flight, false, None).unfall_pirep_entfernt);
        flight.cancelled_remotely.store(true, Ordering::SeqCst);
        assert!(flight_info(&flight, false, None).unfall_pirep_entfernt);
        let ohne = flug("EPWA");
        ohne.cancelled_remotely.store(true, Ordering::SeqCst);
        assert!(!flight_info(&ohne, false, None).unfall_pirep_entfernt, "nur mit Unfall");
    }

    /// P10: Vergessen eines Unfallflugs laedt das volle Protokoll hoch.
    #[test]
    fn vergessen_eines_unfallflugs_laedt_das_volle_protokoll() {
        let q = crate::quelle_gesamt::PRODUKTION;
        let ab = q.split("async fn flight_forget(").nth(1).expect("flight_forget");
        let rumpf = ab.split("#[tauri::command]").next().unwrap();
        let ende = rumpf.find("FlightOutcome::Forgotten").expect("Ende-Ereignis");
        let upload = rumpf.find("spawn_flight_log_upload(&app, flight.pirep_id.clone(), besitzer, false)").expect("voller Upload");
        assert!(ende < upload, "Upload nach dem Ende-Ereignis");
        assert!(rumpf[..upload].contains("accident_detected"));
    }

    // ─── Gesamtpruefung (Fable): B1, H1, H4, H5, H6 ─────────────────────

    fn warteschlangen_eintrag(meldung: Option<aeroacars_mqtt::UnfallPayload>) -> pirep_queue::QueuedPirep {
        let mut q: pirep_queue::QueuedPirep = serde_json::from_value(serde_json::json!({
            "pirep_id": "o0VYx4j8bxG28nm6", "bid_id": 1, "airline_icao": "LOT", "flight_number": "566",
            "dpt_airport": "LHBP", "arr_airport": "LHBP", "body": { "fields": { "Accident": "TRUE" } },
            "queued_at": Utc::now(), "attempt_count": 3,
        }))
        .expect("Eintrag");
        q.unfall_meldung = meldung;
        q
    }

    /// B1: Ein Unfall-PIREP, dessen Meldung noch nicht beim Recorder ist,
    /// nimmt sie mit in die Warteschlange; der Worker entfernt ihn erst nach
    /// der Zustellung. Alte Eintraege ohne das Feld bleiben lesbar.
    #[test]
    fn eingereihter_unfall_traegt_seine_meldung_b1() {
        let ungemeldet = mit_unfall(false);
        let st = ungemeldet.stats.lock().unwrap();
        let m = unfall_meldung_fuer_warteschlange(&st, "o0VYx4j8bxG28nm6").expect("offene Meldung reist mit");
        assert_eq!(m.pirep_id, "o0VYx4j8bxG28nm6");
        assert_eq!(m.accident_kind, st.accident_kind);
        assert_eq!(m.accident_at, st.accident_at.map(|t| t.timestamp_millis()));
        drop(st);
        let gemeldet = mit_unfall(true);
        assert!(unfall_meldung_fuer_warteschlange(&gemeldet.stats.lock().unwrap(), "x").is_none(), "schon gemeldet");
        assert!(unfall_meldung_fuer_warteschlange(&FlightStats::new(), "x").is_none(), "kein Unfall");

        let offen = warteschlangen_eintrag(Some(m.clone()));
        assert!(!warteschlange_eintrag_darf_weg(&offen), "Meldung offen: Eintrag bleibt");
        assert!(warteschlange_eintrag_darf_weg(&warteschlangen_eintrag(None)));

        // Rundlauf ueber die Platte, und Alt-Eintrag ohne Feld.
        let json = serde_json::to_value(&offen).unwrap();
        let zurueck: pirep_queue::QueuedPirep = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(zurueck.unfall_meldung, Some(m));
        let mut alt = json;
        alt.as_object_mut().unwrap().remove("unfall_meldung");
        let alt: pirep_queue::QueuedPirep = serde_json::from_value(alt).unwrap();
        assert!(alt.unfall_meldung.is_none());
    }

    /// Nachpruefung B1, Hinweis: Der Pilot sieht einen Unfall-Eintrag, dessen
    /// Meldung noch offen ist — nur seinen eigenen, nie einen fremden oder
    /// einen ohne Eigentuemer, und nichts ohne Anmeldung.
    #[test]
    fn haengender_unfall_eintrag_wird_dem_piloten_gezeigt() {
        let m = unfall_meldung_fuer_warteschlange(&mit_unfall(false).stats.lock().unwrap(), "o0VYx4j8bxG28nm6")
            .expect("Meldung");
        let mut eigen = warteschlangen_eintrag(Some(m.clone()));
        eigen.owner_identity = Some("42".into());
        let mut fremd = warteschlangen_eintrag(Some(m.clone()));
        fremd.pirep_id = "fremd".into();
        fremd.owner_identity = Some("7".into());
        let mut ohne_eigentuemer = warteschlangen_eintrag(Some(m));
        ohne_eigentuemer.pirep_id = "alt".into();
        let mut gemeldet = warteschlangen_eintrag(None);
        gemeldet.pirep_id = "gemeldet".into();
        gemeldet.owner_identity = Some("42".into());
        let alle = vec![eigen, fremd, ohne_eigentuemer, gemeldet];

        let offen = unfall_warteschlange_offen_aus(&alle, Some(42));
        assert_eq!(offen.len(), 1, "nur der eigene Eintrag mit offener Meldung");
        assert_eq!(offen[0].pirep_id, "o0VYx4j8bxG28nm6");
        assert_eq!((offen[0].airline_icao.as_str(), offen[0].flight_number.as_str()), ("LOT", "566"));
        assert_eq!((offen[0].dpt_airport.as_str(), offen[0].arr_airport.as_str()), ("LHBP", "LHBP"));
        assert!(unfall_warteschlange_offen_aus(&alle, Some(7)).iter().all(|e| e.pirep_id == "fremd"));
        assert!(unfall_warteschlange_offen_aus(&alle, None).is_empty(), "ohne Anmeldung nichts");
    }

    /// B1-Waechter: flight_end legt die Meldung in den Eintrag; der Worker
    /// stellt sie nach der Eigentuemerpruefung zu und entfernt einen
    /// abgelehnten Eintrag nur, wenn keine Meldung mehr offen ist.
    #[test]
    fn warteschlange_verwirft_keinen_unfall_b1() {
        let q = crate::quelle_gesamt::PRODUKTION;
        let ende = rumpf_von("async fn flight_end(");
        assert!(ende.contains("unfall_meldung: unfall_meldung_fuer_warteschlange("), "flight_end legt die Meldung nicht ein");
        let worker = q.split("for mut q in queued {").nth(1).expect("Worker-Schleife");
        let quarantaene = worker.find("Quarantaene, weder eingereicht noch geloescht").expect("Eigentuemerpruefung");
        let zustellen = worker.find("warteschlange_unfall_zustellen(&app, &mut q).await").expect("Zustellung");
        assert!(quarantaene < zustellen, "Zustellung erst nach der Eigentuemerpruefung");
        let sperre = worker.find("!warteschlange_eintrag_darf_weg(&q)").expect("Sperre vor dem Entfernen");
        let ablehnung = worker.find("if !is_transient_pirep_error(&e) {\n").expect("Ablehnungszweig");
        let entfernen = ablehnung + worker[ablehnung..].find("pirep_queue::remove(&app, &q.pirep_id)").expect("Entfernen");
        assert!(sperre < ablehnung, "Sperre muss vor dem Ablehnungszweig stehen");
        assert_eq!(worker[..ablehnung].matches("!warteschlange_eintrag_darf_weg(&q)").count(), 1);
        let zweig = &worker[sperre..entfernen];
        assert!(zweig.contains("continue;"), "gesperrter Eintrag springt weiter, statt entfernt zu werden");
    }

    /// H1: Ohne Recorder-Zugang wird ein Orphan nicht von Hand abgebrochen.
    #[test]
    fn orphan_abbruch_ohne_zugang_verweigert_h1() {
        assert_eq!(code(orphan_abbruch_server_pruefen(Ok(None), "crash")).as_deref(), Some("unfall_nicht_pruefbar"));
        assert!(orphan_abbruch_server_pruefen(Ok(Some(&[])), "crash").is_ok());
    }

    /// H5: Abbildung der phpVMS-Antwort fuer die Startentscheidung.
    #[test]
    fn pirep_lebt_aus_der_phpvms_antwort_h5() {
        assert_eq!(pirep_lebt_aus(Ok(&Some(0))), Some(true), "IN_PROGRESS laeuft");
        assert_eq!(pirep_lebt_aus(Ok(&None)), Some(true), "unbekannter Zustand gilt als laufend");
        for s in [1, 2, 3, 6] {
            assert_eq!(pirep_lebt_aus(Ok(&Some(s))), Some(false), "Zustand {s} laeuft nicht");
        }
        assert_eq!(pirep_lebt_aus(Err(&ApiError::NotFound)), Some(false), "entfernt");
        assert_eq!(pirep_lebt_aus(Err(&ApiError::Unauthenticated)), None, "nicht pruefbar");
    }

    /// H4-Waechter: Wo die Ablage eines Unfallflugs endet (Resume raeumt,
    /// Start ueberschreibt), geht das volle Protokoll mit.
    #[test]
    fn ende_der_unfall_ablage_laedt_das_protokoll_h4() {
        let weg = rumpf_von("async fn unfall_ablage_darf_weg(");
        assert!(weg.contains("spawn_flight_log_upload(app, ablage.pirep_id.clone(), ablage.owner_identity.clone(), false)"));
        let start = rumpf_von("async fn unfall_ablage_vor_start(");
        let entscheid = start.find("unfall_ablage_start_entscheiden(Some(&a), eigen, pirep_lebt)?").expect("Entscheidung");
        let upload = start.find("spawn_flight_log_upload(app, a.pirep_id.clone()").expect("Upload beim Start");
        assert!(entscheid < upload, "Upload erst, wenn der Start erlaubt ist");
    }

    /// H6: Zusammenspiel mit der Landeepisode. Weicher erster Kontakt,
    /// harter zweiter: Der haerteste Kontakt loest den Unfall aus, die
    /// Abgabe geht als Unfall mit Score 0.
    #[test]
    fn mehrfachkontakt_mit_hartem_zweitem_kontakt_ist_ein_unfall_h6() {
        let basis = || FlightStats {
            landing_simulator: Some("Msfs2024"),
            // g-Spitze ueber die ganze Episode (Maximum, `lib_flug_helfer.rs`),
            // also die des harten zweiten Kontakts.
            landing_peak_g_force: Some(4.0),
            ..Default::default()
        };
        let weich = serde_json::json!({
            "vs_at_edge_fpm": -280.0, "vs_geometrie_fpm": -280.0, "vs_simvar_edge_fpm": -280.0,
        });
        let mut ohne = basis();
        apply_accident_heuristic(&mut ohne, &weich);
        assert!(!ohne.accident_detected, "Gegenprobe: nur der weiche Kontakt ist kein Unfall");

        let mut episode = weich.clone();
        episode["vs_haertester_kontakt_fpm"] = serde_json::json!(-3200.0);
        let mut stats = basis();
        apply_accident_heuristic(&mut stats, &episode);
        assert!(stats.accident_detected, "haertester Kontakt der Episode muss den Unfall ausloesen");
        assert_eq!(abgabe_sperre(&stats), Some(AbgabeSperre::Unfall));
        let (unfall, _) = unfall_abgabe_entscheiden(&stats, None).expect("Abgabe");
        assert!(unfall, "geht als Unfall");
        let mut felder = std::collections::HashMap::new();
        unfall_felder_setzen(&mut felder);
        assert_eq!(felder.get("Landing Score").map(String::as_str), Some("0 — Absturz, keine Landenote"));
    }

    /// „Live und AeroACARS sprechen eine Sprache“ (Thomas 06.12.): Jeder
    /// Unfall-Fehler traegt einen Uebersetzungsschluessel, und den gibt es in
    /// de, en und it mit denselben Platzhaltern. Gelesen aus dem echten
    /// Quelltext, damit ein neuer Unfall-Fehler ohne Text auffaellt.
    #[test]
    fn jeder_unfall_fehler_hat_seinen_text_in_drei_sprachen() {
        let re = regex::Regex::new(r#"unfall_fehler\(\s*"[a-z_]+",\s*"([a-z_]+)",\s*(?s:.*?)serde_json::json!\(\{([^}]*)\}\)"#).unwrap();
        let mut gefunden = Vec::new();
        for c in re.captures_iter(crate::quelle_gesamt::PRODUKTION) {
            gefunden.push((c[1].to_string(), c[2].contains("\"nr\"")));
        }
        assert!(gefunden.len() >= 15, "zu wenige Unfall-Fehler gefunden: {gefunden:?}");
        // Kein Unfall-Fehler mehr ohne Schluessel.
        let alt = regex::Regex::new(r#"UiError::new\(\s*"(unfall_[a-z_]+|pirep_entfernt|override_nicht_erlaubt)""#).unwrap();
        assert!(alt.find(crate::quelle_gesamt::PRODUKTION).is_none(), "Unfall-Fehler ohne Uebersetzungsschluessel");
        for (sprache, roh) in [
            ("de", include_str!("../../../../bundle/texte/de.json")),
            ("en", include_str!("../../../../bundle/texte/en.json")),
            ("it", include_str!("../../../../bundle/texte/it.json")),
        ] {
            let j: serde_json::Value = serde_json::from_str(roh).unwrap();
            for (schluessel, mit_nr) in &gefunden {
                let text = j["unfall"]["fehler"][schluessel].as_str().unwrap_or_else(|| panic!("{sprache}: unfall.fehler.{schluessel} fehlt"));
                assert_eq!(text.contains("{{nr}}"), *mit_nr, "{sprache}: Platzhalter nr in unfall.fehler.{schluessel}");
            }
        }
        // Der Schluessel reist im Fehler mit (Tauri und LAN-Bruecke serialisieren das ganze UiError).
        let v = serde_json::to_value(unfall_offen_fehler()).unwrap();
        assert_eq!(v["code"], "unfall_offen");
        assert_eq!(v["details"]["schluessel"], "unfall.fehler.sperre");
        let v = serde_json::to_value(unfall_nicht_pruefbar_fehler()).unwrap();
        assert_eq!(v["details"]["schluessel"], "unfall.fehler.nicht_pruefbar");
    }
