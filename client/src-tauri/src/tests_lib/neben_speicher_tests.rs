    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::time::{Duration, Instant};

    fn warte_bis(mut fertig: impl FnMut() -> bool) {
        let ende = Instant::now() + Duration::from_secs(10);
        while !fertig() {
            assert!(Instant::now() < ende, "nicht fertig geworden");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn ruht<T: Send + 'static>(s: &'static NebenSpeicher<T>) -> bool {
        !s.lage.lock().unwrap_or_else(|p| p.into_inner()).laeuft
    }

    /// OCN 1320: Die Platte brauchte 13 s, so lange stand die Aufzeichnung.
    #[test]
    fn stockende_platte_haelt_den_aufrufer_nicht_auf() {
        static S: NebenSpeicher<u32> = NebenSpeicher::neu();
        static FREI: AtomicBool = AtomicBool::new(false);
        static ZUGLEICH: AtomicUsize = AtomicUsize::new(0);
        static GESCHRIEBEN: Mutex<Vec<u32>> = Mutex::new(Vec::new());
        fn schreiben(n: &u32) {
            assert_eq!(ZUGLEICH.fetch_add(1, Ordering::SeqCst), 0, "zwei Faeden zugleich");
            while !FREI.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(1));
            }
            GESCHRIEBEN.lock().unwrap().push(*n);
            ZUGLEICH.fetch_sub(1, Ordering::SeqCst);
        }
        // Kehrt zurueck, obwohl das Schreiben erst danach freigegeben wird.
        S.anstossen(1, schreiben);
        warte_bis(|| ZUGLEICH.load(Ordering::SeqCst) == 1);
        for n in 2..=20 {
            S.anstossen(n, schreiben);
        }
        assert!(GESCHRIEBEN.lock().unwrap().is_empty());
        FREI.store(true, Ordering::SeqCst);
        warte_bis(|| ruht(&S));
        assert_eq!(*GESCHRIEBEN.lock().unwrap(), vec![1, 20], "kein Stau, letzter Stand kommt an");
    }

    #[test]
    fn nach_einer_panik_wird_weiter_gespeichert() {
        static S: NebenSpeicher<bool> = NebenSpeicher::neu();
        static OK: AtomicUsize = AtomicUsize::new(0);
        fn schreiben(panik: &bool) {
            assert!(!*panik, "gewollt");
            OK.fetch_add(1, Ordering::SeqCst);
        }
        S.anstossen(true, schreiben);
        warte_bis(|| ruht(&S));
        S.anstossen(false, schreiben);
        warte_bis(|| ruht(&S));
        assert_eq!(OK.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn flugstand_wird_ausgetauscht_und_laesst_nichts_liegen() {
        let dir = tempfile::tempdir().unwrap();
        let pfad = dir.path().join("active_flight.json");
        flugstand_ersetzen(&pfad, b"alt, laenger").unwrap();
        flugstand_ersetzen(&pfad, b"neu").unwrap();
        assert_eq!(std::fs::read(&pfad).unwrap(), b"neu");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "Nebendatei liegt noch da");
    }

    /// Laesst sich die Nebendatei nicht anlegen, wird wie frueher direkt geschrieben.
    #[test]
    fn ohne_nebendatei_wird_direkt_geschrieben() {
        let dir = tempfile::tempdir().unwrap();
        let pfad = dir.path().join("active_flight.json");
        std::fs::create_dir(pfad.with_extension("json.tmp")).unwrap();
        flugstand_ersetzen(&pfad, b"neu").unwrap();
        assert_eq!(std::fs::read(&pfad).unwrap(), b"neu");
    }

    /// Der Takt der Aufzeichnung und der Sampler warten nicht auf die Platte.
    #[test]
    fn aufzeichnung_speichert_nur_nebenher() {
        let ohne = |s: &str| s.split_whitespace().collect::<String>();
        let sampler = ohne(include_str!("../lib_aufsetz_abtaster.rs"));
        assert!(!sampler.contains("save_active_flight("), "Sampler speichert im eigenen Takt");
        let strom = ohne(include_str!("../lib_positions_streamer.rs"));
        let i = strom.find("takt_uhr.abschnitt(\"persistieren\")").unwrap();
        assert!(strom[..i].ends_with("save_active_flight_nebenher(&app,&flight);}"));
        // Direkt nach dem Aufsetzen und beim Rollen, wo die Szenerie nachkommt.
        assert!(strom.contains("ifnachgeholt{save_active_flight_nebenher(&app,&flight);}"));
        // Der Nachtrag schreibt nur im eigenen Lauf, und zuerst auf die Platte.
        let (vor, nach) = strom.split_once("revision_vor_versand_sichern(&app,&flight);").unwrap();
        assert!(!nach.contains("revision_vor_versand_sichern(&app"), "zweite Stelle im Takt");
        assert!(vor.rsplit(';').next().unwrap().contains("spawn_blocking(move||{"));
        assert_eq!(strom.matches("nachtrag_queue::senden(").count(), 1);
        assert!(nach.contains("nachtrag_queue::senden(&app,&sender,payload)"));
    }

    /// Kommt waehrend des Sendens eine neue Zuordnung, bleibt sie offen.
    #[test]
    fn nachtrag_im_hintergrund_verschluckt_keine_neue_korrektur() {
        let auf = Utc::now();
        let mut st = FlightStats::default();
        st.landing_at = Some(auf);
        st.sampler_touchdown_at = Some(auf);
        st.bahn_revision = 3;
        st.bahn_nachtrag_offen = true;
        let t = aufsetzzeit(&st).unwrap().timestamp_millis();
        nachtrag_vermerken(&mut st, (t, 2));
        assert!(st.bahn_nachtrag_offen, "Revision 3 ist noch nicht unterwegs");
        assert_eq!(st.letzter_nachtrag, Some((t, 2)));
        nachtrag_vermerken(&mut st, (t, 3));
        assert!(!st.bahn_nachtrag_offen);
    }

    /// OCN 1320: Einreichen waehrend der Bahnkorrektur war kein Schreibfehler.
    #[test]
    fn beendeter_flug_meldet_keinen_revisionsfehler() {
        let q = include_str!("../lib_bahn_korrelation.rs");
        let f = q.split("fn revision_vor_versand_sichern(").nth(1).unwrap();
        let bis_fehler = f.split("tracing::error!").next().unwrap();
        assert!(bis_fehler.contains("if !ok && !flight.stop.load(Ordering::Relaxed)"));
    }
