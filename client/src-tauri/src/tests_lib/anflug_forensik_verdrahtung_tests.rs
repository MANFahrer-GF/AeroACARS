    use super::*;
    use chrono::TimeZone;
    use sim_core::SimSnapshot;

    fn td() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 9, 29, 12, 0, 0).unwrap()
    }

    #[test]
    fn puffer_sammelt_position_nick_und_mittleres_n1() {
        let mut stats = FlightStats::default();
        let mut snap = SimSnapshot::default();
        snap.lat = 50.1;
        snap.lon = 8.2;
        snap.pitch_deg = 2.5;
        snap.eng_n1_pct = Some(vec![60.0, 62.0]);
        push_approach_sample(&mut stats, &snap, td());
        let s = stats.approach_buffer.back().expect("Probe im Puffer");
        assert_eq!(s.lat, Some(50.1));
        assert_eq!(s.lon, Some(8.2));
        assert_eq!(s.pitch_deg, Some(2.5));
        assert_eq!(s.n1_mittel_pct, Some(61.0));

        // Kaputte Position / kein N1 (X-Plane): die Probe BLEIBT, nur die
        // neuen Felder sind leer — die Stabilitaets-Auswertung braucht sie
        // nicht und darf keine Probe dadurch verlieren.
        snap.lat = f64::NAN;
        snap.eng_n1_pct = None;
        push_approach_sample(&mut stats, &snap, td());
        assert_eq!(stats.approach_buffer.len(), 2);
        let s = stats.approach_buffer.back().unwrap();
        assert_eq!(s.lat, None);
        assert_eq!(s.n1_mittel_pct, None);

        // Ein stehendes Triebwerk (N1 ≈ 0) halbiert das Mittel nicht.
        snap.lat = 50.1;
        snap.eng_n1_pct = Some(vec![62.0, 0.3]);
        push_approach_sample(&mut stats, &snap, td());
        assert_eq!(
            stats.approach_buffer.back().unwrap().n1_mittel_pct,
            Some(62.0)
        );
    }

    /// Befund 3: Der Forensik-Puffer bekommt dieselben Proben, haelt aber
    /// 400 statt 120 — die Notenkappe bleibt unberuehrt.
    #[test]
    fn forensik_puffer_haelt_laenger_als_der_notenpuffer() {
        let mut stats = FlightStats::default();
        let mut snap = SimSnapshot::default();
        snap.lat = 50.0;
        snap.lon = 8.0;
        for i in 0..450 {
            snap.altitude_msl_ft = 2000.0 - i as f64;
            push_approach_sample(&mut stats, &snap, td() + chrono::Duration::seconds(i));
        }
        assert_eq!(stats.approach_buffer.len(), APPROACH_BUFFER_MAX);
        assert_eq!(
            stats.anflug_forensik_puffer.len(),
            ANFLUG_FORENSIK_PUFFER_MAX
        );
        // Beide enden mit derselben Probe.
        assert_eq!(
            stats.anflug_forensik_puffer.back().unwrap().at,
            stats.approach_buffer.back().unwrap().at
        );
        // Eine verworfene (unplausible) Probe landet in KEINEM der beiden.
        snap.vertical_speed_fpm = f32::NAN;
        push_approach_sample(&mut stats, &snap, td() + chrono::Duration::seconds(999));
        assert_ne!(
            stats.anflug_forensik_puffer.back().unwrap().at,
            td() + chrono::Duration::seconds(999)
        );
    }

    /// Bahn 36 bei 50°N/8°E, Schwelle auf 300 ft, ILS 3°, TCH 50 ft.
    fn nav_36() -> aeroacars_mqtt::navdata::NavRunway {
        serde_json::from_value(serde_json::json!({
            "designator": "36", "magnetic_course": 360.0, "true_course": 360.0,
            "length_ft": 9000, "width_ft": 148,
            "threshold": {"lat": 50.0, "lon": 8.0, "elev_ft": 300},
            "end": {"lat": 50.03, "lon": 8.0, "elev_ft": 310},
            "ils": {"freq_mhz": 110.1, "course": 360.0, "category": 1},
            "glideslope_angle": 3.0, "tch_ft": 50
        }))
        .unwrap()
    }

    /// Ein Anflug 1000 → 200 ft ueber `push_approach_sample`, die letzte
    /// Probe bei `ende`, `abw_deg` ueber dem 3°-Pfad (vom GPI aus).
    fn anflug_bis(stats: &mut FlightStats, ende: DateTime<Utc>, abw_deg: f64) {
        const M_JE_GRAD: f64 = 6_371_000.0 * std::f64::consts::PI / 180.0;
        let ist = (3.0 + abw_deg).to_radians();
        let gpi = 50.0 / 3.0_f64.to_radians().tan();
        for i in 0..=40 {
            let h = 1000.0 - 20.0 * i as f64;
            let d_m = (h / ist.tan() - gpi) / 3.280_839_895;
            let mut snap = SimSnapshot::default();
            snap.lat = 50.0 - d_m / M_JE_GRAD;
            snap.lon = 8.0;
            snap.altitude_msl_ft = 300.0 + h;
            snap.altitude_agl_ft = h;
            snap.vertical_speed_fpm = -700.0;
            let at = ende - chrono::Duration::seconds(40 - i as i64);
            push_approach_sample(stats, &snap, at);
        }
    }

    /// X-Plane an einem kalten Tag (EDDF, 07.12.2026, −0,5 °C): Der
    /// Hoehenmesser in `altitude_msl_ft` zeigt 6 % mehr Hoehe ueber dem
    /// Platz als wahr. Geflogen wird exakt auf dem 3°-Pfad.
    fn kalter_anflug(stats: &mut FlightStats, mit_wahrer_hoehe: bool) {
        const M_JE_GRAD: f64 = 6_371_000.0 * std::f64::consts::PI / 180.0;
        let gpi = 50.0 / 3.0_f64.to_radians().tan();
        for i in 0..=40 {
            let h = 1000.0 - 20.0 * i as f64;
            let d_m = (h / 3.0_f64.to_radians().tan() - gpi) / 3.280_839_895;
            let mut snap = SimSnapshot::default();
            snap.lat = 50.0 - d_m / M_JE_GRAD;
            snap.lon = 8.0;
            snap.altitude_msl_ft = 300.0 + h * 1.06;
            snap.altitude_true_ft = mit_wahrer_hoehe.then_some(300.0 + h);
            snap.altitude_agl_ft = h;
            snap.vertical_speed_fpm = -700.0;
            push_approach_sample(stats, &snap, td() - chrono::Duration::seconds(50 - i as i64));
        }
    }

    /// Anflug-Puffer und Aufsetz-Abtaster muessen dieselbe Hoehenart
    /// tragen: `abfangen_messen` zieht die eine von der anderen ab.
    #[test]
    fn abtaster_und_anflug_puffer_tragen_beide_die_wahre_hoehe() {
        let mut snap = SimSnapshot::default();
        snap.lat = 50.0;
        snap.lon = 8.0;
        snap.altitude_msl_ft = 1_360.0; // Hoehenmesser, kalter Tag
        snap.altitude_true_ft = Some(1_300.0);
        snap.altitude_agl_ft = 1_000.0;
        snap.vertical_speed_fpm = -700.0;
        let mut stats = FlightStats::default();
        push_approach_sample(&mut stats, &snap, td());
        assert_eq!(stats.approach_buffer.back().unwrap().msl_ft, 1_300.0);
        assert_eq!(abtast_probe(&snap, td()).msl_ft, 1_300.0);
        // Ohne wahre Hoehe (MSFS, alter Plugin-Stand): beide wie bisher.
        snap.altitude_true_ft = None;
        push_approach_sample(&mut stats, &snap, td() + chrono::Duration::seconds(1));
        assert_eq!(stats.approach_buffer.back().unwrap().msl_ft, 1_360.0);
        assert_eq!(abtast_probe(&snap, td()).msl_ft, 1_360.0);
    }

    #[test]
    fn kaltwetter_hoehenmesser_verschiebt_den_gleitpfad_nicht() {
        let mut stats = FlightStats::default();
        stats.runway_nav_geometry = Some(nav_36());
        kalter_anflug(&mut stats, true);
        anflug_forensik_stempeln(&mut stats, None, Some(td()), None);
        let ges = gesamt(&stats);
        assert!(ges.mittel_abs_dots < 0.03, "{}", ges.mittel_abs_dots);

        // Gegenprobe: nur der Hoehenmesser (Stand bis 3.2.6) — der saubere
        // Anflug liegt scheinbar gut einen halben Dot zu hoch.
        let mut stats = FlightStats::default();
        stats.runway_nav_geometry = Some(nav_36());
        kalter_anflug(&mut stats, false);
        anflug_forensik_stempeln(&mut stats, None, Some(td()), None);
        let ges = gesamt(&stats);
        assert!(ges.mittel_abs_dots > 0.4, "{}", ges.mittel_abs_dots);
    }

    /// Nachstellung der gemeldeten Landung: BEL 2615, EDDF 25R,
    /// 07.12.2026, ILS Y (3,2°), echte Proben aus dem Flugprotokoll.
    /// Der Client 3.2.6 speicherte Winkel 3,0° und im Mittel 1,04 Dots
    /// (Gate „mittel“, Abzug). Mit beiden Anlagen in den Navdaten wird
    /// gegen 3,2° gemessen. Der Rest von gut einem halben Dot ist der
    /// Hoehenmesser dieses Protokolls (kalter Tag, es kennt die wahre
    /// Hoehe noch nicht) — den behebt `hoehe_geometrisch_ft`, siehe
    /// `kaltwetter_hoehenmesser_verschiebt_den_gleitpfad_nicht`.
    #[test]
    fn bel2615_eddf_25r_wird_gegen_das_geflogene_ils_gemessen() {
        let daten: serde_json::Value =
            serde_json::from_str(include_str!("../../tests/fixtures/bel2615_eddf25r_anflug.json")).unwrap();
        let apt = |mit_liste: bool| -> aeroacars_mqtt::navdata::NavAirport {
            let mut bahn = serde_json::json!({
                "designator": "25R", "magnetic_course": 246.0, "true_course": 249.575,
                "length_ft": 9186, "width_ft": 148, "surface": "CONC",
                "threshold": {"lat": 50.045825, "lon": 8.53371667, "elev_ft": 351},
                "end": {"lat": 50.03705556, "lon": 8.49707778, "elev_ft": null},
                "displaced_threshold_ft": 0,
                "ils": {"freq_mhz": 111.35, "course": 246.0, "category": 3},
                "glideslope_angle": 3.0, "tch_ft": 51
            });
            if mit_liste {
                bahn["ils_anlagen"] = serde_json::json!([
                    {"freq_mhz": 109.75, "glideslope_angle": 3.2, "ident": "IFWR"},
                    {"freq_mhz": 111.35, "glideslope_angle": 3.0, "ident": "IFNW"}
                ]);
            }
            serde_json::from_value(serde_json::json!({
                "cycle": "2612", "valid_to": "2026-12-24", "icao": "EDDF", "name": "Frankfurt",
                "latitude": 50.0333, "longitude": 8.5706, "elevation_ft": 364, "runways": [bahn]
            }))
            .unwrap()
        };
        let landung = |mit_liste: bool| -> storage::AnflugGleitpfad {
            let apt = apt(mit_liste);
            let mut stats = FlightStats::default();
            for p in daten["proben"].as_array().unwrap() {
                let z = |i: usize| p[i].as_f64().unwrap();
                let mut snap = SimSnapshot::default();
                snap.lat = z(1);
                snap.lon = z(2);
                snap.altitude_msl_ft = z(3);
                snap.altitude_agl_ft = z(4);
                snap.heading_deg_true = z(5) as f32;
                snap.vertical_speed_fpm = -750.0;
                let at = td() - chrono::Duration::milliseconds((z(0) * 1000.0) as i64);
                push_approach_sample(&mut stats, &snap, at);
            }
            stats.landing_at = Some(td());
            stats.runway_nav_geometry = Some(apt.runways[0].clone());
            stats.runway_ils_navigraph = IlsNavigraph::aus(&apt, "25R");
            geflogene_ils_anlage_uebernehmen(&mut stats);
            anflug_forensik_stempeln(&mut stats, None, Some(td()), None);
            stats.anflug_forensik.gleitpfad.clone().expect("Gleitpfad")
        };

        // Stand 3.2.6 (Navdaten ohne Liste): exakt die gespeicherten Werte.
        let alt = landung(false);
        assert_eq!(alt.winkel_deg, Some(3.0));
        let ges = alt.gesamt.unwrap();
        assert!((ges.mittel_abs_dots - 1.04).abs() < 0.02, "{}", ges.mittel_abs_dots);
        assert!((ges.max_dots - 1.29).abs() < 0.02, "{}", ges.max_dots);

        // Mit beiden Anlagen: gemessen gegen das geflogene ILS Y.
        let neu = landung(true);
        assert_eq!(neu.winkel_deg, Some(3.2));
        let ges = neu.gesamt.unwrap();
        assert!((0.4..0.6).contains(&ges.mittel_abs_dots), "{}", ges.mittel_abs_dots);
    }

    fn gesamt(stats: &FlightStats) -> storage::GleitpfadTor {
        let g = stats.anflug_forensik.gleitpfad.clone().expect("Gleitpfad");
        g.gesamt.expect("Werte")
    }

    /// Befund B: Touch-and-Go, 240 s spaeter die Landung. Der erste Anflug
    /// lag 1 Dot zu hoch, der zweite genau auf dem Pfad — er allein zaehlt.
    #[test]
    fn touch_and_go_schneidet_den_vorigen_anflug_ab() {
        let mut stats = FlightStats::default();
        stats.runway_nav_geometry = Some(nav_36());
        anflug_bis(&mut stats, td() - chrono::Duration::seconds(250), 0.35);
        // Wegsteigen nach dem Aufsetzen: die Episode wird zurueckgesetzt.
        clear_approach_stability_and_rollout(&mut stats);
        anflug_bis(&mut stats, td() - chrono::Duration::seconds(10), 0.0);

        anflug_forensik_stempeln(&mut stats, None, Some(td()), None);
        let ges = gesamt(&stats);
        assert!(ges.max_dots.abs() < 0.03, "{}", ges.max_dots);
        assert!(ges.proben <= 41, "nur der zweite Anflug: {}", ges.proben);

        // Gegenprobe: ohne Schnitt mischt sich der erste Anflug hinein.
        stats.anflug_forensik_ab = None;
        anflug_forensik_stempeln(&mut stats, None, Some(td()), None);
        let ges = gesamt(&stats);
        assert!(ges.max_dots > 0.9, "{}", ges.max_dots);
    }

    /// Befund B, Durchstart ohne Bodenberuehrung: `check_go_around` setzt
    /// den Schnitt.
    #[test]
    fn durchstart_schneidet_den_vorigen_anflug_ab() {
        let mut stats = FlightStats::default();
        stats.runway_nav_geometry = Some(nav_36());
        let ga = td() - chrono::Duration::seconds(240);
        anflug_bis(&mut stats, ga - chrono::Duration::seconds(20), 0.35);
        stats.lowest_agl_during_approach_ft = Some(250.0);
        stats.go_around_climb_pending_since = Some(ga - chrono::Duration::seconds(20));
        let mut snap = SimSnapshot::default();
        snap.altitude_agl_ft = 800.0;
        snap.vertical_speed_fpm = 1500.0;
        snap.engines_running = 2;
        snap.on_ground = false;
        let phase = check_go_around(&mut stats, &snap, ga);
        assert_eq!(phase, Some(FlightPhase::Climb));
        assert_eq!(stats.anflug_forensik_ab, Some(ga));

        anflug_bis(&mut stats, td() - chrono::Duration::seconds(10), 0.0);
        anflug_forensik_stempeln(&mut stats, None, Some(td()), None);
        let ges = gesamt(&stats);
        assert!(ges.max_dots.abs() < 0.03, "{}", ges.max_dots);
    }

    #[test]
    fn stempel_rechnet_gegen_die_gelandete_bahn_und_traegt_ins_analyse_json() {
        const M_JE_GRAD: f64 = 6_371_000.0 * std::f64::consts::PI / 180.0;
        let mut stats = FlightStats::default();
        stats.runway_nav_geometry = Some(
            serde_json::from_value(serde_json::json!({
                "designator": "36", "magnetic_course": 360.0, "true_course": 360.0,
                "length_ft": 9000,
                "threshold": {"lat": 50.0, "lon": 8.0, "elev_ft": 300},
                "end": {"lat": 50.03, "lon": 8.0, "elev_ft": 310},
                "ils": {"freq_mhz": 110.1, "course": 360.0, "category": 1},
                "glideslope_angle": 3.0, "tch_ft": 50
            }))
            .unwrap(),
        );
        // Anflug 1 Dot (0,35°) UEBER dem Pfad, 1000 → 200 ft.
        let ist = 3.35_f64.to_radians();
        let gpi = 50.0 / 3.0_f64.to_radians().tan();
        for i in 0..=40 {
            let h = 1000.0 - 20.0 * i as f64;
            let d_m = (h / ist.tan() - gpi) / 3.280_839_895;
            let mut snap = SimSnapshot::default();
            snap.lat = 50.0 - d_m / M_JE_GRAD;
            snap.lon = 8.0;
            snap.altitude_msl_ft = 300.0 + h;
            snap.altitude_agl_ft = h;
            snap.vertical_speed_fpm = -700.0;
            push_approach_sample(
                &mut stats,
                &snap,
                td() - chrono::Duration::seconds(50 - i as i64),
            );
        }
        stats.landing_analysis = Some(serde_json::json!({ "sample_count": 12 }));

        anflug_forensik_stempeln(&mut stats, None, Some(td()), None);

        let g = stats.anflug_forensik.gleitpfad.clone().expect("Gleitpfad");
        assert_eq!(g.quelle, "navigraph_ils");
        let ges = g.gesamt.expect("Werte");
        assert!((ges.max_dots - 1.0).abs() < 0.03, "{}", ges.max_dots);
        let analyse = stats.landing_analysis.as_ref().unwrap();
        assert_eq!(analyse["sample_count"], 12, "Bestand bleibt");
        assert_eq!(analyse["anflug_gleitpfad"]["quelle"], "navigraph_ils");

        // Durchstarten/Touch-and-Go: der naechste Anflug beginnt leer.
        clear_approach_stability_and_rollout(&mut stats);
        assert_eq!(
            stats.anflug_forensik,
            anflug_forensik::AnflugForensik::default()
        );
    }
