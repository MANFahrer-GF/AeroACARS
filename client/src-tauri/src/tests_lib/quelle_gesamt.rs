//! Der gesamte Produktions-Quelltext fuer die Text-Waechter in `tests_lib/`.
//!
//! v3 (Etappe 0): `lib.rs` wird in Dateien zerlegt. Ein Waechter, der nur
//! `lib.rs` liest, verloere bei jedem Umzug still seine Fundstellen. Er liest
//! deshalb `PRODUKTION`: den von `build.rs` zusammengesetzten Text — `lib.rs`
//! mit jeder ausgelagerten Datei an ihrer alten Stelle. Die Liste der
//! ausgelagerten Teile steht nur in `build.rs`.

pub(crate) const PRODUKTION: &str = include_str!(concat!(env!("OUT_DIR"), "/produktion.txt"));

/// Beweis „`lib.rs` ist der zuletzt geprüfte Stand“: Der zusammengesetzte
/// Text hat genau diesen Hash. Bis Etappe 0 Schritt 2a bedeutete das „nur
/// verschoben“; seit Etappe 1a/1b steht jede bewusste Aenderung unten in der
/// Liste. Wer Programmtext in `lib.rs` oder einer ausgelagerten Datei aendert,
/// setzt den Hash neu, ergaenzt die Liste und begruendet es im Commit.
///
/// Stand: `lib.rs` bei `cdd6028c` (nach dem Auslagern der Testmodule) plus
/// die vier Zeilen der Erklaerung `mod quelle_gesamt` (`341303c6`) plus die
/// Anbindung des Laufzeit-Pakets (Etappe 1a: `mod laufzeit_paket`, Feld
/// `runtime_bundle_id` in `PersistedFlight`, Eintrag
/// `laufzeit_paket::flug_pin(&flight.pirep_id)` in `save_active_flight`,
/// eine Zeile am Anfang von `.setup` mit `starten` und
/// `aktualisieren_im_hintergrund`) — nur Zusaetze, keine Zeile entfernt —
/// plus Etappe 1b (Grenzwerte): `mod grenzwerte` und EINE geaenderte Zeile,
/// `stands::ROLLWEG_MITTELLINIE_M` -> `grenzwerte().staende.rollweg_mittellinie_m.wert`
/// (Wert gleich, Test `grenzwerte_staende_wie_2_1_24`) — plus Bereich
/// Aufsetzen: vier Stellen `touchdown_v2::<KONST>` -> `grenzwerte().aufsetzen.*`
/// (VS_FLOOR_FPM, BOUNCE_FORENSIC/SCORED_MIN_AGL_FT, BEWERTUNGS_FENSTER_VOR/NACH_MS;
/// Werte gleich, Test `grenzwerte_aufsetzen_wie_2_1_24`) — plus Bereich
/// Ankunft: `arrival::ON_FIELD_*`/`NEAREST_SEARCH_RADIUS_NM` -> `grenzwerte().ankunft.*`
/// (Werte gleich, Test `grenzwerte_ankunft_wie_2_1_24`) — plus die fachlichen
/// Konstanten von `lib.rs` selbst (Etappe 1b, Bereiche phasen_kern, landung,
/// anflug_kern, ausrollen, sprit, abgabe, cockpit; je Bereich ein Test
/// `grenzwerte_<bereich>_wie_2_1_24`): `const`-Zeilen durch Verweise ersetzt,
/// Verwendungen auf `grenzwerte().<bereich>.*` umgestellt, zwei abgeleitete
/// Konstanten (ROLLOUT_TICK_MIN_GS_KT, MSFS_FLARE_AGL_MAX_FT) als Funktion.
/// — plus Etappe 1b (Flotte): EINE neue Zeile im `generate_handler!`,
/// `laufzeit_paket::paket_datei` (lesender Befehl fuer die Oberflaeche, nur
/// die feste Liste `UI_DATEIEN`, Test `paket_datei_gibt_nur_freigegebene_dateien`).
/// — plus Etappe 1b (Klappenraster): `raster_flap_label` liest die Raster aus
/// `tabellen/klappen.json` statt aus vier lokalen `const`; `ist_airbus_mit_1f`
/// entfaellt (Liste dort als `nur_muster`). Abdruck `hoehengruppen_und_klappen_wie_2_1_24`,
/// Verhalten `raster_flap_label_tests` unveraendert gruen.
/// — plus Etappe 1b (Endpunkte, P-3.60): die VDGS-Adresse `https://vats.im/vdgs`
/// kommt aus `paket_endpunkte::endpunkte().vatsim_vdgs` (gleicher Wert, Test
/// `eingebaute_adressen_wie_2_1_24`; Host nur aus der festen Liste).
/// — plus P-14.08 (eigene App neben 2.x): `mod datenuebernahme`,
/// `BUNDLE_IDENTIFIER` = `com.aeroacars.app3` (Test
/// `log_dir_identifier_matches_tauri_conf`), Webview-Diagnose ueber die
/// Konstante, und in `run` die einmalige Kopie der 2.x-Daten (Tests
/// `datenuebernahme::tests`).
/// — plus Etappe 3 (P-4.31): `mod bewertung`; die vier Rechenstellen
/// (Touchdown-Payload, `compute_aggregate_master_score`, Landungsdatensatz,
/// Schattenvergleich) nehmen Teilnoten, Gesamtnote und Deckel aus
/// `bewertung::bewerten` (WASM-Modul) statt `landing_scoring` nativ; Test
/// `bewertung::tests::modul_rechnet_wie_das_crate`, `bewertung-host`
/// (60 Faelle Byte fuer Byte). Nativ bleibt nur `normalize_derived_scores`
/// fuer 2.x-Datensaetze der Fassung 18–20.
/// — plus P-4.50/P-4.33: `SCORE_ALGORITHMUS_VERSION` = 27 (Test
/// `bewertung::tests::fassung_gleich_modul`) und `bewertung_status` an
/// PIREP, Landungsdatensatz (aus dem Modulergebnis) und Touchdown-Nutzlast
/// (`None`, sie traegt die Klassen-Note).
/// — plus P-6.03/P-7.02: `runtime_bundle_id` (Flug-Pin) in der
/// PIREP-Nutzlast; `mod landungs_eingabe`; Feld `landung_fenster` (Kopie
/// des Aufsetzfensters beim Dump); `landungs_bewertungseingabe` als EINE
/// Stelle fuer Datensatz und Eingabe-Dokument (vorher inline in
/// `build_landing_record`, Inhalt gleich); `record_landing_for_filed_flight`
/// legt das Dokument ab und sendet es; Start sendet Liegengebliebenes
/// (Tests `landungs_eingabe::tests`).
/// — plus Codex 29.10. zum Upload: Dokument nur mit Aufsetzfenster,
/// Bewertung dafuer ausserhalb der Sperre, Warteschlange je Konto.
/// — plus P-4.13: Feld `aufsetzer_eingefroren`, `aufsetzer_einfrieren` vor
/// beiden Aufrufen von `landung_beim_wegsteigen_abschliessen`; beim Abgeben
/// je Aufsetzer ein Dokument (seq 1 …, Touch-and-Go vor der Landung); Tests
/// `aufsetzer_einfrieren_tests`.
/// — plus P-4.21: `letter_grade`/`aggregate_score_label` rufen
/// `landing_scoring::wasm::gesamt_buchstabe`/`gesamt_wort` (eine Quelle,
/// Test `wort_und_buchstabe_an_den_grenzen`); die PIREP-Nutzlast nimmt Wort
/// und Buchstabe aus der Modul-Ausgabe.
/// — plus P-4.40 (Kap. 4.5): `canonical_landing_bewertung` traegt Urteil,
/// `bewertung_status` und Fassung zu allen Abnehmern (Touchdown-Payload mit
/// `touchdown_note_felder`, Landungsmeldung `touchdown_meldungen`, Notiz
/// `bewertung_vermerk`); die Kabine schweigt bei `modulfehler`; Tests
/// `sofortnote_abnehmer_tests` (Abgabe-Sperre unveraendert).
/// — plus Codex 29.10. zu P-4.40: je PIREP-Aufbau EINE Bewertung
/// (`pirep_bewertete_teile` fuer Score, `build_pirep_fields_mit`,
/// `build_pirep_notes_mit`; die Schatten-Rechnung der Notiz protokolliert
/// sie nur noch; `canonical_landing_verdict` entfaellt,
/// `compute_aggregate_master_score` nur noch in Tests); je Landung EINE
/// Touchdown-Bewertung am Aufsetz-Flughafen (`touchdown_bewertung_festhalten`
/// → Feld `landung_bewertung`, gelesen von Meldung und
/// `touchdown_payload_note`, abgeraeumt mit Touch-and-Go und verworfenem
/// Score); Tests mit Aufrufzaehler in `sofortnote_abnehmer_tests`.
/// — plus Codex 29.10., zweite Runde: je Einreichung EINE Modulrechnung
/// (`PirepRechnung` = Eingabe + Ergebnis, gebildet in `pirep_bewertete_teile`,
/// festgehalten in `pirep_rechnung`); `build_pirep_payload`,
/// `build_landing_record` (neuer Parameter `rechnung`) und die
/// Eingabe-Dokumente (`eingabe_teile`) lesen sie ueber
/// `einreichungs_rechnung`; `landungs_bewertung_aus` leitet das Urteil ab.
/// — plus Etappe 4 (P-3.58): `mod kabinenplaner`; `kabinen_planer` hat den
/// Typ `kabinenplaner::Planer` (Fassade ueber `module/kabine.wasm`, gleiche
/// Methoden), `kabinen_schritt` legt ihn damit an und baut einen
/// unbrauchbar gewordenen neu auf; in `kabinenansagen` nur der Typ und die
/// Notiz `planer` (welcher Weg plant). Tests `kabinenplaner::tests`,
/// `kabinenablauf_aendert_sich_mit_dem_paket`, `kabine-wasm/tests/gleich_nativ.rs`.
/// — plus Etappe 5 (P-8.02/P-8.03): `mod ui_lader`; am Builder das Protokoll
/// `aeroui` (`ui_lader::anfrage`); in `.setup` nach dem Laufzeit-Paket der
/// CI-Selbsttest (`ui_lader::selbsttest_starten`, nur mit
/// `AEROACARS_UI_SELBSTTEST`). Tests `ui_lader::tests`, CI-Job `ui-selbsttest`.
/// — plus Etappe 5 Schritt 3 (P-8.01/P-8.10): `mod huelle`; sechs Befehle
/// `huelle::*` im `generate_handler!` (shell_request, shell_auftraege,
/// shell_auftrag_beantworten, huelle_einstellungen,
/// flight_logs_auto_purge_set, update_installieren); `set_minimize_to_tray`
/// und `error_reporting_set_consent` nehmen `app` und speichern den Wert in
/// der Huelle; im `setup` `huelle::beim_start_anwenden`; Telemetriefenster
/// ueber `aeroui://` (`ui_lader::adresse`). Tests `huelle::tests`,
/// `tests/befehlsliste.rs` (fenster_haben_genau_eine_rechte_datei).
/// — plus P-9.44 (Kap. 5.2): `landungs_herkunft` baut den `herkunft`-Block
/// des Eingabe-Dokuments (reine Dokumentation, nicht in der Rechnung);
/// `aufsetzer_eingefroren` und `EingabeTeil` tragen ihn, eingefroren mit der
/// Eingabe; `landungs_eingabe::dokument` bekommt ihn;
/// `landung_beim_wegsteigen_abschliessen` traegt die Touch-and-Go-Entscheidung
/// in die Herkunft desselben Aufsetzers nach (Codex 30.10.). Tests
/// `landungs_eingabe::tests::herkunft_dokumentiert_nur`,
/// `aufsetzer_einfrieren_tests`.
/// — plus P-4.13 (Fehler aus 900ae7f7): `offene_landung_beim_wegsteigen`
/// ist die eine Bedingung fuer Abschliessen und Einfrieren;
/// `aufsetzer_einfrieren` friert nur ein, wenn der Abschluss stattfindet
/// (vorher: Phasenpruefung danach → `touch_and_go` ohne Entscheidung, die
/// Landung verlor ihr Fenster). Test
/// `aufsetzer_einfrieren_tests::ohne_abschluss_wird_nichts_eingefroren`.
/// — plus Kap. 5.2 vollstaendig: `landungs_begleitung` baut `meta`-Zusatz
/// (Stempel `landing_sim_meta` aus `stamp_touchdown_metadata`: Sim,
/// Simfassung, Profil, Kategorie; dazu `aircraft_icao` = Muster der
/// Rechnung), `herkunft` und `roh` (beide Anflugpuffer, Rollspur, METAR;
/// `ApproachBufferSample` ist dafuer `Serialize`); `aufsetzer_eingefroren`
/// und `EingabeTeil` tragen `landungs_eingabe::Begleitung`; beim Aufsetzen
/// haelt `landing_vref_gemessen` die verbrauchte Vref fuer
/// `herkunft.vref.gemessen_kt` fest. Nichts davon in der Rechnung. Tests
/// `landungs_eingabe::tests::meta_und_roh_dokumentieren_nur`,
/// `aufsetzer_einfrieren_tests::meta_und_roh_werden_mit_eingefroren`,
/// `eingabe_dokument_bleibt_deutlich_unter_der_servergrenze`,
/// `abtaster_stempel_tests::gemessene_vref_steht_in_der_herkunft`,
/// `stempel_haelt_sim_profil_und_kategorie_fest`.
/// — plus Codex 30.10.: `landing_vref_gemessen` wird beim Touch-and-Go
/// geleert; `aufsetzer_einfrieren` friert hoechstens `SEQ_MAX - 1`
/// Aufsetzer ein (Server-Grenze, letzte Nummer fuer die Landung). Tests
/// `touch_and_go_ueber_der_dokumentgrenze`,
/// `touch_and_go_entscheidung_steht_in_der_herkunft`.
/// — plus P-7.21/P-7.22/P-7.23 (Upload-Warteschlange): `mod upload_warteschlange`;
/// Eingabe-Dokumente unter `pending_uploads/eingabe/<konto>/`; der Start
/// laeuft `spawn_upload_arbeiter` (Takt 60 s, Anstoss nach jedem Einreihen,
/// `uploads_durchlauf` = Eingaben, dann `flugprotokolle_senden`) statt eines
/// einmaligen `nachsenden`; `spawn_flight_log_upload` reiht das Protokoll
/// ein (`protokoll_einreihen`, Besitzer = Einreicher) und laedt nur noch die
/// Diagnose selbst; `eingabe_vor_dem_bericht` (15 s) vor jedem
/// `finalize_filed_pirep`; Abgleich beim Start 30 Tage, ohne Stueckgrenze
/// (`abfrage_bloecke`), reiht ein statt hochzuladen; `UPLOAD_SPERRE` (ein
/// Upload gleichzeitig); Loeschautomatik laesst offene Protokolle stehen.
/// Tests `upload_warteschlange::tests`, `landungs_eingabe::tests::aufraeumen_laesst_offene_eintraege_stehen`,
/// `nachreichen_tests::abgleich_ohne_stueckgrenze_ueber_dreissig_tage`,
/// `recorder::purge_tests`.
/// — plus P-7.24: Lese-Befehl `uploads_ausstehend` (eine Zeile im
/// `generate_handler!`, Stufe `lesen` in befehle.json, LAN-Bruecke); liest
/// `upload_warteschlange::ausstehend` fuer das angemeldete Konto. Tests
/// `upload_warteschlange::tests::einreihen_und_anzeige_je_konto`,
/// `tests/befehlsliste.rs`, vitest `UploadAusstehend.test.tsx`.
/// — plus P-5.01: Ereignisse `PaketStand` (`paket_stand_vermerken` nach
/// jedem `FlightStarted`), `AnflugPuffer` (vor `TouchdownComplete`, Inhalt
/// aus `anflugpuffer_json`, das auch `roh.anflugpuffer` baut) und
/// `BewertungEingabe` (je eingereihtem Dokument: `input_sha256`, Groesse).
/// Tests `recorder::v3_ereignis_tests`,
/// `landungs_eingabe::tests::neue_ereignisse_stehen_an_ihren_stellen`.
/// — plus P-5.10: `seq`/`input_sha256` in Touchdown- und PIREP-Nutzlast,
/// `runtime_bundle_id` im Touchdown (`touchdown_seq`,
/// `touchdown_input_sha256` = Eingabe der Sofortnote am Aufsetz-Flughafen;
/// `pirep_eingabe_kennung` = Dokument der Landung aus derselben
/// `einreichungs_rechnung`, die `build_pirep_payload` jetzt einmal bildet);
/// `landungs_eingabe::input_sha256` als eine Stelle fuer den Hash. Tests
/// `sofortnote_abnehmer_tests::pirep_nutzlast_nennt_das_eingabe_dokument`,
/// `touchdown_nennt_seq_und_hash_der_sofortnote`, `aeroacars-mqtt::p5_10_felder_rundlauf`.
/// — plus P-4.10: Felder `landung_sofort`/`landung_endgueltig`
/// (`GespeicherteRechnung`, Schluessel Aufsetzzeit + `bahn_revision`);
/// `touchdown_bewertung_festhalten` speichert die Sofortnote (dieselbe
/// Rechnung wie vorher `canonical_landing_bewertung`, jetzt `cfg(test)`, ebenso
/// `compute_bewertung`); `endgueltige_rechnung_festhalten` im Streamer nach dem
/// Ausrollen; `pirep_bewertete_teile` nimmt `gespeicherte_rechnung` und rechnet
/// nur ohne passende selbst; beide Felder fallen mit Touch-and-Go und
/// verworfener Note. Tests `sofortnote_abnehmer_tests::pirep_uebernimmt_gespeicherte_ausgabe`,
/// `neuer_aufsetzer_nimmt_keine_alte_rechnung`.
/// — plus P-3.31: die Rechenstellen eines Flugs (`pirep_rechnung_bilden`,
/// `endgueltige_rechnung_festhalten`, Landungsdatensatz ohne Rechnung,
/// Touch-and-Go-Dokumente) rufen `bewertung::bewerten_fuer(pirep_id, …)`;
/// `GespeicherteRechnung::pin_fehlte`, `gespeicherte_rechnung` verwirft sie,
/// sobald der Stand nachgeholt ist. Tests
/// `bewertung::tests::ohne_pinstand_vorlaeufig_nachgeholt_endgueltig`,
/// `sofortnote_abnehmer_tests::ohne_pinstand_vorlaeufig_und_neu_vor_der_abgabe`.
/// — plus P-3.04: `aktualisieren_im_hintergrund` bekommt den Melder
/// `paket_pruefung_hinweis` (Aktivitaetsprotokoll nach ueber 30 Tagen ohne
/// erfolgreiche Pruefung). Test `laufzeit_paket::tests::hinweis_nach_dreissig_tagen_ohne_pruefung`.
/// — plus Codex 30.10. zur Warteschlange: Konto der Eingaben = phpVMS-Pilot-ID
/// (`upload_konto`, stabil ueber Token-Erneuerungen); Vorversuch vor dem PIREP
/// ignoriert den Abstand; fehlendes Protokoll beendet den Eintrag nur bei
/// `NotFound`; `landungsdatensatz_moeglich` gemeinsam fuer
/// `build_landing_record` und `pirep_eingabe_kennung`; `fehlende_einreihen`.
/// Tests `nachreichen_tests::fehlende_werden_alle_eingereiht`,
/// `landungs_eingabe::tests::abgelehntes_geht_nie_verloren`,
/// `sofortnote_abnehmer_tests::pirep_nutzlast_nennt_das_eingabe_dokument`.
/// — plus P-11.21: `BUNDLE_IDENTIFIER` = `env!("AEROACARS_KENNUNG")` aus
/// build.rs (`tauri.conf.json`, ueberlagert von `TAURI_CONFIG`), damit ein
/// Dev-Build (`com.aeroacars.app3.dev`) auch Log-Ordner und Datenuebernahme
/// getrennt hat. Test `logging_tests::log_dir_identifier_matches_tauri_conf`
/// (Gegenprobe mit `TAURI_CONFIG` der Dev-Kennung -> rot).
/// — plus P-4.21: `build_landing_record` setzt `modul_grenzen` (aus der
/// Modulausgabe `grenzen`) und `modul_sollband` (`bewertung::sollband` ueber
/// dieselben `approach_samples` und denselben Gleitwinkel wie die Grafik);
/// `ohne_schwere_felder` leert `modul_sollband`. Tests
/// `sofortnote_abnehmer_tests::datensatz_traegt_grenzen_und_sollband_aus_dem_modul`,
/// `bewertung::tests::sollband_kommt_aus_dem_modul`. Codex 30.10.:
/// `bewertung::sollband` bekommt `&flight.pirep_id` (dasselbe Modul wie die
/// Note, auch beim nachgeholten Stand).
/// — plus P-9.22/N-06 (Hilfe anfordern): `mod hilfe` und zwei Zeilen im
/// `generate_handler!` (`hilfe::hilfe_vorschau` Stufe `lesen`,
/// `hilfe::hilfe_anfordern` Stufe `fachlich`); sonst nichts an `lib.rs`.
/// Tests `hilfe::tests`, `tests/befehlsliste.rs`, vitest `HilfeSeite.test.tsx`.
/// — plus P-4.44/P-9.01: EINE Zeile im `generate_handler!`,
/// `landungs_eingabe::landung_nachbewertung` (Stufe `fachlich`, nur lesen von
/// live mit dem Pilot-Token). Tests `landungs_eingabe::tests::nachbewertung_*`,
/// vitest `bewertungsFassung.test.tsx`.
/// — plus P-3.55 Nachtrag (Grenzwerte, Faehigkeit grenzwerte-2):
/// `TD_WINDOW_TIERS_MS` -> `landung.td_window_tiers_ms` (Schleife ueber den
/// Paketwert, `window_ms` ohne Deref), `AGL_FENSTER_MS` -> lokales
/// `agl_fenster_ms` aus `aufsetzen.luecken_fenster_vor_ms`,
/// `TCH_PLAUSIBEL_FT` -> `ausrollen.tch_plausibel_min_ft/max_ft`,
/// `ODOMETER_LIMITS`/`RESET_LIMITS` -> `odometer_limits()`/`reset_limits()`
/// aus `abgabe.*` (Hoehensprung des Reset-Erkenners = vorhandenes
/// `reset_max_alt_jump_ft`). Werte gleich (Test
/// `grenzwerte_nachtrag_p3_55_wie_2_1_24`), Gegenproben
/// `nachtrag_lange_bahn_und_strecken_grenzen_wirken` und an den
/// Verhaltenstests (Schaetzer, TCH, Fahrwerk, Randluecke).
/// — plus P-4.14 (Bahnachse MSFS): `bahn_geometrie_aus_szenerie` nur, wenn
/// die ACHSE der gelandeten Bahn aus der Szenerie stammt
/// (`UebernahmeBericht::achse_aus_szenerie`, Zuordnung ueber Navigraph);
/// `anflug_forensik_bahn` nimmt bei MSFS-verschobener Achse fuer das ILS
/// die Navigraph-Bahn vor der Uebernahme; `mod achse_msfs_cfg2001_tests`.
/// Tests `achse_msfs_cfg2001_tests::*` (58, Gegenprobe 25, ILS mit
/// Gegenprobe), `szenerie_bahn::tests::msfs_*`.
/// — plus Kernbausteine 30.10. (ui-befehle-4, kabine-lage-1): drei Zeilen im
/// `generate_handler!` (`laufzeit_paket::paket_info` Stufe `lesen`,
/// `paket_jetzt_pruefen` und `paket_neu_starten` Stufe `fachlich`, Kern
/// prueft Flug und wartenden Stand); `kabinen_schritt` setzt `Tick::lage`
/// aus der neuen `kabinen_lage` (Snapshot, Plan, Ist-Zeiten, Bahn, hoechstens
/// 64 KB). Sonst nichts an `lib.rs`. Tests `laufzeit_paket::tests::paket_info_*`,
/// `neustart_nur_ohne_flug_und_mit_wartendem_paket`,
/// `arrived_fallback_geometry_tests::kabinen_lage_traegt_das_flugbild_zum_modul`,
/// `tests/befehlsliste.rs::paket_befehle_der_ui_befehle_4`.
/// — plus „Meine Anfragen“ 30.10. (ui-befehle-4): EINE Zeile im
/// `generate_handler!`, `hilfe::hilfe_tickets` (Stufe `fachlich`, nur lesen
/// der eigenen HelpDesk-Tickets). Sonst nichts an `lib.rs`. Tests
/// `hilfe::tests::ticket_liste_*`, `tests/befehlsliste.rs::hilfe_tickets_ist_fachlich`,
/// vitest `MeineAnfragen.test.tsx`.
/// — plus Startfenster 30.10.: `.setup` zeigt das Startfenster und ruft
/// `startfenster::beginnen`; der bisherige Rest von `.setup` steht
/// unveraendert (nur `app.handle()` -> `app`) in `nach_dem_stand`, das
/// `startfenster::abschliessen` nach dem Festlegen des Stands und dem Bau des
/// Hauptfensters (`create: false`) aufruft; dazu `mod startfenster`, das
/// Protokoll `aerostart` und der Fokus-Rueckfall im Single-Instance-Haken.
/// Tests `startfenster::tests::*`, `laufzeit_paket::tests::startabruf_*`,
/// `das_szenerie_verzeichnis_wird_beim_start_gebaut`.
/// — plus Zusatzfelder 30.10. (V9, zusatz-1): je EINE Zeile `zusatz:` im
/// Landungsdatensatz (`lib_landungsdatensatz.rs`) und im MQTT-Touchdown
/// (`lib_positions_streamer.rs`), beide aus `bewertung::zusatz_aus`
/// (Modulausgabe, auf 16 KB begrenzt). Tests `bewertung::tests::zusatz_*`,
/// `landing_scoring::zusatz::tests`, `aeroacars_mqtt::tests::zusatz_*`.
/// — plus Paket-Generation 31.10. (Beta 2): je EINE Zeile `runtime_bundle_id:`
/// (Flug-Pin) im `FlightMeta` des Positions-Ticks (`lib_positions_streamer.rs`)
/// und im Landungsdatensatz (`lib_landungsdatensatz.rs`), dazu das PIREP-Feld
/// „AeroACARS Paket“ (`lib_pirep_felder.rs`, eigene Funktion `paket_feldtext` vor dem Doc-Block von `build_pirep_fields_mit`). Tests
/// `aeroacars_mqtt::tests::positionsmeldung_traegt_den_flug_pin`,
/// `paketstand_steht_als_eigenes_pirep_feld`, vitest `LandungsKopf.qs.test.tsx`.
/// — plus PDC vor dem Flugstart 31.10. (Beta 2.2): EINE Zeile in
/// `bid_simbrief_preview` (`lib_simbrief_bids.rs`) vor dem `Ok(BidSimBriefPreview ..)`
/// — merkt das Callsign des passenden OFP fuer PDC, nur ohne laufenden Flug und
/// nur eindeutig (OFP hat ein ATC-Rufzeichen oder seine Flugnummer passt zur
/// Buchung) — und EINE Zeile `hoppie::vorschau_verwerfen()` am Anfang von
/// `save_active_flight` (`lib_persistenz.rs`), damit die Vorschau nach jedem
/// Flug weg ist. Tests
/// `hoppie::rufzeichen_je_flug_tests::vor_dem_flugstart_gilt_der_ofp_aus_der_vorschau`,
/// `alte_oder_fehlende_vorschau_gilt_nicht`.
/// — plus Hoppie-Code im Klartext 31.10.: EINE Zeile im `generate_handler!`,
/// `hoppie::hoppie_get_logon_code` (Stufe `fachlich`, nicht in der
/// LAN-Bruecke). Sonst nichts an `lib.rs`. Tests
/// `tests/befehlsliste.rs::hoppie_logon_code_lesen_nur_lokal`, vitest
/// `HoppieSettingsPanel.test.tsx`.
/// — plus Platzbezug Kabine 03.11. (CFG 473 SKBO): EIN Block in
/// `lib_positions_streamer.rs` nach der Arr-Elevation (Platzhoehen von Start
/// und aktuellem Ziel, Navigraph vor phpVMS, Locks einzeln), drei Felder
/// `kabinen_startplatz_ft`/`kabinen_start_hoehe_ft`/`kabinen_ziel_hoehe_ft` in
/// `lib_flugdaten_typen.rs`, Startplatz-Messung und `lage.flug.start_hoehe_ft`/
/// `ziel_hoehe_ft` in `lib_anflug_forensik_kabine.rs`, `NavdataCache::elevation_ft`
/// in `lib_zustand.rs`; ausserhalb die Begruessungsbedingung in
/// `kabinenansagen.rs`. Tests `cabin_announcements::planer::tests::hochplatz_*`,
/// `kurzflug_ab_hochplatz_*`, `umleitung_*`, `level_off_*`, `wiedereinstieg_im_steigflug_*`.
/// — plus Abfang-Messung 06.11. (Ticket GSG-2026-00017): begrenzte Boden-Korrektur
/// in `abfangen_messen` (`lib_anflug_forensik_kabine.rs`). Tests
/// `abfangen_verdrahtung_tests::steigende_bahn_*`, `fallende_bahn_*`,
/// `boden_korrektur_ist_begrenzt`, `korrektur_macht_aus_*`, `echtes_durchstarten_*`.
/// — plus Bilder-Tab 07.11. (N-13, Faehigkeit `bilder-1`): `mod bilder;`, die zehn
/// Befehle `bilder::*` (fuenfzehn: `bild_status`, `bild_senden`, `bild_hinzufuegen`, `bild_kontext`, `bild_ordner_zeigen`, `bild_taste_lernen` statt `bild_live`) im `generate_handler!` und EINE Zeile `bilder::starten(app)`
/// in `nach_dem_stand`. Sonst nichts an `lib.rs`; die Logik steht in `src/bilder.rs`
/// und `crates/bilder-kern`. Tests `tests/befehlsliste.rs::bilder_befehle_der_faehigkeit_bilder_1`,
/// `bilder::tests::*`, `bilder-kern` (`cargo test -p bilder-kern`).
/// — plus DAL667 08.11. (Abgabe nach Arrived): Abgabe-Versuch oben in der
/// Streamer-Schleife vor allen `continue`, `auto_file_entscheiden`,
/// `sprung_vermerken`/`sprung_nach_der_landung` (Sprung nach dem Parken sperrt
/// nicht), `abgabe_tor_position` (geparkt am Aufsetzpunkt), Snapshot im
/// Landungsdatensatz nur per `live_snapshot_gehoert_zum_flug`, Notiz
/// `nach_ankunft_notiz`. Tests `nachreichen_tests::sprung_*`,
/// `auto_file_entscheidet_*`, `abgabe_tor_*`, `live_snapshot_*`, `auto_file_kette_*`.
/// Dazu: Streamer haelt den Flug nach einem Wechsel nach dem Parken an
/// (`flug_nach_ankunft_eingefroren`), Lebenszeichen auch ohne guten Snapshot,
/// `abweichung_als_sprung` + `wechsel_vor_der_abgabe_vermerken` in beiden
/// Abgabewegen. Tests `nach_dem_parken_*`, `abweichung_als_sprung_*`,
/// `beide_abgabewege_*`, `lebenszeichen_ohne_guten_snapshot`.
/// — plus Bilder-Nachlauf 08.11. (P-11.30): `bilder::nachlauf_beginnen` an den drei
/// Abgabestellen (`flight_end` gefiled und Warteschlange, `flight_end_manual`), `bilder::nachlauf_nach_flugende` in `clear_persisted_flight`. Tests
/// `bilder::tests::nachlauf_beginnt_an_allen_abgaben_und_nie_beim_abbrechen`, `bilder-kern` (`nachlauf::tests::*`).
/// — plus Health-Report 08.11.: AGL-Ausreisser am Boden (`wieder_weggestiegen`, Tests `touchdown_dump_faellig_tests`), `testlauf` in der Startzeile, `bestaetigter_aufsetzer` (Test `bestaetigter_aufsetzer_geht_vor_verworfenem_kandidaten`).
/// — plus Live-Karte 09.11. (Abnahme E7): Befehl `live_zugang::netz_messung` in der
/// Befehlsliste, sonst nichts an `lib.rs`. Test `tests/befehlsliste.rs`, Bruecke `DENY_SET`.
/// — plus Stornierter PIREP 09.11.: `pirep_serverseitig_beendet` in Lebenszeichen, Positions-Worker, Fortsetzen-Tor und
/// ACARS-Postausgang, `lebenszeichen_wartezeit`. Tests `meldung_endet_nur_bei_stornierung_oder_404`, `lebenszeichen_wartezeit_*`.
/// — plus Crew-Story-Fenster 09.11. (`modul-api-1`): `mod modul_api;` und der Befehl `modul_api::modul_api`, sonst nichts an `lib.rs`.
/// Tests `modul_api::tests::*`, `paket-endpunkte` (`modul_api_*`), `tests/befehlsliste.rs::modul_api_ist_fachlich`.
/// — plus Beladung beim VFR-Start 10.11.: Befehl `vfr_beladungsklassen` in der Befehlsliste,
/// sonst nichts an `lib.rs`. Tests `vfr_beladung_*`, `vfr_plan_ohne_beladung_bleibt_gueltig`, `tests/befehlsliste.rs`.
/// — plus Nachtanken in der Luft 10.11. (DLH 41): `NachtankenLuft` in `lib_sprit.rs`, Takt (`nachtanken_luft_takt`), Streamer
/// (Vorschau, sofort speichern, Hinweis), `blocksprit_mit_nachtanken`/`verbrauch_ab_block_kg` an allen Sendestellen,
/// `fuel_used_effective_kg` hebt in der Luft die Basis an. Tests `nachtanken_luft_tests::*`.
/// — plus Nachtanken-Hinweis in drei Sprachen 11.11.: `ActivityEntry.text` (`AktivitaetText`, Schluessel + Werte),
/// `log_activity_uebersetzbar`, `nachtanken_luft_hinweis_text` liefert die Schluessel `activity.refuel.*`.
/// Tests `nachtanken_luft_tests` (Schluessel, altes Protokoll lesbar), `aktivitaetText.test.ts`.
/// — plus alle Pilotenhinweise in drei Sprachen 11.11.: `akt`/`_t`-Geschwister, `teil_aus_text`,
/// `pending_acars_texte`, `auto_start_hinweis` 4-Tupel. Tests `aktivitaet_text_tests`, `aktivitaetSchluessel.test.ts`.
/// — plus Aufsetz-Messung ins Paketmodul 11.11. (DLH9901): nur das Testmodul `korpus_messung` (`#[cfg(test)]`),
/// sonst nichts an `lib.rs`. Tests `msfs_agl_flare_tests::*`, `landing-scoring` `aufsetz_messung::tests`.
/// Pruefer-Funde 12.11.: `mess_anfrage` typisiert (NaN ohne Panic), Merker `messung_ohne_pin`
/// (`FlightStats`, `lib_auto_start`, Reset in `lib_landung_abschliessen`), `vs_at_edge_quelle` aus der
/// Messung, Wandzeit-Beleg in `lib_aufsetz_abtaster.rs`. Tests `msfs_agl_flare_tests::*`.
/// — plus Shared Cockpit B4 13.11.: EINE Zeile im `generate_handler!`,
/// `landungs_eingabe::sc_landung_gastgeber` (Stufe `fachlich`, nur lesen von live mit dem
/// Pilot-Token, Faehigkeit `sc-landung-1`). Tests `landungs_eingabe::tests::sc_landung_*`,
/// vitest `scLandung.test.tsx`.
/// — plus Shared Cockpit B4 Landung 13.11.: im Literal von `build_landing_record`
/// `shared_cockpit: None`, in `record_landing_for_filed_flight` das Kennzeichen aus dem
/// Merker unter `landungs_eingabe::sc_speicher_sperre` vor `store.upsert` und
/// `sc_anstossen`. Sonst nichts an `lib.rs`. Tests `landungs_eingabe::tests::sc_*`,
/// `storage` `shared_cockpit_kennzeichen_*`, vitest `scLandungUebersicht.test.tsx`.
/// — plus Shared Cockpit B4 Pruefer-Funde 13.11.: `lib_aktivitaet.rs` waehlt fuer Ticker und
/// `/panel/activity` ueber `aktivitaet_fuer_anzeige` (beim Partner ohne die eigene Aufsetz-Zeile,
/// Schluessel `activity.touchdown.line`/`ohne_g`); `activity_log_tail` ersetzt durch
/// `activity_log_tail_anzeige`. Sonst nichts an `lib.rs`. Tests
/// `xplane_band::tests::partner_ticker_ohne_eigene_aufsetz_zeile`, `aktivitaetSchluessel.test.ts`.
/// — plus Bid-Aufraeumen nur fuer den eigenen Bid 13.11.: `bid_aufraeum_entscheidung` und
/// `bid_gehoert_laufendem_flug` in `drain_pending_bid_cleanup` und `flight_cancel_orphan`, Orphan-Zuordnung
/// nur fuer vor dem PIREP angelegte Buchungen. Tests `bid_aufraeum_entscheidung_tests::*`, `api-client` `delete_bid_tests::*`.
/// Nachbesserung 13.11.: einzige Loeschstelle `bid_aufraeumen_ausfuehren` (Entscheidung, lokale Sperre inkl.
/// `flight_setup_in_progress`, eigene IN_PROGRESS-PIREPs vom Server unmittelbar vor `delete_bid`), `queued_filed`
/// reiht ein statt direkt zu loeschen. Tests `bid_aufraeum_entscheidung_tests::ablauf::*`.
/// — plus Beenden ohne Hauptfaden 15.11. (Feld-Haenger 3.1.0): `mod beenden;`, im `.run`-Callback
/// `beenden::exit_requested` statt Aufraeumen mit `block_on`, `beenden_beginnt` auch bei `Exit`,
/// `beendet_den_lauf_sauber` nur noch `Exit`; `lib_tray.rs` baut das Menue einmal und setzt Texte/Icon
/// nur bei Aenderung per `run_on_main_thread`. Tests `beenden::tests::*`,
/// `beenden_hauptfaden_wiring_tests::*`, `tray_text_tests::*`, `sauberes_ende_tests::*`.
/// — plus Pruefer-Funde Beenden 15.11.: `beenden.rs` steht jetzt selbst im Hash (`build.rs`,
/// `AUSGELAGERTE_MODULE`); Phase als Atomic statt Sperre, `NeustartFolgt`, Notbremse mit wacher Zeit
/// und Meldung im Hilfsfaden, Hoppie/MQTT parallel zu den Sicher-Schritten, alle Fristen als
/// Konstanten (`activity_log_abwarten`/`acars_abwarten_beim_beenden` nehmen die Frist als Parameter);
/// Fenster bleiben beim Beenden weg (`beenden::fenster_zeigen_erlaubt` im Tray, im Zweitstart,
/// in `vdgs_fenster_oeffnen` und `telemetrie_fenster_oeffnen`).
/// Tests `beenden::tests::*`, `beenden_hauptfaden_wiring_tests::*`.
/// — plus Divert am selben Platz 19.11. (Lima SPJC/SPIM): `divert_prefetch_decision`
/// und `correlate_airport_icao` fragen `runway::gleicher_platz` (Zwilling aus dem
/// Entdoppeln der Bahnen) statt Kennungsgleichheit. Tests
/// `divert_prefetch_kein_divert_fuer_umbenannten_platz`, `zweite_kennung_ist_ueberall_derselbe_platz`.
/// — plus „Reiseflughöhe erreicht“ 26.11.: `kabinen_flugdaten` setzt `reisehoehe_ansage`.
/// Tests `reisehoehe_*` (cabin-announcements), `reiseflughoehe_nennt_die_geflogene_hoehe_und_die_halbzeit_keine`.
/// — plus Einreichen nachpruefen 28.11. (AVA281): in `lib_anmeldung_mqtt.rs` fragt
/// `flug_logs_nachreichen` fuer Protokolle ohne `pirep_filed` phpVMS
/// (`unbestaetigte_protokolle`, `eigener_eingereichter_flug`). Tests `nachreichen_tests::*`,
/// `api-client` `einreichen_tests::*`.
/// — plus Nachreichen bei abweichender Pilotennummer 29.11. (AVA281): neu
/// `von_phpvms_bestaetigt` vergleicht `pireps.user_id` mit `Profile::id` statt
/// mit der Pilotennummer. Tests `nachreichen_tests::eigener_flug_bei_abweichender_pilotennummer`,
/// `fremder_flug_bleibt_liegen`, `ohne_passendes_profil_wird_nichts_bestaetigt`.
/// — plus Kabinen-Applaus 02.12.2026 (nie gehoert, 6x A+): neues Feld
/// `kabine_landung` in `FlightStats`, gesetzt in `lib_positions_streamer.rs` neben
/// `landung_payload` (die Zustellbestaetigung loescht nur `landung_payload`), beim
/// Touch-and-Go in `lib_landung_abschliessen.rs` geleert, dort auch
/// `kabinenansagen::reaktion_touch_and_go` (QS: kein Applaus beim Durchstarten). Tests
/// `reaktion_tests::bestaetigte_landung_loescht_die_note_der_kabine_nicht`,
/// `reaktion_tests::reaktion_haelt_die_ansagen_auf`.
/// — plus Sim weg im Rollen 06.12.2026 (QTR 812): `validate_for_filing` nimmt TaxiIn nach
/// gemessener Landung bei beendetem Sim-Prozess (`disconnect_sim_liveness == Gone`, nicht schon bei
/// Sim-Pause; `lib_positions_streamer.rs` prueft den Prozess auch in der Pause alle 30 s) als angekommen
/// (`sim_endete_im_rollen_nach_landung`),
/// `flight_end` schreibt `[SIM ENDED WHILE TAXIING]` in die Notiz. Test
/// `sofortnote_abnehmer_tests::sim_weg_im_rollen_nach_landung_darf_automatisch_abgeben`.
/// — plus Absturz ist Absturz 06.12.2026 (Michel LOT 566): Sim-Crash-Latch nur im Flugfenster
/// (`unfall_fenster_offen`) und als Flanke (`crash_flag_frei_gesehen`), danach keine Phasenwechsel;
/// Latch samt Absturzstelle persistiert; `unfall_offen`/`unfall_sperre_pruefen` sperren Abbrechen,
/// Vergessen, manuelles Beenden und Fortsetzen; Abgabe-Sperre `unfall`; Unfall-Abgabe in `flight_end`
/// (`unfall_abgabe_entscheiden`, `unfall_platz_bestimmen`, `unfall_flugzeit_min`, `unfall_notiz`);
/// MQTT `unfall` beim Latch; Kabine stumm. Tests `absturz_nachstellung_tests::*`,
/// `kabinenansagen::…::nach_absturz_schweigt_die_kabine`.
/// — Nachbesserung nach Pruefung: Override erst nach der Abgabe (`override_anwenden`/
/// `override_zuruecknehmen`/`override_melden`), Sim-Flag stuft Heuristik-Latch zu `sim_crash`
/// hoch, Heuristik-Latch merkt den Aufsetzpunkt; `unfall_melden` mit PUBACK (`unfall_gemeldet`),
/// `unfall_sperre` laesst Vergessen nach Fern-Abbruch nur gemeldet zu; `flight_adopt` uebernimmt
/// den Unfall aus der Ablage (`unfall_aus_ablage_uebernehmen`), `orphan_abbruch_pruefen` und
/// `warteschlange_unfall_pruefen` sperren Orphan-Abbruch und Vergessen eingereihter Unfall-PIREPs;
/// `unfall_felder_setzen` (Landing Score), Notiz ohne Note.
/// — Nachpruefung: `unfall_ablage_start_pruefen` und Uebernahme in `flight_start_mit`/
/// `flight_start_manual`, `unfall_aus_ablage_melden`/`unfall_zustellen`,
/// `entscheidung_unveraendert` nach `take()`, `UNFALL_MELDUNG_PAUSE`.
/// — Folgepaket (O2/O3/P10/G1/G2/H3): `unfall_pirep_entfernt` und Fern-Abbruch bei
/// Unfall-Abgabe auf entfernten PIREP (`pirep_entfernt_fehler`), `flight_logs_delete_all`
/// schont laufenden Flug/Ablage/offene Protokolle, `flight_forget` laedt das volle Protokoll
/// eines Unfallflugs; `pruefstatus_des_angemeldeten`, `unfall_ablage_vor_start`/
/// `unfall_ablage_start_entscheiden` (ersetzt `unfall_ablage_start_pruefen`),
/// `ablage_gehoert_angemeldetem`/`unfall_ablage_melden_mit`, `unfall_status_fuer_uebernahme`/
/// `unfall_vom_server_uebernehmen` in Adopt und beiden Starts, `unfall_frei_fuer_aufraeumen`
/// im Sweep, `orphan_abbruch_server_pruefen`, `unfall_ablage_darf_weg` im Resume.
/// — Gesamtpruefung (Fable B1/H1/H2/H4/H5): `unfall_meldung` im Warteschlangen-Eintrag
/// (`unfall_meldung_fuer_warteschlange`, `warteschlange_unfall_zustellen`,
/// `warteschlange_eintrag_darf_weg`), Orphan-Abbruch ohne Zugang verweigert, Befehl
/// `landing_berichtigungen` mit Kontoabgleich (`live_inhalt_verweigert`), voller Upload beim
/// Ende der Unfall-Ablage, `pirep_lebt_aus`.
/// — Nachpruefung 2 (Thomas: „eine Sprache“): Befehl `unfall_warteschlange_offen`
/// (`unfall_warteschlange_offen_aus`), Unfall-Fehler ueber `unfall_fehler` mit
/// Uebersetzungsschluessel (`unfall_nicht_pruefbar_fehler`, auch `override_nicht_erlaubt`),
/// LAN-Bruecke schickt `details`.
/// — plus Landeepisode 06.12.2026 (EPWA KgJV): neue Testmodule
/// `landeepisode_tests` (Mehrfachkontakt, härtester Aufprall, Episodenende).
/// — plus Landeepisode Anzeige 06.12.: `strecke_m` je Kontakt (Bahnposition D2/D4) in
/// `lib_landeanalyse.rs`, `canonical_landing_rate_fpm` liest den haertesten Kontakt (L5).
/// — plus Landeepisode Pruefbefunde 06.12.: `puffer_cutoff` in `lib_aufsetz_abtaster.rs`
/// (Aufsetzpunkt bleibt Kontakt 1), `profil_ende_ms` in `lib_landeanalyse.rs` und
/// `lib_landungsdatensatz.rs` (Profil reicht ueber die ganze Episode, D3).
/// — plus Gleitpfad 07.12.2026 (EDDF 25R, BEL 2615): Anflug-Puffer und Aufsetz-Abtaster
/// nehmen `hoehe_geometrisch_ft` (X-Plane: wahre Hoehe statt Hoehenmesser);
/// `geflogene_ils_anlage_uebernehmen` in `lib_anflug_forensik_kabine.rs`, aufgerufen aus
/// `korreliere_bahn` und `bahn_upgrade_anwenden` (Bahn mit zwei ILS-Anlagen); `abtast_probe`
/// in `lib_aufsetz_abtaster.rs`; Live-Gleitwinkel ueber `gleitwinkel_live`.
/// — plus vPilot-Bruecke 08.12.2026: `mod vatsim`, `VatsimHub` per `.manage`, `vatsim::starten`
/// im Setup und die dreizehn Befehle `vatsim_*` im Handler (mit `vatsim_funk`); `bordbuch_tick`
/// vermerkt VATSIM-Zeit und Rufzeichen (`vatsim_takt`); Pilot Ears: `PilotEarsHub` per `.manage`,
/// Befehle `pilotears_status`, `pilotears_starten`, `pilotears_befehl`.
/// — plus VATSIM-Seite 09.12.2026: Befehl `vatsim_autostart_setzen` (vPilot/Pilot Ears mit
/// AeroACARS starten); OFP-Eckdaten `planned_ofp_dpt/arr/typ` in `lib_flugdaten_typen.rs`
/// und `lib_persistenz_typen.rs`, gesetzt ueber `ofp_eckdaten_setzen` (`lib_simbrief_bids.rs`,
/// `lib_flugstart.rs`) fuer den VATSIM-Planabgleich (F15).
/// — plus Sim-Tablet 09.12.2026: `remote::sim_tablet::spawn` neben
/// `panel_server::spawn`, `remote::sim_tablet::shutdown` neben
/// `panel_server::shutdown` (die App im Tablet des Simulators); dazu im
/// Fenster-Ereignis `Destroyed` von `main` `remote::sim_bild::hauptfenster_zu`.
/// Dazu `phpvms_load_session_fern` + `bestehende_sitzung_nutzen` vor
/// `phpvms_load_session` (Fern-Oberflächen übernehmen eine laufende Sitzung).
/// — plus VATSIM vor dem Flugstart 09.12.2026: `phpvms_get_bids` (`lib_simbrief_bids.rs`)
/// merkt nach erfolgreichem Abruf die naechste Buchung (`vatsim::buchung_merken`);
/// `phpvms_logout` leert Buchung und OFP-Vorschau (`hoppie::vorschau_verwerfen`).
/// — plus Client 3.3.1 (09.12.2026): Befehl `vatsim_geteilt_setzen` (PC und Tablet teilen
/// angeheftete Lotsen, Anzeige und Lesestand); dazu `planned_ofp_selcal` (OFP `<aircraft><selcal>`)
/// in `lib_flugdaten_typen.rs`/`lib_persistenz_typen.rs`, gesetzt in `ofp_eckdaten_setzen`, und der
/// SELCAL als fuenftes Argument von `hoppie::vorschau_merken` (`lib_simbrief_bids.rs`), beides fuer
/// die SELCAL-Vorbelegung wie im Handoff-Plugin.
/// — plus Nachreichen 12.12.2026 (`lib_anmeldung_mqtt.rs`): `von_phpvms_bestaetigt` liefert
/// `PhpvmsAbgleich` mit endgueltigen Absagen (404, storniert, geloescht); die Merkliste
/// `nachreichen_nicht_eingereicht.json` haelt sie 30 Tage, `unbestaetigte_protokolle` fragt
/// diese Fluege nicht mehr (Health-Report: geloeschte Fluege bei jedem Start erneut abgefragt).
/// — plus Vergessen-Waechter 13.12.2026: `include!("lib_vergessen_waechter.rs")` nach
/// `lib_auto_start.rs`, `spawn_vergessen_waechter` nach `spawn_auto_start_watcher`, Befehle
/// `vergessen_waechter_status`/`vergessen_waechter_stumm` (Flug gebucht, Sim wach, nichts
/// aufgezeichnet: Taskleiste, Mitteilung, Tonfolge).
/// — plus Schwelle 19.12.2026 (BTX 581, `lib_bahn_korrelation.rs`): `tch_actual_from_buffer`
/// und `tch_interpoliert` messen ab der Lande-Schwelle (`versatz_m` =
/// `displacement_not_in_geometry_ft`), nicht mehr ab dem Bahnanfang.
/// — plus Mehr-Airline 19.12.2026 (Client 3.3.8): `mod airline_links`, `phpvms_zugang()` liefert
/// Host und Schlüssel des aktiven Airline-Profils, `startprofil_setzen` nach `secrets::init`,
/// Befehle `airlines_liste`/`profil_wechseln`/`airline_links::airline_links` im Handler.
/// Texte ohne „GSG“ (Auto-Start-Hinweis, Mitteilung „Beladung fehlt“, Regelstand, Konto inaktiv).
/// Nach der Client-Pruefung (B1–B4, H3, H5): Eigentuemer je Airline (`eigentuemer`,
/// `eintrag_aus_aktueller_airline`), `profil_wechsel_vorpruefen`, Signal `airline-gewechselt`,
/// `NEUINSTALLATION`, Dateikopf mit den zugelassenen Partner-Airlines; Eigentuemer atomar
/// (`aktuelle_session_mit_eigentuemer`, `angemeldet_mit_eigentuemer`), Protokoll-Upload je Airline;
/// `leere_session_fuer_airline_wechsel` leert beim Airline-Wechsel auch die Pilotennummer.
/// — plus HubHop-Abgleich 22.12.2026 (`lib_telemetrie_meldungen.rs`): unbekanntes Landelicht
/// (iFly-Mittelstellung) haelt im Protokoll den letzten Stand statt „OFF" zu melden; `noch_nie_an`: das erste AN nach
/// „unbekannt" steht im Protokoll (Warnlampen, A/THR, Baro, Enteisung).
/// — plus Aufsetzwerte 22.12.2026 (RYR 7637, EGSS): `stamp_touchdown_metadata` nimmt Neigung,
/// Querlage und Kurs aus dem Puffer statt aus dem nachhinkenden MSFS-Aufsetzwert;
/// `sim_referenz_fuehren` in `lib_aufsetz_abtaster.rs` (Hopser frieren den Vorher-Wert ein),
/// `sim_aufsetzwert_veraltet` in `lib_flug_helfer.rs`, auch fuer die erste Sinkrate und die
/// Sim-Referenz in `lib_phasen_takt.rs`.
/// — plus Abheben 22.12.2026 (RYR 7637, EDDN): `luft_flanken` und `abheben_fuehren` in
/// `lib_aufsetz_abtaster.rs` (Slew ergibt keine Flanke, Startwerte vom letzten Abheben vor dem
/// Flug, auch nach einem Hopser), `startwerte_rasten` aus `latch_takeoff_stats` herausgeloest,
/// `start_hopser` und `startwerte_vom_letzten_abheben` in `FlightStats`.
/// — plus APU 23.12.2026: `apu_meldung` in `lib_telemetrie_meldungen.rs` liest `apu_running`
/// statt der Drehzahl (Fenix, PMDG und A220 liefern keine).
/// — plus Regelschicht 23.12.2026: `mod regelwerk`, `detect_telemetry_changes` schreibt die
/// Zeilen des Regelmoduls ins Protokoll, der Streamer `regelstand` nur bei Aenderung ins Flug-Log.
/// — plus PMDG-Freischaltung 25.12.2026: `mod pmdg_freischaltung` samt Takt und zwei Befehlen,
/// `pmdg_status` nennt das genaue Paket. Tests `pmdg_freischaltung::tests::*`.
/// — plus Speichern nebenher 26.12.2026: der Streamer und der Aufsetz-Abtaster warten nicht mehr
/// auf die Platte (`NebenSpeicher`, `save_active_flight_nebenher`, `flugstand_ersetzen` in
/// `lib_persistenz.rs`); `revision_vor_versand_sichern` meldet nach dem Flugende keinen
/// Fehler mehr. Der Bahn-Nachtrag (Sichern, Ablegen, Senden) laeuft als Ganzes neben dem Takt,
/// `nachtrag_vermerken` laesst eine inzwischen neuere Zuordnung offen. Tests `neben_speicher_tests::*`.
/// — plus Landebewertung 30.12.2026 (FLI 584): `sim_referenz_fuehren` in `lib_aufsetz_abtaster.rs`
/// haelt den Simulatorwert dieser Landung statt des ersten Kontakts (Feld `sim_referenz_kontakt_at`,
/// alter Block in `lib_phasen_takt.rs` entfernt), `mess_anfrage` gibt Position und Tempo mit,
/// `eigensinken_am_aufsetzen` in `lib_anflug_forensik_kabine.rs`. Tests `sim_referenz_tests::*`,
/// `abfangen_verdrahtung_tests::eigenes_sinken_entscheidet_ueber_die_abfangnote`.
/// Dazu die Ruckel-Regel: Feld `bildtakt` (Messung, Sicherung, Eingabe der Bewertung), Test
/// `abfangen_verdrahtung_tests::ruckelnder_simulator_kommt_bis_zur_note`.
/// Pruefer Runde 2: `touchdown_payload_klasse` (Grund statt Touchdown-Klasse), `ruckelt` in
/// `LandungsBewertung`, Notizzeile, Kabine bleibt still.
/// — plus Landungs-Sicherung bei vollem Bestand 01.01.2027: `upload_landing_backup`
/// schickt die Datensaetze selbst (`storage::fuer_sicherung`, kein Umweg ueber
/// `Value`, `landungen_sichern`), `spawn_landing_backup` meldet Fehlschlaege im
/// Aktivitaetsprotokoll (`SicherungsFehler`, `sicherung_meldung`), fehlender
/// Zugang bleibt still. Tests `landungssicherung_tests`,
/// `merge_tests::sicherung_ohne_kurven_und_ohne_aufgeblaehte_zahlen`,
/// `merge_tests::sollband_bleibt_bei_neuerer_serverfassung_erhalten`.
/// Einfrieren 01.01.2027: `mit_spur` um `generate_handler!`, schwere Befehle `command(async)`,
/// `flight_status` sucht den Platz ohne Flugdaten-Sperre. Tests `hauptfaden_waechter::tests::*`.
#[test]
fn lib_rs_ist_der_gepruefte_stand() {
    use sha2::{Digest, Sha256};
    let hash: String = Sha256::digest(PRODUKTION.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(hash, HASH_VOR_DER_ZERLEGUNG, "lib.rs weicht vom zuletzt geprueften Stand ab — Hash und Liste nachziehen");
}

const HASH_VOR_DER_ZERLEGUNG: &str = "86e5267fd0c5104cd014c8e554cecd89a7dc4d8fe764c6c9f274c51e78dec07c";
