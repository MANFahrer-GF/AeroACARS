    //! Landeepisode (Konzept `docs/konzept-landeepisode-mehrfachkontakt.md`,
    //! EPWA KgJV 06.12.2026): Michels E195 setzte bei −1.300 fpm / 6,3 g auf,
    //! prallte 5,4 ft hoch, setzte 2,25 s später mit −324 fpm wieder auf und
    //! hopste noch zweimal. Gewertet wurde nur der zweite Kontakt (Score 30).
    //! Diese Tests rechnen das echte Aufsetzfenster aus dem Flugprotokoll nach.
    use super::*;
    use crate::touchdown_v2::{
        compute_impact_frame, ist_episodenkontakt, validate_candidate, FalseEdgeReason,
        TdCandidate, ValidationResult,
    };
    use aircraft_category::AircraftCategory;

    /// Bodenhöhe aus Michels Diagnose-Log (`tiefflug_grenze_ft=5.125`).
    const KGJV_BODENHOEHE_FT: f32 = 0.125;

    fn kgjv() -> Vec<TouchdownWindowSample> {
        use std::io::Read;
        let pfad = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/kgjv_epwa_touchdown_window.json.gz");
        let mut text = String::new();
        flate2::read::GzDecoder::new(std::fs::File::open(pfad).unwrap())
            .read_to_string(&mut text)
            .unwrap();
        serde_json::from_str(&text).unwrap()
    }

    fn zeit(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    /// Erster Kontakt (hart) und zweiter Kontakt (bisher gewertet).
    fn kontakt_1() -> DateTime<Utc> {
        zeit("2026-12-06T14:50:58.093702Z")
    }
    fn kontakt_2() -> DateTime<Utc> {
        zeit("2026-12-06T14:51:00.341966Z")
    }

    /// Was der Abtaster 1,1 s nach dem Kandidaten im 5-s-Puffer sieht.
    fn validieren(samples: &[TouchdownWindowSample], kante: DateTime<Utc>) -> ValidationResult {
        let ende = kante + chrono::Duration::milliseconds(1100);
        let puffer: Vec<TouchdownWindowSample> = samples
            .iter()
            .filter(|s| s.at <= ende && s.at >= ende - chrono::Duration::seconds(5))
            .copied()
            .collect();
        let idx = puffer.iter().position(|s| s.at >= kante).unwrap();
        let c = &puffer[idx];
        let cand = TdCandidate {
            edge_sample_index: idx,
            edge_at: c.at,
            edge_agl_ft: c.agl_ft,
            edge_vs_fpm: c.vs_fpm,
            edge_gear_force_n: c.gear_normal_force_n,
            edge_g_force: c.g_force,
            edge_total_weight_kg: c.total_weight_kg,
        };
        let impact = compute_impact_frame(&puffer, c.at).map(|r| r.impact_vs_fpm).unwrap_or(0.0);
        validate_candidate(
            &cand,
            &puffer,
            SimKind::XPlane12,
            impact,
            AircraftCategory::FixedWing,
            Some(KGJV_BODENHOEHE_FT),
        )
    }

    /// L1/L11: Der harte Erstkontakt fällt nur an der Tiefflug-Dauer durch
    /// (er prallte ab), heißt jetzt auch so und wird als Episodenkontakt
    /// gemerkt. Der zweite Kontakt validiert wie im Flug.
    #[test]
    fn kgjv_erstkontakt_wird_gemerkt_zweiter_validiert() {
        let s = kgjv();
        match validieren(&s, kontakt_1()) {
            ValidationResult::FalseEdge { reason, result } => {
                assert!(matches!(reason, FalseEdgeReason::LowAglPersistenceFailed), "Grund {reason:?}");
                assert!(result.gear_force_pass, "Fahrwerkskraft bestanden");
                assert!(ist_episodenkontakt(SimKind::XPlane12, reason, &result));
            }
            andere => panic!("Erstkontakt sollte verworfen werden, war {andere:?}"),
        }
        assert!(matches!(validieren(&s, kontakt_2()), ValidationResult::Validated { .. }));
    }

    /// L2: Phantomschutz. Ein Streifschuss (Sinkrate nicht negativ) und „zu
    /// wenig Daten“ werden nie gemerkt.
    #[test]
    fn streifschuss_und_datenmangel_sind_kein_episodenkontakt() {
        let s = kgjv();
        let ValidationResult::FalseEdge { mut result, .. } = validieren(&s, kontakt_1()) else {
            panic!("Erstkontakt verworfen erwartet");
        };
        assert!(ist_episodenkontakt(SimKind::XPlane12, FalseEdgeReason::LowAglPersistenceFailed, &result));
        assert!(!ist_episodenkontakt(SimKind::XPlane12, FalseEdgeReason::InsufficientTelemetry, &result));
        result.vs_negative_pass = false;
        assert!(!ist_episodenkontakt(SimKind::XPlane12, FalseEdgeReason::VsNotNegative, &result));
        result.vs_negative_pass = true;
        result.gear_force_pass = false;
        assert!(!ist_episodenkontakt(SimKind::XPlane12, FalseEdgeReason::GearForceBelowThreshold, &result));
    }

    /// L4/L5/L6/L10: Mit dem Anker auf dem ersten Kontakt misst die Analyse
    /// den harten Aufprall, zählt beide Hopser im Fenster und führt die drei
    /// Kontakte; der härteste ist der erste.
    #[test]
    fn kgjv_analyse_ab_erstem_kontakt() {
        let s = kgjv();
        // Wie im Abtaster: Anker = erster Kontakt, bestaetigt = zweiter (nicht doppelt gezaehlt).
        let a = compute_landing_analysis_episode(None, &s, kontakt_1(), Some(kontakt_2()), Simulator::XPlane12, None);
        let vs = a["vs_at_edge_fpm"].as_f64().unwrap();
        assert!((-1330.0..=-1240.0).contains(&vs), "Aufprall des Erstkontakts, nicht {vs}");
        let kontakte = a["kontakte"].as_array().unwrap();
        // Quelle der Anzeige-Fixtures (vitest, Demo): genau diese Liste.
        println!("KGJV_KONTAKTE {}", serde_json::Value::Array(kontakte.clone()));
        assert_eq!(kontakte.len(), 3, "{kontakte:?}");
        assert_eq!(a["haertester_kontakt_index"], 0);
        assert_eq!(a["vs_haertester_kontakt_fpm"].as_f64().unwrap(), vs);
        // Zweiter Kontakt bei +2,25 s mit der weichen Sinkrate von damals.
        let t2 = kontakte[1]["t_ms"].as_i64().unwrap();
        assert!((2200..=2300).contains(&t2), "t {t2}");
        let vs2 = kontakte[1]["vs_fpm"].as_f64().unwrap();
        assert!((-420.0..=-250.0).contains(&vs2), "zweiter Kontakt {vs2}");
        // D2/D4: Weg ab Kontakt 1. 2,25 s bei rund 130 kt sind etwa 150 m.
        let w: Vec<f64> = kontakte.iter().map(|k| k["strecke_m"].as_f64().unwrap()).collect();
        assert_eq!(w[0], 0.0);
        assert!((120.0..=180.0).contains(&w[1]), "Weg bis Kontakt 2: {w:?}");
        assert!(w[2] > w[1], "Weg waechst: {w:?}");
        // Hopser über der Bodenhöhe des Flugzeugs: 5,4 ft und 7,9 ft roh.
        assert_eq!(a["bounce_count"], 2, "Hopser im Fenster");
        let h1 = kontakte[0]["hopser_danach_ft"].as_f64().unwrap();
        assert!((5.0..=6.5).contains(&h1), "erster Hopser {h1}");
        // G des härtesten Kontakts (EMA, Referenz unverändert roh 6,28).
        assert!(a["scored_g"].as_f64().unwrap() > 3.0, "G {}", a["scored_g"]);
        assert!(a["peak_g_post_500ms"].as_f64().unwrap() > 6.0, "rohe Spitze {}", a["peak_g_post_500ms"]);
    }

    /// Gegenprobe (Mutation L5): Steht der Anker wie bisher auf dem zweiten
    /// Kontakt, sieht die Analyse den harten Aufprall nicht. Genau das war der
    /// Fehler (Score 30 statt 0).
    #[test]
    fn kgjv_alter_anker_sieht_den_aufprall_nicht() {
        let s = kgjv();
        let a = compute_landing_analysis(&s, kontakt_2(), Simulator::XPlane12, None);
        let vs = a["vs_haertester_kontakt_fpm"].as_f64().unwrap();
        assert!(vs > -500.0, "ab dem zweiten Kontakt bleibt es weich: {vs}");
    }

    /// L5: Der härteste Kontakt ist das Minimum über alle Kontakte (hier mit
    /// dem Anker auf dem zweiten Kontakt: zweiter und dritter Kontakt).
    #[test]
    fn haertester_kontakt_ist_das_minimum_der_kontakte() {
        let s = kgjv();
        let a = compute_landing_analysis(&s, kontakt_2(), Simulator::XPlane12, None);
        let kontakte = a["kontakte"].as_array().unwrap();
        assert_eq!(kontakte.len(), 2, "{kontakte:?}");
        let min = kontakte
            .iter()
            .filter_map(|k| k["vs_fpm"].as_f64())
            .fold(f64::INFINITY, f64::min);
        assert_eq!(a["vs_haertester_kontakt_fpm"].as_f64().unwrap(), min);
        let idx = a["haertester_kontakt_index"].as_u64().unwrap() as usize;
        assert_eq!(kontakte[idx]["vs_fpm"].as_f64().unwrap(), min);
    }

    /// L3: Normale Landung schliesst wie bisher nach 10 s; ein Luftmoment
    /// verlängert bis 5 s Ruhe; 60 s sind die Obergrenze; Wegsteigen sofort.
    #[test]
    fn episodenende() {
        let fenster = crate::grenzwerte::grenzwerte().landung.touchdown_post_window_ms.wert;
        assert!(landeepisode_dump_faellig(fenster, fenster, 0.0, true), "Normalfall nach 10 s");
        assert!(!landeepisode_dump_faellig(fenster - 1, fenster, 0.0, true));
        // KgJV: letzter Luftmoment bei +21,7 s → bei +24 s noch offen.
        assert!(!landeepisode_dump_faellig(24_000, 2_300, 0.0, true));
        assert!(landeepisode_dump_faellig(26_700, EPISODE_BODEN_RUHE_MS, 0.0, true));
        assert!(landeepisode_dump_faellig(EPISODE_MAX_MS, 0, 10.0, false), "Obergrenze");
        let tg = crate::grenzwerte::grenzwerte().phasen_kern.touch_and_go_agl_threshold_ft.wert;
        assert!(landeepisode_dump_faellig(1_000, 0, tg + 1.0, false), "Touch-and-Go");
        // Alte Bedingung unverändert.
        assert_eq!(touchdown_dump_faellig(fenster, 0.0, true), true);
    }

    /// L3: Die Rückfall-Wartezeit der Phasenlogik verschiebt sich um die
    /// Verlängerung, ohne Luftmoment bleibt sie die Zeit seit dem Aufsetzen.
    #[test]
    fn rueckfall_wartet_auf_das_verlaengerte_fenster() {
        let td = kontakt_1();
        let mut stats = FlightStats::new();
        stats.sampler_touchdown_at = Some(td);
        let jetzt = td + chrono::Duration::milliseconds(13_000);
        assert_eq!(sampler_dump_wartezeit_ms(&stats, jetzt), Some(13_000));
        // Luftmoment bei +21,7 s: Dump fällig bei +26,7 s, Rückfall erst 2 s später.
        stats.episode_letzter_luftmoment = Some(td + chrono::Duration::milliseconds(21_700));
        let faellig = td + chrono::Duration::milliseconds(26_700);
        assert!(sampler_dump_wartezeit_ms(&stats, faellig).unwrap() < SAMPLER_DUMP_WAIT_TIMEOUT_MS);
        let spaeter = faellig + chrono::Duration::milliseconds(2_000);
        assert!(sampler_dump_wartezeit_ms(&stats, spaeter).unwrap() >= SAMPLER_DUMP_WAIT_TIMEOUT_MS);
    }

    /// L2: Ein gemerkter Kontakt verfällt beim Wegsteigen und nach 60 s.
    #[test]
    fn gemerkter_kontakt_verfaellt() {
        let k = kontakt_1();
        assert!(!episodenkontakt_verfallen(k, k + chrono::Duration::seconds(30), 8.0, false));
        assert!(episodenkontakt_verfallen(k, k + chrono::Duration::seconds(61), 0.0, true));
        let tg = crate::grenzwerte::grenzwerte().phasen_kern.touch_and_go_agl_threshold_ft.wert;
        assert!(episodenkontakt_verfallen(k, k + chrono::Duration::seconds(5), tg + 1.0, false));
    }

    /// Korpuslauf (Konzept Kap. 6.2, nicht im normalen Lauf): rechnet jedes
    /// Aufsetzfenster eines Auszugs alt (Anker = gespeicherte Kante) und neu
    /// (Anker = frühester abgeprallter Kontakt mit Aufprallbeweis davor,
    /// härtester Kontakt) und schreibt jede Landung, die sich ändert.
    ///   LANDEEPISODE_KORPUS=<auszug.jsonl.gz> cargo test --lib landeepisode_korpus -- --ignored --nocapture
    #[test]
    #[ignore]
    fn landeepisode_korpus() {
        use std::io::BufRead;
        let pfad = std::env::var("LANDEEPISODE_KORPUS").expect("LANDEEPISODE_KORPUS");
        let ein = std::io::BufReader::new(flate2::read::GzDecoder::new(std::fs::File::open(pfad).unwrap()));
        let (mut gesamt, mut geaendert) = (0, 0);
        for zeile in ein.lines() {
            let z: serde_json::Value = serde_json::from_str(&zeile.unwrap()).unwrap();
            let Ok(samples) = serde_json::from_value::<Vec<TouchdownWindowSample>>(z["p"].clone()) else { continue };
            let (simkind, simulator) = match z["sim"].as_str() {
                Some("XPlane12") => (SimKind::XPlane12, Simulator::XPlane12),
                Some("XPlane11") => (SimKind::XPlane11, Simulator::XPlane11),
                Some("Msfs2020") => (SimKind::Msfs2020, Simulator::Msfs2020),
                _ => (SimKind::Msfs2024, Simulator::Msfs2024),
            };
            let Ok(kante) = DateTime::parse_from_rfc3339(z["edge_at"].as_str().unwrap_or("")) else { continue };
            let kante = kante.with_timezone(&Utc);
            gesamt += 1;
            // Luft→Boden-Wechsel vor der Kante, frühester zuerst.
            let mut anker = kante;
            for w in samples.windows(2) {
                if w[1].at >= kante {
                    break;
                }
                if w[0].on_ground || !w[1].on_ground {
                    continue;
                }
                let t = w[1].at;
                let ende = t + chrono::Duration::milliseconds(1100);
                let puffer: Vec<TouchdownWindowSample> = samples
                    .iter()
                    .filter(|s| s.at <= ende && s.at >= ende - chrono::Duration::seconds(5))
                    .copied()
                    .collect();
                let idx = puffer.iter().position(|s| s.at >= t).unwrap();
                let c = &puffer[idx];
                let cand = TdCandidate {
                    edge_sample_index: idx,
                    edge_at: c.at,
                    edge_agl_ft: c.agl_ft,
                    edge_vs_fpm: c.vs_fpm,
                    edge_gear_force_n: c.gear_normal_force_n,
                    edge_g_force: c.g_force,
                    edge_total_weight_kg: c.total_weight_kg,
                };
                let impact = compute_impact_frame(&puffer, c.at).map(|r| r.impact_vs_fpm).unwrap_or(0.0);
                let v = validate_candidate(&cand, &puffer, simkind, impact, AircraftCategory::FixedWing, None);
                if let ValidationResult::FalseEdge { reason, result } = v {
                    if ist_episodenkontakt(simkind, reason, &result) {
                        anker = t;
                        break;
                    }
                }
            }
            let alt = compute_landing_analysis(&samples, kante, simulator, None);
            let bestaetigt = (anker != kante).then_some(kante);
            let neu = compute_landing_analysis_episode(None, &samples, anker, bestaetigt, simulator, None);
            let f = |a: &serde_json::Value, k: &str| a[k].as_f64().unwrap_or(f64::NAN);
            let vs_alt = f(&alt, "vs_at_edge_fpm");
            let vs_neu = f(&neu, "vs_haertester_kontakt_fpm");
            let b_alt = alt["bounce_count"].as_u64().unwrap_or(0);
            let b_neu = neu["bounce_count"].as_u64().unwrap_or(0);
            let g_alt = f(&alt, "scored_g");
            let g_neu = f(&neu, "scored_g");
            let anders = anker != kante
                || (vs_alt - vs_neu).abs() > 1.0
                || b_alt != b_neu
                || (g_alt - g_neu).abs() > 0.01;
            if anders {
                geaendert += 1;
                println!(
                    "KORPUS {} {} anker_ms={} vs {:.0}->{:.0} hopser {}->{} g {:.2}->{:.2} kontakte={}",
                    z["log"].as_str().unwrap_or("?"),
                    z["sim"].as_str().unwrap_or("?"),
                    (anker - kante).num_milliseconds(),
                    vs_alt,
                    vs_neu,
                    b_alt,
                    b_neu,
                    g_alt,
                    g_neu,
                    neu["kontakte"].as_array().map_or(0, |k| k.len()),
                );
            }
        }
        println!("KORPUS gesamt={gesamt} geaendert={geaendert}");
    }

    /// Nachrechnung KgJV (nicht im normalen Lauf): die eingereichten Teilnoten
    /// mit Landerate, G und Hopsern der Episode neu.
    ///   KGJV_TEILNOTEN=<sub_scores.json> KGJV_HOPSER=2 cargo test --lib kgjv_nachrechnung -- --ignored --nocapture
    /// (2 Hopser = `bounce_count` der Episode, 3 Kontakte). KGJV_ANALYSE und
    /// KGJV_SUBS sind die Quelle der Berichtigungsdatei (aeroacars-live
    /// recorder/berichtigungen/2606-KgJVojQZoD13W948.json).
    #[test]
    #[ignore]
    fn kgjv_nachrechnung() {
        let roh = std::fs::read_to_string(std::env::var("KGJV_TEILNOTEN").unwrap()).unwrap();
        let mut subs: Vec<landing_scoring::SubScoreEntry> = serde_json::from_str(&roh).unwrap();
        let hopser: u32 = std::env::var("KGJV_HOPSER").unwrap().parse().unwrap();
        let s = kgjv();
        let a = compute_landing_analysis_episode(None, &s, kontakt_1(), Some(kontakt_2()), Simulator::XPlane12, None);
        let vs = a["vs_haertester_kontakt_fpm"].as_f64().unwrap() as f32;
        let g_roh = a["scored_g"].as_f64().unwrap() as f32;
        let g = g_auf_referenzkette(g_roh, Some("xplane"));
        for e in subs.iter_mut() {
            match e.key.as_str() {
                "landing_rate" => *e = landing_scoring::sub_landing_rate::sub_landing_rate(vs),
                "g_force" => *e = landing_scoring::sub_g_force::sub_g_force(g),
                "bounces" => *e = landing_scoring::sub_bounces::sub_bounces_mit_leichten(hopser, Some(0)),
                _ => {}
            }
        }
        println!(
            "KGJV vs={vs:.0} g_roh={g_roh:.2} g_ref={g:.2} gesamt={:?} deckel={:?} abzug={:?}",
            landing_scoring::aggregate_master_score(&subs),
            landing_scoring::master_deckel_wirksam(&subs),
            landing_scoring::landungs_abzug(&subs)
        );
        for e in &subs {
            println!("KGJV teil {} {} {:?}", e.key, e.score, e.value);
        }
        println!("KGJV_ANALYSE {}", a);
        println!("KGJV_SUBS {}", serde_json::to_string(&subs).unwrap());
    }

    /// L5 durch die ganze Kette: Score, PIREP und MQTT fragen
    /// `canonical_landing_rate_fpm`. Ein haerterer Wiederkontakt muss dort
    /// ankommen, nicht nur in der Analyse (Abgleich 06.12.2026).
    #[test]
    fn kanonische_rate_ist_der_haerteste_kontakt() {
        let mut stats = FlightStats::default();
        stats.landing_analysis = Some(serde_json::json!({
            "vs_at_edge_fpm": -87.0,
            "vs_haertester_kontakt_fpm": -669.0,
        }));
        assert_eq!(stats.canonical_landing_rate_fpm(), Some(-669.0));
        // Dieselbe Zahl im Eingabe-Dokument: daraus rechnet auch die
        // Nachbewertung auf live (DAH 3181: Streifschuss −87, Wiederkontakt −669).
        assert_eq!(scoring_eingang(&stats, None, None, None).vs_fpm, Some(-669.0));
        // Ohne Wiederkontakt (Altbestand, ein Kontakt): wie bisher die Kante.
        stats.landing_analysis = Some(serde_json::json!({ "vs_at_edge_fpm": -150.0 }));
        assert_eq!(stats.canonical_landing_rate_fpm(), Some(-150.0));
        stats.landing_analysis =
            Some(serde_json::json!({ "vs_at_edge_fpm": -150.0, "vs_haertester_kontakt_fpm": null }));
        assert_eq!(stats.canonical_landing_rate_fpm(), Some(-150.0));
    }

    /// L4/D2: Der Aufsetzpunkt (Ort fuer Bahnzuordnung und
    /// `td_distance_from_threshold_m`) ist die erste Bodenprobe im Puffer
    /// (`touchdown_buffer_sample`). Bei KgJV validiert erst Kontakt 2; zu dem
    /// Zeitpunkt (Kontakt 2 + 1,1 s) muss der Puffer noch Kontakt 1 halten.
    /// Gemessen am echten Fenster, mit derselben Kuerzung wie die Dump-Schleife.
    #[test]
    fn kgjv_aufsetzpunkt_ist_kontakt_1() {
        let fenster = kgjv();
        let jetzt = kontakt_2() + chrono::Duration::milliseconds(1100);
        let puffer = chrono::Duration::seconds(crate::grenzwerte::grenzwerte().landung.touchdown_buffer_secs.wert);
        let cutoff = puffer_cutoff(jetzt, puffer, Some(kontakt_1()));
        let mut stats = FlightStats::default();
        for w in fenster.iter().filter(|w| w.at >= cutoff && w.at <= jetzt) {
            stats.snapshot_buffer.push_back(TelemetrySample {
                at: w.at,
                on_ground: w.on_ground,
                lat: w.lat,
                lon: w.lon,
                agl_ft: w.agl_ft,
                ..Default::default()
            });
        }
        let td = touchdown_buffer_sample(&stats).expect("Bodenprobe im Puffer");
        let abstand_ms = (td.at - kontakt_1()).num_milliseconds().abs();
        assert!(abstand_ms < 100, "Aufsetzprobe {} statt Kontakt 1 {}", td.at, kontakt_1());
        // Kontakt 2 liegt gut 130 m dahinter: ohne Episode waere der Ort dort.
        let k2 = fenster.iter().find(|w| w.at >= kontakt_2()).unwrap();
        let weg = crate::runway::distance_m(td.lat, td.lon, k2.lat, k2.lon);
        assert!((110.0..=170.0).contains(&weg), "Abstand Kontakt 1 → 2: {weg} m");
        // Ohne gemerkten Kontakt reicht der 5-s-Puffer hier auch, die Regel
        // haelt ihn darueber hinaus: der Vorlauf vor Kontakt 1 bleibt.
        assert!(cutoff <= kontakt_1() - (puffer - chrono::Duration::milliseconds(1100)));
    }

    /// D3: Profil bis 3 s nach dem letzten Kontakt, normal wie bisher 10 s.
    #[test]
    fn profil_reicht_ueber_die_episode() {
        let mit = Some(serde_json::json!({ "kontakte": [{ "t_ms": 0 }, { "t_ms": 2248 }, { "t_ms": 21700 }] }));
        assert_eq!(profil_ende_ms(&mit, 10_000), 24_700);
        let kurz = Some(serde_json::json!({ "kontakte": [{ "t_ms": 0 }, { "t_ms": 2248 }] }));
        assert_eq!(profil_ende_ms(&kurz, 10_000), 10_000);
        let lang = Some(serde_json::json!({ "kontakte": [{ "t_ms": 0 }, { "t_ms": 59_000 }] }));
        assert_eq!(profil_ende_ms(&lang, 10_000), EPISODE_MAX_MS as i32);
        // Ein Kontakt (Liste nur intern, nicht im Datensatz): wie bisher.
        let einer = Some(serde_json::json!({ "kontakte": [{ "t_ms": 0 }] }));
        assert_eq!(profil_ende_ms(&einer, 10_000), 10_000);
        assert_eq!(profil_ende_ms(&None, 10_000), 10_000);
    }

