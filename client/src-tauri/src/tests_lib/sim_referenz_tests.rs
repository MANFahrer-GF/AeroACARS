    //! Simulatorwert der Aufsetz-Sinkrate gehoert zur Landung, nicht zum
    //! ersten Aufsetzen des Flugs (GSG 30, UUWW 22.12.2026).
    use super::*;

    /// Spielt `(Sekunde, am Boden, Simulatorwert)` durch die Fuehrung, mit dem
    /// 5-s-Puffer des Abtasters. Liefert den Stand am Ende.
    fn spielen(stats: &mut FlightStats, verlauf: &[(f64, bool, Option<f32>)]) {
        spielen_im_takt(stats, verlauf, 0.1);
    }

    fn spielen_im_takt(stats: &mut FlightStats, verlauf: &[(f64, bool, Option<f32>)], takt_s: f64) {
        let t0 = DateTime::parse_from_rfc3339("2026-12-22T15:00:00Z").unwrap().with_timezone(&Utc);
        let ende = verlauf.last().unwrap().0;
        let mut t = verlauf[0].0;
        while t <= ende {
            let &(_, on_ground, touchdown_vs_fpm) = verlauf.iter().rev().find(|v| v.0 <= t + 1e-6).unwrap();
            let now = t0 + chrono::Duration::milliseconds((t * 1000.0).round() as i64);
            let snap = SimSnapshot { on_ground, touchdown_vs_fpm, simulator: Simulator::Msfs2024, ..SimSnapshot::default() };
            sim_referenz_fuehren(stats, &snap, now);
            stats.snapshot_buffer.push_back(abtast_probe(&snap, now));
            while stats.snapshot_buffer.front().is_some_and(|s| s.at < now - chrono::Duration::seconds(5)) {
                stats.snapshot_buffer.pop_front();
            }
            t += takt_s;
        }
    }

    /// Echter Ablauf GSG 30: erstes Aufsetzen −671, Platzrunde, Landung −85.
    #[test]
    fn nach_der_platzrunde_zaehlt_die_landung() {
        let mut st = FlightStats::default();
        spielen(&mut st, &[(0.0, false, Some(-411.0)), (10.0, true, Some(-671.0)), (10.6, false, Some(-671.0)), (12.0, false, Some(-671.0))]);
        assert_eq!(st.landing_sim_referenz_fpm, Some(-671.0), "Gegenprobe: der erste Aufsetzer hat seinen Wert");
        let mut st = FlightStats::default();
        spielen(
            &mut st,
            &[(0.0, false, Some(-411.0)), (10.0, true, Some(-671.0)), (10.6, false, Some(-671.0)), (230.0, true, Some(-85.0)), (233.7, true, Some(-109.0)), (240.0, true, Some(-109.0))],
        );
        assert_eq!(st.landing_sim_referenz_fpm, Some(-85.0));
    }

    /// KLM 1803 (EDDL): −150 beim Aufsetzen, −19 beim Nachhopser.
    #[test]
    fn nachhopser_ersetzt_den_ersten_kontakt_nicht() {
        let mut st = FlightStats::default();
        spielen(&mut st, &[(0.0, false, None), (10.0, true, Some(-150.0)), (10.5, false, Some(-150.0)), (10.8, true, Some(-19.0)), (14.0, true, Some(-95.0))]);
        assert_eq!(st.landing_sim_referenz_fpm, Some(-150.0));
    }

    /// MSFS setzt den Wert teils erst Sekunden nach dem Kontakt; bis dahin
    /// steht der alte da (EWG 995). Kommt nichts, bleibt das Feld leer.
    #[test]
    fn verspaeteter_wert_zaehlt_ein_alter_nie() {
        let mut st = FlightStats::default();
        spielen(&mut st, &[(0.0, false, Some(-775.0)), (10.0, true, Some(-775.0)), (13.0, true, Some(-402.0)), (15.0, true, Some(-402.0))]);
        assert_eq!(st.landing_sim_referenz_fpm, Some(-402.0));
        // Auch bei Takten, deren aelteste Pufferprobe juenger als 5 s ist.
        for takt_s in [0.02, 0.03, 0.1, 0.13, 0.7] {
            let mut st = FlightStats::default();
            spielen_im_takt(&mut st, &[(0.0, false, Some(-775.0)), (10.0, true, Some(-775.0)), (40.0, true, Some(-30.0)), (50.0, true, Some(-30.0))], takt_s);
            assert_eq!(st.landing_sim_referenz_fpm, None, "Bodenwelle beim Rollen ist kein Aufsetzwert (Takt {takt_s} s)");
        }
    }

    /// Durchstart: Der Wert bleibt, bis die Auswertung des Aufsetzers steht.
    #[test]
    fn durchstart_behaelt_den_wert_bis_zur_auswertung() {
        let verlauf = [(0.0, false, Some(-100.0)), (10.0, true, Some(-300.0)), (12.0, false, Some(-300.0)), (19.0, false, Some(-300.0))];
        let mut st = FlightStats { sampler_touchdown_at: Some(Utc::now()), ..Default::default() };
        spielen(&mut st, &verlauf);
        assert_eq!(st.landing_sim_referenz_fpm, Some(-300.0));
        st.touchdown_window_dumped_at = Some(Utc::now());
        spielen(&mut st, &[(20.0, false, Some(-300.0)), (30.0, false, Some(-300.0))]);
        assert_eq!(st.landing_sim_referenz_fpm, None);
    }
