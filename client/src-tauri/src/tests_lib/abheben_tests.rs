    //! Abheben, Start-Hopser und Slew (RYR 7637, EDDN-EGSS, 20.12.2026):
    //! Der erste Start misslang, der Pilot setzte das Flugzeug im Slew-Modus
    //! zurueck auf die Bahn. Daraus wurden ein Aufsetzer mit -3086 fpm, ein
    //! Durchstart und eine 11 min zu fruehe Startzeit. Die Kette laeuft ueber
    //! dieselben Funktionen wie der Abtaster und ueber `step_flight_at`.
    use super::*;
    use aircraft_category::AircraftCategory;

    struct Lauf {
        flight: ActiveFlight,
        t0: DateTime<Utc>,
        vorher: Option<bool>,
        kategorie: AircraftCategory,
        kandidaten: Vec<f64>,
    }

    impl Lauf {
        fn neu(phase: FlightPhase) -> Self {
            let flight = crate::enroute_reconcile_replay_tests::replay_fixture();
            {
                let mut st = flight.stats.lock().unwrap();
                st.phase = phase;
                st.was_on_ground = Some(true);
                st.block_off_at = Some(Utc::now() - chrono::Duration::days(400));
            }
            let t0 = DateTime::parse_from_rfc3339("2026-12-20T12:29:00Z").unwrap().with_timezone(&Utc);
            Self { flight, t0, vorher: None, kategorie: AircraftCategory::FixedWing, kandidaten: Vec::new() }
        }

        /// Ein Messwert: erst der Abtaster, dann die Phasenlogik.
        fn probe(&mut self, now: DateTime<Utc>, snap: &SimSnapshot) {
            {
                let mut st = self.flight.stats.lock().unwrap();
                let luft = sampler_in_air_now(
                    self.kategorie,
                    snap.on_ground,
                    snap.altitude_agl_ft,
                    snap.gear_normal_force_n,
                );
                let (auf, ab) = luft_flanken(&mut self.vorher, luft, snap.slew_mode);
                abheben_fuehren(&mut st, snap, now, ab, luft, self.kategorie, "test");
                if auf && aufsetz_kandidat_zulaessig(&st, snap.paused) {
                    self.kandidaten.push((now - self.t0).num_milliseconds() as f64 / 1000.0);
                }
            }
            step_flight_at(&self.flight, snap, now);
        }

        fn bei(&mut self, s: f64, snap: SimSnapshot) {
            let now = self.t0 + chrono::Duration::milliseconds((s * 1000.0) as i64);
            self.probe(now, &snap);
        }

        fn start_s(&self) -> f64 {
            let st = self.flight.stats.lock().unwrap();
            (st.takeoff_at.expect("kein Abheben") - self.t0).num_milliseconds() as f64 / 1000.0
        }
    }

    /// Flugzeug am Boden (`hoehe` 0) oder in der Luft; AGL am Boden 12 ft.
    fn lage(hoehe_ft: f64, gs_kt: f32, pitch: f32, tank_kg: f32) -> SimSnapshot {
        SimSnapshot {
            lat: 49.4978,
            lon: 11.0870,
            altitude_msl_ft: 1_046.0 + hoehe_ft,
            altitude_agl_ft: 12.0 + hoehe_ft,
            on_ground: hoehe_ft <= 0.0,
            groundspeed_kt: gs_kt,
            indicated_airspeed_kt: gs_kt,
            vertical_speed_fpm: if hoehe_ft > 0.0 { 900.0 } else { 0.0 },
            pitch_deg: pitch,
            fuel_total_kg: tank_kg,
            total_weight_kg: Some(65_909.0 + tank_kg),
            engines_running: 2,
            simulator: Simulator::Msfs2024,
            ..SimSnapshot::default()
        }
    }

    /// Startrolle ab `s`, abgehoben 10 s spaeter mit 6 Grad.
    fn startlauf(l: &mut Lauf, s: f64, tank_kg: f32) {
        for (k, gs) in [35.0, 60.0, 90.0, 120.0, 140.0].into_iter().enumerate() {
            l.bei(s + 2.0 * k as f64, lage(0.0, gs, 0.0, tank_kg));
        }
        l.bei(s + 10.0, lage(3.0, 145.0, 6.0, tank_kg));
    }

    fn steigflug(l: &mut Lauf, s: f64, tank_kg: f32) {
        for k in 1..=12 {
            l.bei(s + k as f64, lage(k as f64 * 60.0, 160.0, 14.0, tank_kg));
        }
    }

    fn slew(mut s: SimSnapshot) -> SimSnapshot {
        s.slew_mode = true;
        s.groundspeed_kt = 0.0;
        s.vertical_speed_fpm = 0.0;
        s
    }

    /// Der Ablauf von RYR 7637, in Sekunden gerafft.
    #[test]
    fn slew_nach_missglueckten_start_ist_kein_aufsetzer() {
        let mut l = Lauf::neu(FlightPhase::TaxiOut);
        startlauf(&mut l, 0.0, 5_883.0);
        l.bei(11.0, lage(0.0, 130.0, 1.0, 5_883.0));
        for (s, h) in [(20.0, 0.0), (21.0, 19.0), (30.0, 72.0), (40.0, 190.0)] {
            l.bei(s, slew(lage(h, 0.0, 0.0, 5_880.0)));
        }
        // Slew kurz aus, in der Luft, dann wieder an.
        l.bei(41.0, lage(221.0, 38.0, 0.0, 5_880.0));
        l.bei(42.0, slew(lage(190.0, 0.0, 0.0, 5_880.0)));
        // Im Slew auf den Boden gesetzt, danach Slew aus.
        for s in [60.0, 61.0, 62.0] {
            l.bei(s, slew(lage(0.0, 0.0, 0.0, 5_880.0)));
        }
        l.bei(63.0, lage(0.0, 0.0, 0.0, 5_880.0));
        startlauf(&mut l, 600.0, 5_997.0);
        steigflug(&mut l, 610.0, 5_997.0);

        assert_eq!(l.kandidaten, Vec::<f64>::new(), "Slew ergibt keinen Aufsetzer");
        assert_eq!(l.start_s(), 610.0, "Startzeit vom echten Abheben");
        let st = l.flight.stats.lock().unwrap();
        assert_eq!(st.phase, FlightPhase::Climb);
        assert_eq!(st.takeoff_fuel_kg, Some(5_997.0));
        assert_eq!(st.takeoff_weight_kg, Some(71_906.0));
        assert_eq!(st.go_around_count, 0);
        assert!(st.touchdown_events.is_empty());
    }

    /// Ein Slew-Aufsetzer auch ausserhalb des Starts nicht: im Anflug
    /// verschoben und abgesetzt.
    #[test]
    fn slew_auf_den_boden_im_anflug_ist_kein_aufsetzer() {
        let mut vorher = Some(true);
        assert_eq!(luft_flanken(&mut vorher, false, true), (false, false));
        // Slew aus, steht am Boden: weiterhin keine Flanke.
        assert_eq!(luft_flanken(&mut vorher, false, false), (false, false));
        // Slew aus in der Luft, dann echte Landung: Flanke.
        assert_eq!(luft_flanken(&mut vorher, true, true), (false, false));
        assert_eq!(luft_flanken(&mut vorher, true, false), (false, false));
        assert_eq!(luft_flanken(&mut vorher, false, false), (true, false));
    }

    /// Hopser ohne Slew, beide Simulatoren: Es zaehlt das letzte Abheben vor
    /// dem Flug, der Hopser ist keine Landung. Der Rollsprit bleibt.
    #[test]
    fn hopser_beim_start_verschiebt_die_startwerte() {
        for sim in [Simulator::Msfs2024, Simulator::XPlane12] {
            let mut l = Lauf::neu(FlightPhase::TaxiOut);
            let mit = |mut s: SimSnapshot| {
                s.simulator = sim;
                if sim == Simulator::XPlane12 {
                    s.gear_normal_force_n = Some(if s.on_ground { 600_000.0 } else { 0.0 });
                }
                s
            };
            l.flight.stats.lock().unwrap().engine_start_fuel_kg = Some(6_100.0);
            for (k, gs) in [35.0, 60.0, 90.0, 120.0].into_iter().enumerate() {
                l.bei(2.0 * k as f64, mit(lage(0.0, gs, 0.0, 5_900.0)));
            }
            l.bei(8.0, mit(lage(4.0, 125.0, 2.0, 5_900.0)));
            l.bei(9.0, mit(lage(60.0, 125.0, 3.0, 5_900.0)));
            l.bei(12.0, mit(lage(0.0, 130.0, 0.5, 5_890.0)));
            l.bei(20.0, mit(lage(0.0, 150.0, 1.0, 5_880.0)));
            l.bei(21.0, mit(lage(3.0, 152.0, 7.0, 5_879.0)));
            steigflug(&mut l, 21.0, 5_879.0);
            assert_eq!(l.kandidaten, Vec::<f64>::new(), "{sim:?}");
            assert_eq!(l.start_s(), 21.0, "{sim:?}");
            let st = l.flight.stats.lock().unwrap();
            assert_eq!(st.takeoff_fuel_kg, Some(5_879.0));
            assert_eq!(st.takeoff_pitch_deg, Some(7.0));
            assert_eq!(st.engine_start_fuel_kg, Some(6_100.0), "Rollsprit bleibt messbar");
        }
    }

    /// Rumpler beim Rollen: Die Startlage kommt vom echten Abheben.
    #[test]
    fn rumpler_beim_rollen_setzt_die_startlage_nicht() {
        let mut l = Lauf::neu(FlightPhase::TaxiOut);
        l.bei(0.0, lage(0.0, 12.0, 0.0, 5_900.0));
        l.bei(1.0, lage(0.2, 12.0, -8.8, 5_900.0));
        l.bei(2.0, lage(0.0, 12.0, 0.0, 5_900.0));
        startlauf(&mut l, 100.0, 5_880.0);
        steigflug(&mut l, 110.0, 5_880.0);
        let st = l.flight.stats.lock().unwrap();
        assert_eq!(st.takeoff_pitch_deg, Some(6.0));
    }

    /// Gegenprobe GSG 309: kurzer Buschflug, der noch in der Startphase
    /// landet (357 ft), bleibt eine Landung.
    #[test]
    fn niedriger_buschflug_bleibt_eine_landung() {
        let mut l = Lauf::neu(FlightPhase::TaxiOut);
        startlauf(&mut l, 0.0, 60.0);
        for k in 0..12 {
            l.bei(20.0 + 5.0 * k as f64, lage(357.0 - 28.0 * k as f64, 70.0, 2.0, 59.0));
        }
        l.bei(82.0, lage(0.0, 60.0, 2.0, 59.0));
        assert_eq!(l.kandidaten, vec![82.0]);
        assert_eq!(l.start_s(), 10.0);
    }

    /// Gegenprobe: Platzrunde unter 500 ft mit Touch-and-Go. Der Aufsetzer
    /// zaehlt, die Startzeit bleibt die erste.
    #[test]
    fn touch_and_go_in_der_startphase_behaelt_die_startzeit() {
        let mut l = Lauf::neu(FlightPhase::TaxiOut);
        startlauf(&mut l, 0.0, 60.0);
        for k in 0..6 {
            l.bei(30.0 + 5.0 * k as f64, lage(300.0 - 45.0 * k as f64, 70.0, 2.0, 59.0));
        }
        l.bei(60.0, lage(0.0, 60.0, 2.0, 59.0));
        l.bei(64.0, lage(3.0, 65.0, 5.0, 59.0));
        l.bei(66.0, lage(0.0, 65.0, 5.0, 59.0));
        l.bei(67.0, lage(3.0, 65.0, 5.0, 59.0));
        assert_eq!(l.kandidaten[0], 60.0);
        assert_eq!(l.start_s(), 10.0);
    }

    /// Aufschlag aus 70 ft in der Startphase: bleibt ein Aufsetzer, denn an
    /// ihm haengt die Unfallerkennung (Thomas, 06.12.2026: ab dem Abheben
    /// gilt die Unfallregel). Die Startzeit bleibt die dieses Fluges.
    #[test]
    fn aufschlag_kurz_nach_dem_abheben_bleibt_ein_aufsetzer() {
        for sim in [Simulator::Msfs2024, Simulator::XPlane12] {
            let mut l = Lauf::neu(FlightPhase::TaxiOut);
            let mit = |mut s: SimSnapshot| {
                s.simulator = sim;
                if sim == Simulator::XPlane12 {
                    s.gear_normal_force_n = Some(if s.on_ground { 600_000.0 } else { 0.0 });
                }
                s
            };
            for (k, gs) in [35.0, 60.0, 90.0, 120.0, 140.0].into_iter().enumerate() {
                l.bei(2.0 * k as f64, mit(lage(0.0, gs, 0.0, 5_000.0)));
            }
            for (s, h) in [(10.0, 3.0), (11.0, 30.0), (12.0, 60.0), (13.0, 70.0), (14.0, 45.0)] {
                l.bei(s, mit(lage(h, 145.0, 12.0, 5_000.0)));
            }
            l.bei(15.0, mit(lage(0.0, 120.0, 3.0, 5_000.0)));
            assert_eq!(l.kandidaten, vec![15.0], "{sim:?}");
            assert_eq!(l.start_s(), 10.0, "{sim:?}");
        }
    }

    /// Aus 200 ft im Slew zurueck auf die Bahn: Der Start beginnt neu.
    #[test]
    fn slew_zurueck_auf_die_bahn_beginnt_den_start_neu() {
        let mut l = Lauf::neu(FlightPhase::TaxiOut);
        startlauf(&mut l, 0.0, 5_900.0);
        for (s, h) in [(11.0, 60.0), (12.0, 130.0), (13.0, 200.0)] {
            l.bei(s, lage(h, 150.0, 10.0, 5_900.0));
        }
        l.bei(14.0, slew(lage(200.0, 0.0, 0.0, 5_900.0)));
        l.bei(20.0, slew(lage(0.0, 0.0, 0.0, 5_900.0)));
        l.bei(21.0, lage(0.0, 0.0, 0.0, 5_900.0));
        startlauf(&mut l, 100.0, 5_850.0);
        steigflug(&mut l, 110.0, 5_850.0);
        assert_eq!(l.kandidaten, Vec::<f64>::new());
        assert_eq!(l.start_s(), 110.0);
    }

    /// Slew in der Luft macht aus einem Buschflug keinen Hopser.
    #[test]
    fn slew_in_der_luft_laesst_start_und_landung_stehen() {
        let mut l = Lauf::neu(FlightPhase::TaxiOut);
        startlauf(&mut l, 0.0, 60.0);
        for k in 0..12 {
            l.bei(20.0 + 5.0 * k as f64, lage(357.0 - 28.0 * k as f64, 70.0, 2.0, 59.0));
            if k == 2 {
                l.bei(32.0, slew(lage(300.0, 0.0, 0.0, 59.0)));
            }
        }
        l.bei(82.0, lage(0.0, 60.0, 2.0, 59.0));
        l.bei(86.0, lage(3.0, 65.0, 5.0, 59.0));
        assert_eq!(l.kandidaten, vec![82.0]);
        assert_eq!(l.start_s(), 10.0);
    }

    /// Buschflug landet noch in der Startphase, der Pilot schiebt im Slew zum
    /// Stand: Der Flug kommt trotzdem an (Pruefbefund 22.12.2026).
    #[test]
    fn slew_am_boden_nach_der_landung_verhindert_arrived_nicht() {
        for mit_slew in [false, true] {
            let mut l = Lauf::neu(FlightPhase::TaxiOut);
            startlauf(&mut l, 0.0, 60.0);
            for k in 0..12 {
                l.bei(20.0 + 5.0 * k as f64, lage(357.0 - 28.0 * k as f64, 70.0, 2.0, 59.0));
            }
            l.bei(82.0, lage(0.0, 60.0, 2.0, 59.0));
            l.bei(120.0, lage(0.0, 0.0, 0.0, 59.0));
            if mit_slew {
                l.bei(125.0, slew(lage(0.0, 0.0, 0.0, 59.0)));
            }
            for k in 0..100 {
                let mut s = lage(0.0, 0.0, 0.0, 59.0);
                s.engines_running = 0;
                s.parking_brake = true;
                l.bei(130.0 + 3.0 * k as f64, s);
            }
            let st = l.flight.stats.lock().unwrap();
            assert!(st.was_airborne, "Slew {mit_slew}");
            assert_eq!(st.phase, FlightPhase::Arrived, "Slew {mit_slew}");
        }
    }

    /// Die im Slew gewonnene Hoehe zaehlt nach dem Absetzen nicht mehr: Ein
    /// Hopser danach waere sonst ein Aufsetzer (auch bei RYR 7637).
    #[test]
    fn hopser_nach_slew_ist_kein_aufsetzer() {
        let mut l = Lauf::neu(FlightPhase::TaxiOut);
        startlauf(&mut l, 0.0, 5_900.0);
        l.bei(11.0, lage(0.0, 130.0, 1.0, 5_900.0));
        for (s, h) in [(20.0, 60.0), (21.0, 120.0), (22.0, 190.0), (30.0, 0.0)] {
            l.bei(s, slew(lage(h, 0.0, 0.0, 5_900.0)));
        }
        l.bei(31.0, lage(0.0, 0.0, 0.0, 5_900.0));
        startlauf(&mut l, 100.0, 5_850.0);
        l.bei(111.0, lage(0.0, 145.0, 1.0, 5_850.0));
        l.bei(113.0, lage(3.0, 150.0, 7.0, 5_849.0));
        steigflug(&mut l, 113.0, 5_849.0);
        assert_eq!(l.kandidaten, Vec::<f64>::new());
        assert_eq!(l.start_s(), 113.0);
    }

    /// Weiterflug nach Sim-Neustart: Abflugzeit des ersten Starts bleibt,
    /// auch wenn das Flugzeug beim zweiten Start nachfedert.
    #[test]
    fn weiterflug_behaelt_die_abflugzeit() {
        let mut l = Lauf::neu(FlightPhase::Takeoff);
        let erster = l.t0 - chrono::Duration::hours(2);
        l.flight.stats.lock().unwrap().takeoff_at = Some(erster);
        l.bei(0.0, lage(0.0, 140.0, 0.0, 5_000.0));
        l.bei(1.0, lage(3.0, 145.0, 6.0, 5_000.0));
        l.bei(2.0, lage(0.0, 145.0, 6.0, 5_000.0));
        l.bei(3.0, lage(3.0, 145.0, 6.0, 5_000.0));
        assert_eq!(l.flight.stats.lock().unwrap().takeoff_at, Some(erster));
        // Auch nicht, wenn er danach im Slew auf die Bahn zuruecksetzt.
        l.bei(4.0, slew(lage(40.0, 0.0, 0.0, 5_000.0)));
        l.bei(5.0, slew(lage(0.0, 0.0, 0.0, 5_000.0)));
        l.bei(6.0, lage(0.0, 140.0, 0.0, 5_000.0));
        l.bei(7.0, lage(3.0, 145.0, 6.0, 5_000.0));
        let st = l.flight.stats.lock().unwrap();
        assert_eq!(st.takeoff_at, Some(erster));
        assert_eq!(st.takeoff_fuel_kg, None);
    }

    #[derive(serde::Deserialize)]
    struct Start {
        id: String,
        sim: Option<String>,
        icao: Option<String>,
        ab_ms: i64,
        ab_l_ms: i64,
        #[allow(clippy::type_complexity)]
        proben: Vec<(
            i64, bool, f64, f64, f32, f32, f32, f32, f32, f32, Option<f32>, bool, bool, Option<f32>, f64, f64,
        )>,
    }

    /// 18 echte Starts aus den Flugprotokollen (MSFS und X-Plane): acht mit
    /// Hopser oder Slew, acht mit damals falscher Startlage, zwei unauffaellige.
    /// Bei zYmQZnRyz8l94GDd hob der Pilot das Flugzeug danach im Slew in die
    /// Luft; dort gilt das letzte Abheben aus eigener Kraft. Die Rumpler beim
    /// Rollen fallen zwischen die Protokollproben (3 s), sie stellt
    /// `rumpler_beim_rollen_setzt_die_startlage_nicht` nach.
    /// `STARTS_BESTAND` nimmt einen groesseren Bestand.
    #[test]
    fn echte_starts_tragen_ihr_eigenes_abheben() {
        let json = match std::env::var("STARTS_BESTAND") {
            Ok(p) => std::fs::read_to_string(p).expect("Bestand lesbar"),
            Err(_) => include_str!("../../tests/fixtures/starts_bestand.json").to_string(),
        };
        let starts: Vec<Start> = serde_json::from_str(&json).expect("Bestand gueltig");
        let mut daneben = Vec::new();
        for s in &starts {
            let sim = match s.sim.as_deref() {
                Some("Msfs2020") => Simulator::Msfs2020,
                Some("XPlane12") => Simulator::XPlane12,
                Some("XPlane11") => Simulator::XPlane11,
                _ => Simulator::Msfs2024,
            };
            let mut l = Lauf::neu(FlightPhase::TaxiOut);
            l.kategorie = aircraft_category::resolve_category(s.icao.as_deref(), None, None, None, None);
            let mut nick = (f32::MAX, f32::MIN);
            for p in &s.proben {
                let snap = SimSnapshot {
                    on_ground: p.1,
                    altitude_agl_ft: p.2,
                    altitude_msl_ft: p.3,
                    groundspeed_kt: p.4,
                    indicated_airspeed_kt: p.5,
                    vertical_speed_fpm: p.6,
                    pitch_deg: p.7,
                    bank_deg: p.8,
                    fuel_total_kg: p.9,
                    total_weight_kg: p.10,
                    slew_mode: p.11,
                    paused: p.12,
                    gear_normal_force_n: p.13,
                    lat: p.14,
                    lon: p.15,
                    engines_running: 2,
                    simulator: sim,
                    ..SimSnapshot::default()
                };
                // Ein Takt Luft fuer die Radkraft, die vor `on_ground` abfaellt.
                if (s.ab_l_ms - 3_100..=s.ab_ms).contains(&p.0) {
                    nick = (nick.0.min(p.7), nick.1.max(p.7));
                }
                l.probe(DateTime::from_timestamp_millis(p.0).unwrap(), &snap);
            }
            let st = l.flight.stats.lock().unwrap();
            let zeit = st.takeoff_at.map(|t| t.timestamp_millis());
            let zeit_ok = zeit.is_some_and(|t| (s.ab_l_ms - 3_100..=s.ab_ms + 3_100).contains(&t));
            let lage_ok = st.takeoff_pitch_deg.is_some_and(|p| p >= nick.0 - 0.1 && p <= nick.1 + 0.1);
            if !zeit_ok || !lage_ok || !l.kandidaten.is_empty() {
                daneben.push(format!(
                    "{} {:?} Zeit {:?} s, Nick {:?} statt {:.1}..{:.1}, Aufsetzer {}",
                    s.id,
                    sim,
                    zeit.map(|t| (t - s.ab_ms) / 1000),
                    st.takeoff_pitch_deg,
                    nick.0,
                    nick.1,
                    l.kandidaten.len()
                ));
            }
        }
        eprintln!("{} Starts, daneben {}: {:#?}", starts.len(), daneben.len(), daneben.iter().take(40).collect::<Vec<_>>());
        assert!(daneben.len() * 200 <= starts.len(), "{} von {} Starts daneben", daneben.len(), starts.len());
    }
