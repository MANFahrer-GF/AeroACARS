    use super::*;

    fn snap(am_boden: bool, gs_kt: f32, triebwerke: u8) -> SimSnapshot {
        SimSnapshot {
            on_ground: am_boden,
            groundspeed_kt: gs_kt,
            engines_running: triebwerke,
            lat: 50.0,
            lon: 8.5,
            ..SimSnapshot::default()
        }
    }

    fn bid_ab(nummer: &str, lat: f64, lon: f64) -> Bid {
        bid(
            nummer,
            &format!(r#", "airline": {{"id": 1, "icao": "GSG", "name": "GSG"}}, "dpt_airport": {{"id": "X", "lat": {lat}, "lon": {lon}}}"#),
        )
    }

    fn bid(nummer: &str, airline: &str) -> Bid {
        serde_json::from_str(&format!(
            r#"{{"id": 1, "user_id": 22, "flight_id": "f1",
                "flight": {{"id": "f1", "flight_number": "{nummer}",
                  "dpt_airport_id": "EDDF", "arr_airport_id": "EDDM"{airline}}}}}"#
        ))
        .expect("Bid-JSON")
    }

    fn t(s: i64) -> DateTime<Utc> {
        DateTime::<Utc>::from_timestamp(1_800_000_000 + s, 0).expect("Zeit")
    }

    /// Rollen: jeder Takt 3 s, Position wandert.
    fn pos(i: i64) -> Option<(f64, f64)> {
        Some((50.0 + i as f64 * 1e-4, 8.5))
    }

    const WACH_T: VergessenLage = VergessenLage::Wach(VergessenStufe::Triebwerke);
    const WACH_R: VergessenLage = VergessenLage::Wach(VergessenStufe::Rollt);

    #[test]
    fn lage_ordnet_jeden_zustand_ein() {
        let kalt = snap(true, 0.0, 0);
        assert_eq!(vergessen_lage(Some(&kalt), true, true, false, true), VergessenLage::Zuruecksetzen);
        assert_eq!(vergessen_lage(None, true, false, false, false), VergessenLage::Zuruecksetzen);
        // Sim beendet, der Adapter haelt noch „Triebwerke an“: kein Flugzeug.
        assert_eq!(vergessen_lage(Some(&snap(true, 12.0, 2)), false, false, false, true), VergessenLage::Zuruecksetzen);
        assert_eq!(vergessen_lage(Some(&kalt), true, false, false, true), VergessenLage::Ruhe);
        let mut pause = snap(true, 0.0, 2);
        pause.paused = true;
        assert_eq!(vergessen_lage(Some(&pause), true, false, false, true), VergessenLage::Warten);
        assert_eq!(vergessen_lage(Some(&snap(true, 0.0, 2)), true, false, true, true), VergessenLage::Warten, "Start unterwegs");
        assert_eq!(vergessen_lage(Some(&snap(true, 0.0, 2)), true, false, false, false), VergessenLage::Warten, "Sim laedt");
        assert_eq!(vergessen_lage(Some(&snap(false, 140.0, 2)), true, false, false, true), VergessenLage::Luft);
        assert_eq!(vergessen_lage(Some(&snap(true, 0.0, 2)), true, false, false, true), WACH_T);
        assert_eq!(vergessen_lage(Some(&snap(true, 5.0, 2)), true, false, false, true), WACH_T, "5 kt gilt noch als Stehen");
        assert_eq!(vergessen_lage(Some(&snap(true, 12.0, 2)), true, false, false, true), WACH_R);
        assert_eq!(vergessen_lage(Some(&snap(true, 8.0, 0)), true, false, false, true), WACH_R, "Pushback mit Schlepper");
    }

    #[test]
    fn triebwerke_melden_einmal_nicht_alle_drei_sekunden() {
        let mut w = VergessenWaechter::default();
        assert_eq!(w.takt(WACH_T, true, pos(0), t(0)), Some(VergessenStufe::Triebwerke));
        for i in 1..100 {
            assert_eq!(w.takt(WACH_T, true, pos(0), t(i * 3)), None, "Takt {i}");
        }
        assert_eq!(w.anstehend(), Some(VergessenStufe::Triebwerke));
    }

    #[test]
    fn rollen_eskaliert_sofort_und_wiederholt_jede_minute() {
        let mut w = VergessenWaechter::default();
        assert_eq!(w.takt(WACH_T, true, pos(0), t(0)), Some(VergessenStufe::Triebwerke));
        assert_eq!(w.takt(WACH_R, true, pos(1), t(3)), Some(VergessenStufe::Rollt));
        let mut meldungen = vec![3];
        for i in 2..=42 {
            if w.takt(WACH_R, true, pos(i), t(i * 3)).is_some() {
                meldungen.push(i * 3);
            }
        }
        assert_eq!(meldungen, vec![3, 63, 123]);
        // Halt am Rollhalt: keine neue Triebwerke-Meldung, nur Rollen wiederholt.
        assert_eq!(w.takt(WACH_T, true, pos(42), t(129)), None);
    }

    #[test]
    fn eingefrorener_schnappschuss_wiederholt_nicht() {
        // Der Wert „rollt mit 15 kt“ bleibt stehen, die Position nicht mehr.
        let mut w = VergessenWaechter::default();
        assert_eq!(w.takt(WACH_R, true, pos(0), t(0)), Some(VergessenStufe::Rollt));
        for i in 1..100 {
            assert_eq!(w.takt(WACH_R, true, pos(0), t(i * 3)), None, "Takt {i}");
        }
    }

    #[test]
    fn erst_beim_rollen_wach_meldet_sofort_rollen() {
        // AeroACARS erst gestartet, als das Flugzeug schon rollt.
        let mut w = VergessenWaechter::default();
        assert_eq!(w.takt(WACH_R, true, pos(0), t(0)), Some(VergessenStufe::Rollt));
        assert_eq!(w.takt(WACH_R, true, pos(1), t(3)), None);
        assert_eq!(w.takt(WACH_R, true, pos(20), t(60)), Some(VergessenStufe::Rollt));
    }

    #[test]
    fn beendeter_sim_loest_keinen_alarm_aus() {
        // Takt fuer Takt wie in der Schleife: Sim weg, Schnappschuss noch da.
        let alt = snap(true, 0.0, 2);
        let mut w = VergessenWaechter::default();
        for i in 0..100 {
            let lage = vergessen_lage(Some(&alt), false, false, false, true);
            assert_eq!(w.takt(lage, true, Some((alt.lat, alt.lon)), t(i * 3)), None);
        }
        assert_eq!(w.anstehend(), None);
    }

    #[test]
    fn ohne_buchung_keine_warnung() {
        let mut w = VergessenWaechter::default();
        for i in 0..50 {
            assert_eq!(w.takt(WACH_R, false, pos(i), t(i * 3)), None);
        }
        assert_eq!(w.anstehend(), None);
        // Buchung taucht auf (Liste neu gelesen) → jetzt meldet er.
        assert!(w.takt(WACH_R, true, pos(51), t(153)).is_some());
    }

    #[test]
    fn stumm_gilt_bis_das_flugzeug_wieder_ruht() {
        let mut w = VergessenWaechter::default();
        assert!(w.takt(WACH_T, true, pos(0), t(0)).is_some());
        w.stumm = true;
        assert_eq!(w.anstehend(), None);
        for i in 1..60 {
            assert_eq!(w.takt(WACH_R, true, pos(i), t(i * 3)), None);
        }
        // Landung, Abstellen: Ruhe. Der naechste Flug warnt wieder.
        assert_eq!(w.takt(VergessenLage::Ruhe, true, pos(60), t(180)), None);
        assert!(!w.stumm);
        assert_eq!(w.takt(WACH_T, true, pos(60), t(183)), Some(VergessenStufe::Triebwerke));
    }

    #[test]
    fn nach_abheben_ohne_flug_schweigt_er_bis_zur_ruhe() {
        let mut w = VergessenWaechter::default();
        assert!(w.takt(WACH_R, true, pos(0), t(0)).is_some());
        assert_eq!(w.takt(VergessenLage::Luft, true, pos(1), t(3)), None);
        assert_eq!(w.anstehend(), None);
        // Nach der Landung rollt er zum Gate: kein Start mehr moeglich, keine Warnung.
        for i in 2..60 {
            assert_eq!(w.takt(WACH_R, true, pos(i), t(i * 3)), None);
        }
        assert_eq!(w.takt(VergessenLage::Ruhe, true, pos(60), t(180)), None);
        assert_eq!(w.takt(WACH_T, true, pos(60), t(183)), Some(VergessenStufe::Triebwerke));
    }

    #[test]
    fn laufender_flug_setzt_alles_zurueck() {
        let mut w = VergessenWaechter::default();
        assert!(w.takt(WACH_T, true, pos(0), t(0)).is_some());
        w.stumm = true;
        assert_eq!(w.takt(VergessenLage::Zuruecksetzen, true, None, t(3)), None);
        assert_eq!(w.anstehend(), None);
        assert!(!w.stumm);
    }

    #[test]
    fn warten_aendert_nichts() {
        let mut w = VergessenWaechter::default();
        assert!(w.takt(WACH_T, true, pos(0), t(0)).is_some());
        assert_eq!(w.takt(VergessenLage::Warten, true, pos(0), t(3)), None);
        assert_eq!(w.takt(WACH_T, true, pos(0), t(6)), None, "keine zweite Triebwerke-Meldung");
    }

    #[test]
    fn flugname_aus_der_einen_buchung() {
        let gsg = r#", "airline": {"id": 1, "icao": "GSG", "name": "German Sky Group"}"#;
        let hier = Some((50.0, 8.5));
        assert_eq!(vergessen_flugname(&[bid("1234", gsg)], hier), Some("GSG1234".into()));
        assert_eq!(vergessen_flugname(&[bid("GSG1234", gsg)], None), Some("GSG1234".into()));
        assert_eq!(vergessen_flugname(&[bid("219", "")], hier), Some("219".into()));
        assert_eq!(vergessen_flugname(&[bid("1", gsg), bid("2", gsg)], hier), None, "kein Abflughafen bekannt");
        assert_eq!(vergessen_flugname(&[], hier), None);
        // Mehrere Buchungen: die, deren Abflughafen hier liegt (≤ 5 km).
        let frankfurt = bid_ab("100", 50.02, 8.5);
        let muenchen = bid_ab("200", 48.35, 11.78);
        assert_eq!(vergessen_flugname(&[muenchen.clone(), frankfurt.clone()], hier), Some("GSG100".into()));
        assert_eq!(vergessen_flugname(&[muenchen.clone(), frankfurt.clone()], None), None);
        assert_eq!(vergessen_flugname(&[muenchen, bid_ab("300", 49.0, 8.5)], hier), None, "keine am Platz");
        assert_eq!(vergessen_flugname(&[frankfurt.clone(), bid_ab("101", 50.01, 8.5)], hier), None, "zwei am Platz");
    }

    #[test]
    fn mitteilung_nennt_flug_und_was_zu_tun_ist() {
        let (titel, text) = vergessen_mitteilung(VergessenStufe::Triebwerke, Some("GSG1234"));
        assert!(titel.contains("nicht gestartet"));
        assert!(text.contains("Flug GSG1234") && text.contains("Flug starten"));
        let (_, text) = vergessen_mitteilung(VergessenStufe::Rollt, None);
        assert!(text.contains("dein gebuchter Flug") && text.contains("in der Luft geht es nicht mehr"));
    }

    #[test]
    fn tonfolge_ist_hoerbar_und_uebersteuert_nicht() {
        let rate = kabinenansagen::ausgabe::CHIME_RATE;
        let p = vergessen_tonfolge(rate);
        let sekunden = p.len() as f64 / f64::from(rate);
        assert!((1.5..2.5).contains(&sekunden), "Dauer {sekunden}");
        let spitze = p.iter().fold(0.0_f32, |m, x| m.max(x.abs()));
        assert!(spitze > 0.2 && spitze < 1.0, "Spitze {spitze}");
        // Sechs Toene: in jedem Tonfenster Pegel, in den Pausen Stille.
        let rms = |von: f64, bis: f64| {
            let s = &p[(von * f64::from(rate)) as usize..(bis * f64::from(rate)) as usize];
            (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt()
        };
        for start in [0.0, 0.2, 0.4, 0.95, 1.15, 1.35] {
            assert!(rms(start, start + 0.05) > 0.05, "Ton bei {start}");
        }
        assert!(rms(0.17, 0.19) < 0.01, "Pause zwischen den Toenen");
    }

    #[test]
    fn waechter_ist_verdrahtet() {
        let lib = include_str!("../lib.rs");
        assert!(lib.contains("include!(\"lib_vergessen_waechter.rs\");"));
        assert!(lib.contains("spawn_vergessen_waechter(app.clone());"));
        assert!(lib.contains("vergessen_waechter_status,") && lib.contains("vergessen_waechter_stumm,"));
    }
