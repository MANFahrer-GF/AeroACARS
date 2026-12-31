    //! LTU 154 (26.10.2026): Der FSM-Landing-Arm lief erst 292 s nach dem
    //! Aufsetzen und stempelte das stehende Flugzeug — 07L statt 25R. Die
    //! Kette laeuft hier ueber `step_flight_at`, nicht ueber den Helfer.
    use super::*;

    fn utc(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    const TD: (f64, f64) = (50.04366, 8.52459);

    /// Final, vom Abtaster gestempelt — wie um 17:19:32.
    fn gestempelter_flug() -> (ActiveFlight, DateTime<Utc>) {
        let flight = crate::enroute_reconcile_replay_tests::replay_fixture();
        let td_at = utc("2026-10-26T17:19:31.158Z");
        {
            let mut st = flight.stats.lock().unwrap();
            st.phase = FlightPhase::Final;
            st.was_airborne = true;
            st.was_on_ground = Some(false);
            st.takeoff_at = Some(td_at - chrono::Duration::hours(2));
            st.sampler_touchdown_at = Some(td_at);
            st.sampler_touchdown_vs_fpm = Some(-191.1);
            st.landing_lat = Some(TD.0);
            st.landing_lon = Some(TD.1);
            st.landing_heading_true_deg = Some(247.07);
            st.landing_fuel_kg = Some(1_363.8);
            st.landing_fuel_puffer = true;
            st.landing_weight_kg = Some(77_856.0);
            st.rollout_distance_m = Some(0.0);
            st.rollout_last_lat = Some(TD.0);
            st.rollout_last_lon = Some(TD.1);
        }
        (flight, td_at)
    }

    /// Das stehende Flugzeug um 17:24:23 (Flugprotokoll).
    fn steht(gs_kt: f32) -> SimSnapshot {
        SimSnapshot {
            lat: 50.040807569984544,
            lon: 8.521866427582312,
            altitude_msl_ft: 343.4,
            altitude_agl_ft: 10.57,
            heading_deg_true: 69.64,
            heading_deg_magnetic: 66.6,
            groundspeed_kt: gs_kt,
            on_ground: true,
            fuel_total_kg: 1_279.0,
            total_weight_kg: Some(77_771.0),
            engines_running: 2,
            simulator: Simulator::Msfs2024,
            ..SimSnapshot::default()
        }
    }

    fn probe(at: DateTime<Utc>, lat: f64, lon: f64, hdg: f32, fuel: f32) -> TelemetrySample {
        TelemetrySample {
            at,
            on_ground: true,
            lat,
            lon,
            heading_true_deg: hdg,
            fuel_kg: fuel,
            ..TelemetrySample::default()
        }
    }

    #[test]
    fn nach_der_pause_bleibt_der_stempel_des_abtasters() {
        let (flight, td_at) = gestempelter_flug();
        let jetzt = td_at + chrono::Duration::seconds(292);
        // Der Puffer haelt nur noch Proben von nach der Pause.
        flight.stats.lock().unwrap().snapshot_buffer.push_back(probe(
            jetzt,
            50.0408,
            8.5219,
            69.6,
            1_279.0,
        ));
        step_flight_at(&flight, &steht(1.2), jetzt);
        let st = flight.stats.lock().unwrap();
        assert_eq!(st.phase, FlightPhase::Landing);
        assert_eq!((st.landing_lat, st.landing_lon), (Some(TD.0), Some(TD.1)));
        assert_eq!(st.landing_heading_true_deg, Some(247.07));
        assert_eq!(st.landing_fuel_kg, Some(1_363.8));
        assert_eq!(st.landing_weight_kg, Some(77_856.0));
        assert_eq!((st.rollout_last_lat, st.rollout_last_lon), (Some(TD.0), Some(TD.1)));
        assert_eq!(st.landing_at, Some(td_at));
    }

    /// Auch mit leerem Puffer (geleert waehrend der Pause): kein Stempel aus
    /// dem stehenden Flugzeug.
    #[test]
    fn leerer_puffer_stempelt_nicht_aus_dem_schnappschuss() {
        let (flight, td_at) = gestempelter_flug();
        step_flight_at(&flight, &steht(1.2), td_at + chrono::Duration::seconds(292));
        let st = flight.stats.lock().unwrap();
        assert_eq!((st.landing_lat, st.landing_lon), (Some(TD.0), Some(TD.1)));
        assert_eq!(st.landing_heading_true_deg, Some(247.07));
    }

    /// Gegenprobe Normalfall: Der Puffer haelt den Aufsetzmoment — der Arm
    /// stempelt wie bisher aus dem Puffer neu.
    #[test]
    fn puffer_am_aufsetzmoment_stempelt_wie_bisher() {
        let (flight, td_at) = gestempelter_flug();
        let probe_td = probe(td_at + chrono::Duration::milliseconds(80), 50.04365, 8.52455, 247.1, 1_363.5);
        flight.stats.lock().unwrap().snapshot_buffer.push_back(probe_td);
        let mut snap = steht(110.0);
        snap.lat = 50.0435;
        snap.lon = 8.5238;
        snap.heading_deg_true = 247.1;
        step_flight_at(&flight, &snap, td_at + chrono::Duration::seconds(1));
        let st = flight.stats.lock().unwrap();
        assert_eq!((st.landing_lat, st.landing_lon), (Some(50.04365), Some(8.52455)));
        assert_eq!(st.landing_fuel_kg, Some(1_363.5));
        assert_eq!((st.rollout_last_lat, st.rollout_last_lon), (Some(50.0435), Some(8.5238)));
    }

    /// Gegenprobe Hopser (Codex 26.10.): Die erste Bodenprobe liegt VOR dem
    /// bestaetigten Aufsetzen — keine Luecke, der Arm stempelt wie bisher.
    #[test]
    fn hopser_davor_stempelt_wie_bisher() {
        let (flight, td_at) = gestempelter_flug();
        let erster_kontakt =
            probe(td_at - chrono::Duration::seconds(3), 50.0438, 8.5255, 247.0, 1_365.0);
        flight.stats.lock().unwrap().snapshot_buffer.push_back(erster_kontakt);
        let mut snap = steht(110.0);
        snap.lat = 50.0435;
        snap.lon = 8.5238;
        step_flight_at(&flight, &snap, td_at + chrono::Duration::seconds(1));
        let st = flight.stats.lock().unwrap();
        assert_eq!((st.landing_lat, st.landing_lon), (Some(50.0438), Some(8.5255)));
    }

    /// Gegenprobe: Ohne Stempel des Abtasters (FSM zuerst, Resume nach
    /// App-Neustart) stempelt der Arm wie bisher.
    #[test]
    fn ohne_abtaster_stempelt_der_arm() {
        let (flight, td_at) = gestempelter_flug();
        {
            let mut st = flight.stats.lock().unwrap();
            st.sampler_touchdown_at = None;
        }
        step_flight_at(&flight, &steht(1.2), td_at + chrono::Duration::seconds(292));
        let st = flight.stats.lock().unwrap();
        assert_eq!(st.landing_lat, Some(50.040807569984544));
    }

    /// v3 (Kap. 5.2): Die gemessene Vref wird beim Aufsetzen verbraucht
    /// (`vref_gemessen.take()`), bleibt aber fuer `herkunft.vref` stehen —
    /// ueber die echte Kette `step_flight_at`. Gegenprobe: ohne Messung
    /// bleibt sie leer.
    #[test]
    fn gemessene_vref_steht_in_der_herkunft() {
        for (gemessen, erwartet) in [(Some((137.0_f32, "pmdg")), serde_json::json!(137.0)), (None, serde_json::Value::Null)] {
            let (flight, td_at) = gestempelter_flug();
            flight.stats.lock().unwrap().vref_gemessen = gemessen;
            step_flight_at(&flight, &steht(1.2), td_at + chrono::Duration::seconds(292));
            let st = flight.stats.lock().unwrap();
            assert_eq!(st.phase, FlightPhase::Landing);
            assert!(st.vref_gemessen.is_none(), "beim Aufsetzen verbraucht");
            assert_eq!(st.landing_vref_gemessen, gemessen);
            let e = landungs_bewertungseingabe(&flight, &st, Some("A320"), "EDDF");
            let h = landungs_herkunft(&flight, &st, &e, "EDDF");
            assert_eq!(h["vref"]["gemessen_kt"], erwartet);
            assert_eq!(h["vref"]["gemessen_quelle"], serde_json::json!(gemessen.map(|(_, q)| q)));
        }
    }

    // ---- RYR 7637, EDDN→EGSS, 20.12.2026 ----
    //
    // Werte aus dem Flugprotokoll. MSFS hielt beim Aufsetzen in EGSS noch den
    // Bodenkontakt vom Start in EDDN (12:41:36) fest und schrieb den neuen
    // Wert erst danach. Der PIREP trug Kurs 272° auf Bahn 04.

    /// Final kurz vor EGSS 04, der Abtaster hat den alten MSFS-Wert in der
    /// Luft gesehen.
    fn anflug_egss() -> (ActiveFlight, DateTime<Utc>) {
        let flight = crate::enroute_reconcile_replay_tests::replay_fixture();
        let td_at = utc("2026-12-20T14:00:07.566Z");
        {
            let mut st = flight.stats.lock().unwrap();
            st.phase = FlightPhase::Final;
            st.was_airborne = true;
            st.was_on_ground = Some(false);
            st.takeoff_at = Some(td_at - chrono::Duration::minutes(90));
            st.sim_referenz_vor_aufsetzen = Some(-690.545);
            for ms in (-2_000i64..=0).step_by(100) {
                st.snapshot_buffer.push_back(TelemetrySample {
                    pitch_deg: 6.0065,
                    bank_deg: 0.1373,
                    vs_fpm: -170.0,
                    agl_ft: 11.5 - ms as f32 * 170.0 / 60_000.0,
                    on_ground: ms == 0,
                    ..probe(
                        td_at + chrono::Duration::milliseconds(ms),
                        51.88164,
                        0.22995,
                        37.7304,
                        3_029.1,
                    )
                });
            }
        }
        (flight, td_at)
    }

    /// Erster Schnappschuss am Boden, noch mit dem Aufsetzwert aus EDDN.
    fn egss_mit_altem_sim_wert() -> SimSnapshot {
        SimSnapshot {
            lat: 51.88170,
            lon: 0.23000,
            altitude_agl_ft: 11.5,
            heading_deg_true: 37.7,
            heading_deg_magnetic: 36.7,
            pitch_deg: 5.9,
            bank_deg: -0.4,
            groundspeed_kt: 135.0,
            touchdown_vs_fpm: Some(-690.545),
            touchdown_pitch_deg: Some(9.1104),
            touchdown_bank_deg: Some(-0.7789),
            touchdown_heading_mag_deg: Some(271.6523),
            ..steht(135.0)
        }
    }

    #[test]
    fn aufsetzwerte_des_starts_landen_nicht_in_der_landung() {
        let (flight, td_at) = anflug_egss();
        step_flight_at(
            &flight,
            &egss_mit_altem_sim_wert(),
            td_at + chrono::Duration::milliseconds(110),
        );
        let st = flight.stats.lock().unwrap();
        assert_eq!(st.phase, FlightPhase::Landing);
        let kurs = st.landing_heading_deg.unwrap();
        assert!((kurs - 36.73).abs() < 0.01, "Kurs vom Start: {kurs}");
        assert_eq!(st.landing_pitch_deg, Some(6.0065));
        assert_eq!(st.landing_bank_deg, Some(0.1373));
    }

    /// Dieselbe alte Meldung darf auch nicht die Sinkrate sein: Ohne
    /// brauchbares Aufsetzfenster bliebe sie als Landerate stehen.
    #[test]
    fn sinkrate_des_starts_wird_nicht_zur_landerate() {
        let (flight, td_at) = anflug_egss();
        step_flight_at(
            &flight,
            &egss_mit_altem_sim_wert(),
            td_at + chrono::Duration::milliseconds(110),
        );
        let st = flight.stats.lock().unwrap();
        assert_ne!(st.landing_vs_source, Some("msfs_simvar_latched"));
        let vs = st.landing_rate_fpm.expect("Sinkrate aus dem Puffer");
        assert!((-250.0..-100.0).contains(&vs), "Sinkrate {vs}");
    }

    /// Gegenprobe: Hat MSFS den Wert fuer DIESE Landung gesetzt, bleibt er
    /// die Sinkrate.
    #[test]
    fn frische_sinkrate_des_sims_gilt_weiter() {
        let (flight, td_at) = anflug_egss();
        let mut snap = egss_mit_altem_sim_wert();
        snap.touchdown_vs_fpm = Some(-128.517);
        step_flight_at(&flight, &snap, td_at + chrono::Duration::milliseconds(300));
        let st = flight.stats.lock().unwrap();
        assert_eq!(st.landing_vs_source, Some("msfs_simvar_latched"));
        assert_eq!(st.landing_rate_fpm, Some(-128.517));
    }

    /// Hopser vor dem ersten Takt der Phasenlogik: MSFS hat Kontakt 1 schon
    /// festgehalten, der Abtaster sieht den Wert in der Luft zwischen den
    /// Kontakten. Er gehoert zu DIESER Landung und bleibt die Sinkrate, auch
    /// wenn das Aufsetzfenster nicht reicht.
    #[test]
    fn hopser_behaelt_die_sinkrate_des_ersten_kontakts() {
        for fenster_fehlt in [false, true] {
            let (flight, td_at) = anflug_egss();
            let mut snap = egss_mit_altem_sim_wert();
            {
                let mut st = flight.stats.lock().unwrap();
                if fenster_fehlt {
                    st.landung_abdeckung_fehlt = Some(touchdown_v2::FehlendeAbdeckung {
                        groesste_luecke_ms: 920,
                        proben: 3,
                    });
                }
                snap.on_ground = false;
                // In der Luft vor der Landung: der alte Stand wird gemerkt.
                st.snapshot_buffer.pop_back();
                st.sim_referenz_vor_aufsetzen = None;
                sim_referenz_fuehren(&mut st, &snap, td_at);
                assert_eq!(st.sim_referenz_vor_aufsetzen, Some(-690.545));
                // Kontakt 1, dann Hopser mit dem neuen MSFS-Wert.
                st.snapshot_buffer.push_back(probe(td_at, 51.88164, 0.22995, 37.73, 3_029.1));
                snap.touchdown_vs_fpm = Some(-128.517);
                sim_referenz_fuehren(&mut st, &snap, td_at);
            }
            // Kontakt 2: erst jetzt sieht die Phasenlogik den Boden.
            snap.on_ground = true;
            step_flight_at(&flight, &snap, td_at + chrono::Duration::milliseconds(500));
            let st = flight.stats.lock().unwrap();
            assert_eq!(st.landing_vs_source, Some("msfs_simvar_latched"));
            assert_eq!(st.landing_rate_fpm, Some(-128.517), "fenster_fehlt={fenster_fehlt}");
            assert_eq!(st.landing_sim_referenz_fpm, Some(-128.517));
        }
    }

    /// Ohne Puffer: Ein nachweislich alter Sim-Wert verliert gegen den
    /// Schnappschuss, ein frischer gewinnt.
    #[test]
    fn ohne_puffer_zaehlt_nur_ein_frischer_sim_wert() {
        let td_at = utc("2026-12-20T14:00:07.566Z");
        let mut st = FlightStats {
            sim_referenz_vor_aufsetzen: Some(-690.545),
            ..FlightStats::default()
        };
        let mut snap = egss_mit_altem_sim_wert();
        stamp_touchdown_metadata(&mut st, &snap, td_at, None);
        assert_eq!(st.landing_heading_deg, Some(36.7));
        assert_eq!(st.landing_pitch_deg, Some(5.9));
        assert_eq!(st.landing_bank_deg, Some(-0.4));

        snap.touchdown_vs_fpm = Some(-128.517);
        snap.touchdown_heading_mag_deg = Some(36.7307);
        snap.touchdown_pitch_deg = Some(6.0065);
        snap.touchdown_bank_deg = Some(0.1373);
        stamp_touchdown_metadata(&mut st, &snap, td_at, None);
        assert_eq!(st.landing_heading_deg, Some(36.7307));
        assert_eq!(st.landing_pitch_deg, Some(6.0065));
        assert_eq!(st.landing_bank_deg, Some(0.1373));
    }

    /// Landung nach Norden: rechtweisend 359°, der Schnappschuss danach
    /// steht bei 1° rechtweisend und 358° missweisend.
    #[test]
    fn missweisender_kurs_bleibt_um_nord_im_kreis() {
        let td_at = utc("2026-12-20T14:00:07.566Z");
        let mut st = FlightStats::default();
        let snap = SimSnapshot {
            heading_deg_true: 1.0,
            heading_deg_magnetic: 358.0,
            ..steht(120.0)
        };
        let td = probe(td_at, 51.0, 12.0, 359.0, 3_000.0);
        stamp_touchdown_metadata(&mut st, &snap, td_at, Some(&td));
        assert_eq!(st.landing_heading_deg, Some(356.0));
    }

    /// Echte Landungen aus den Flugprotokollen (Puffer, Schnappschuss und
    /// MSFS-Wert vor/nach dem Kontakt), durch die ganze Phasenlogik gespielt.
    /// `alt` = Stand in der Luft, `neu` = fuer diese Landung gesetzt, je
    /// Sinkrate, Neigung, Querlage, missweisender Kurs.
    #[derive(serde::Deserialize)]
    struct EchteLandung {
        pirep: String,
        muster: Option<String>,
        alt: [f32; 4],
        neu: [f32; 4],
        /// Neigung, Querlage, Kurs, wie der Client sie damals schickte.
        gesendet: [f32; 3],
        /// Kurs rechtweisend/missweisend, Neigung, Querlage, Fahrt, AGL.
        snap: [f32; 6],
        /// ms ab Kontakt, Sinkrate, AGL, Boden, Kurs, Neigung, Querlage.
        proben: Vec<(i64, f32, f32, bool, f32, f32, f32)>,
    }

    /// `[Neigung, Querlage, Kurs]` und Quelle der ersten Sinkrate.
    fn abspielen(l: &EchteLandung, sim: [f32; 4]) -> ([f32; 3], Option<&'static str>) {
        let flight = crate::enroute_reconcile_replay_tests::replay_fixture();
        let td_at = utc("2026-12-20T14:00:07.566Z");
        {
            let mut st = flight.stats.lock().unwrap();
            st.phase = FlightPhase::Final;
            st.was_airborne = true;
            st.was_on_ground = Some(false);
            st.takeoff_at = Some(td_at - chrono::Duration::minutes(90));
            st.sim_referenz_vor_aufsetzen = Some(l.alt[0]);
            for &(ms, vs, agl, boden, kurs, neigung, querlage) in &l.proben {
                st.snapshot_buffer.push_back(TelemetrySample {
                    vs_fpm: vs,
                    agl_ft: agl,
                    on_ground: boden,
                    pitch_deg: neigung,
                    bank_deg: querlage,
                    ..probe(td_at + chrono::Duration::milliseconds(ms), 51.88164, 0.22995, kurs, 3_029.1)
                });
            }
        }
        let snap = SimSnapshot {
            aircraft_icao: l.muster.clone(),
            heading_deg_true: l.snap[0],
            heading_deg_magnetic: l.snap[1],
            pitch_deg: l.snap[2],
            bank_deg: l.snap[3],
            altitude_agl_ft: l.snap[5] as f64,
            touchdown_vs_fpm: Some(sim[0]),
            touchdown_pitch_deg: Some(sim[1]),
            touchdown_bank_deg: Some(sim[2]),
            touchdown_heading_mag_deg: Some(sim[3]),
            ..steht(l.snap[4])
        };
        step_flight_at(&flight, &snap, td_at + chrono::Duration::milliseconds(150));
        let st = flight.stats.lock().unwrap();
        assert_eq!(st.phase, FlightPhase::Landing, "{}", l.pirep);
        (
            [
                st.landing_pitch_deg.unwrap(),
                st.landing_bank_deg.unwrap(),
                st.landing_heading_deg.unwrap(),
            ],
            st.landing_vs_source,
        )
    }

    #[test]
    fn echte_landungen_tragen_ihre_eigenen_aufsetzwerte() {
        // Der ganze Bestand laesst sich ueber die Umgebungsvariable pruefen.
        let json = std::env::var("AUFSETZWERTE_BESTAND").map_or_else(
            |_| include_str!("../../tests/fixtures/aufsetzwerte_bestand.json").to_string(),
            |pfad| std::fs::read_to_string(pfad).unwrap(),
        );
        let landungen: Vec<EchteLandung> = serde_json::from_str(&json).unwrap();
        assert!(landungen.len() >= 12);
        let grad = |a: f32, b: f32| ((a - b + 180.0).rem_euclid(360.0) - 180.0).abs();
        let abstand = |a: [f32; 3], b: [f32; 3]| grad(a[0], b[0]).max(grad(a[1], b[1])).max(grad(a[2], b[2]));
        let mut damals_falsch = 0;
        let mut daneben = Vec::new();
        for l in &landungen {
            let soll = [l.neu[1], l.neu[2], l.neu[3]];
            damals_falsch += usize::from(abstand(l.gesendet, soll) > 0.5);
            // MSFS hinkt nach: Beim Stempeln steht noch der alte Wert da.
            let (werte, quelle) = abspielen(l, l.alt);
            assert_ne!(quelle, Some("msfs_simvar_latched"), "{}: alte Sinkrate", l.pirep);
            // MSFS ist schon frisch: dasselbe Ergebnis.
            let (frisch, _) = abspielen(l, l.neu);
            assert_eq!(werte, frisch, "{}: haengt am Zeitpunkt des MSFS-Werts", l.pirep);
            if abstand(werte, soll) > 0.5 {
                daneben.push((l.pirep.as_str(), werte, soll, l.gesendet));
            }
        }
        println!("{} Landungen, damals falsch {damals_falsch}, jetzt daneben {}: {daneben:?}", landungen.len(), daneben.len());
        assert!(damals_falsch >= 10, "der Bestand muss den Fehler enthalten");
        // Bei Hopsern haelt MSFS einen spaeteren Kontakt fest, der Puffer den
        // ersten (Anker der Landung). Im ganzen Bestand 10 von 449.
        assert!(daneben.len() * 100 <= landungen.len() * 3, "{daneben:?}");
    }
