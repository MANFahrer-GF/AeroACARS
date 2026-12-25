use super::*;
use std::cell::Cell;

const GERUEST: &str = "[IRS.0]\r\nState=1\r\n[IRS.1]\r\nState=1\r\n";

fn neu(s: &str) -> String {
    String::from_utf8(mit_eintrag(s.as_bytes())).unwrap()
}

#[test]
fn abschnitt_fehlt_wird_angehaengt_und_rest_bleibt() {
    let n = neu(GERUEST);
    assert_eq!(n, format!("{GERUEST}\r\n[SDK]\r\nEnableDataBroadcast=1\r\n\r\n"));
    assert!(ist_freigeschaltet(n.as_bytes()));
    assert_eq!(neu(&n), n, "zweites Mal aendert nichts");
}

#[test]
fn null_wird_eins_und_nachbarn_bleiben() {
    let n = neu("[SDK]\nEnableDataBroadcast=0\nEnableCDUBroadcast.0=1\n[X]\nA=1\n");
    assert_eq!(n, "[SDK]\nEnableDataBroadcast=1\nEnableCDUBroadcast.0=1\n[X]\nA=1\n");
}

#[test]
fn leerer_abschnitt_leerzeichen_und_bom() {
    assert_eq!(neu("[SDK]\r\n[X]\r\nA=1\r\n"), "[SDK]\r\nEnableDataBroadcast=1\r\n[X]\r\nA=1\r\n");
    // Leerzeichen hinter [SDK]: PMDG erkennt den Abschnitt nicht.
    assert!(!ist_freigeschaltet(b"[SDK] \r\nEnableDataBroadcast=1\r\n"));
    assert_eq!(neu("[SDK] \r\nEnableDataBroadcast=1\r\n\r\n"), "[SDK]\r\nEnableDataBroadcast=1\r\n\r\n");
    assert_eq!(neu("\u{feff}[SDK]\r\n"), "\u{feff}[SDK]\r\nEnableDataBroadcast=1\r\n\r\n");
    assert_eq!(neu("A=1"), "A=1\r\n\r\n[SDK]\r\nEnableDataBroadcast=1\r\n\r\n");
    // Der Schluessel in einem anderen Abschnitt zaehlt nicht.
    assert!(!ist_freigeschaltet(b"[X]\r\nEnableDataBroadcast=1\r\n"));
}

#[test]
fn fremde_bytes_bleiben_erhalten() {
    let alt = b"[A]\r\nName=M\xFCnchen\r\n";
    assert!(mit_eintrag(alt).starts_with(alt));
}

struct Welt {
    _dir: tempfile::TempDir,
    ablagen: Vec<Ablage>,
}

impl Welt {
    fn neu(installiert: &[&str]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (w1, w2, c) = (dir.path().join("w24"), dir.path().join("w20"), dir.path().join("Community"));
        for k in installiert {
            std::fs::create_dir_all(c.join(format!("pmdg-aircraft-{k}"))).unwrap();
        }
        let ablagen = vec![Ablage { simulator: "MSFS 2024 (Steam)", wurzeln: vec![w1, w2], pakete: vec![c] }];
        Welt { _dir: dir, ablagen }
    }
    fn datei(&self, k: &str, name: &str) -> PathBuf {
        self.ablagen[0].wurzeln[0].join(format!("pmdg-aircraft-{k}")).join("work").join(name)
    }
    fn schreibe(&self, k: &str, name: &str, inhalt: &str) -> PathBuf {
        let p = self.datei(k, name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, inhalt).unwrap();
        p
    }
    fn lauf(&self, m: &mut Merker, live: Option<&str>, msfs: Option<bool>) -> bool {
        durchgang(&self.ablagen, m, live, 1000, &|| msfs)
    }
    fn lage(&self, m: &Merker, k: &str) -> (Lage, u32) {
        let v = finden(&self.ablagen, m).into_iter().find(|v| v.paket == k).unwrap();
        (v.lage, v.schreibungen)
    }
}

fn ja() -> Merker {
    Merker { zustimmung: Some(true), ..Default::default() }
}

#[test]
fn alle_acht_pakete_werden_eingetragen() {
    let alle = ["736", "737", "738", "739", "77er", "77l", "77w", "77f"];
    let w = Welt::neu(&alle);
    for k in alle {
        w.schreibe(k, if k.starts_with("73") { "737_Options.ini" } else { "777_Options.ini" }, GERUEST);
    }
    let mut m = ja();
    assert!(w.lauf(&mut m, None, Some(false)));
    let v = finden(&w.ablagen, &m);
    assert_eq!(v.iter().map(|v| v.paket.as_str()).collect::<Vec<_>>(), alle);
    assert!(v.iter().all(|v| v.lage == Lage::An && v.schreibungen == 1));
}

#[test]
fn alte_namen_zweite_ablage_und_kuenftige_pakete() {
    let w = Welt::neu(&["738-liveries", "dc6", "73x"]);
    w.schreibe("739", "737NG3_Options.ini", GERUEST);
    w.schreibe("77w", "777X_Options.ini", GERUEST);
    let zwei = w.ablagen[0].wurzeln[1].join("pmdg-aircraft-738/work/737_Options.ini");
    std::fs::create_dir_all(zwei.parent().unwrap()).unwrap();
    std::fs::write(&zwei, GERUEST).unwrap();
    let mut m = ja();
    w.lauf(&mut m, None, Some(false));
    assert!(ist_freigeschaltet(&std::fs::read(&zwei).unwrap()));
    let v = finden(&w.ablagen, &m);
    let liste: Vec<_> = v.iter().map(|v| (v.paket.as_str(), v.lage)).collect();
    assert_eq!(liste, [("738", Lage::An), ("739", Lage::An), ("77w", Lage::An), ("73x", Lage::NieGeladen)]);
}

#[test]
fn ohne_zustimmung_oder_bei_laufendem_msfs_bleibt_die_datei() {
    let w = Welt::neu(&["738"]);
    let p = w.schreibe("738", "737_Options.ini", GERUEST);
    for (z, msfs) in [
        (None, Some(false)),
        (Some(false), Some(false)),
        (Some(true), Some(true)),
        (Some(true), None),
    ] {
        let mut m = Merker { zustimmung: z, ..Default::default() };
        assert!(!w.lauf(&mut m, None, msfs));
        assert_eq!(std::fs::read_to_string(&p).unwrap(), GERUEST, "{z:?} {msfs:?}");
        assert_eq!(std::fs::read_dir(p.parent().unwrap()).unwrap().count(), 1, "keine Sicherung");
    }
}

#[test]
fn vorgemerkt_dann_geladen_dann_eingetragen() {
    let w = Welt::neu(&["739"]);
    let mut m = ja();
    assert!(!w.lauf(&mut m, None, Some(false)));
    assert_eq!(w.lage(&m, "739"), (Lage::NieGeladen, 0));
    assert!(!w.datei("739", "737_Options.ini").exists(), "nichts vorab angelegt");

    let p = w.schreibe("739", "737_Options.ini", GERUEST);
    w.lauf(&mut m, None, Some(true));
    assert_eq!(w.lage(&m, "739"), (Lage::Aus, 0));
    w.lauf(&mut m, None, Some(false));
    assert_eq!(w.lage(&m, "739"), (Lage::An, 1));
    let sicherung = p.with_file_name("737_Options.ini.aeroacars-sicherung");
    assert_eq!(std::fs::read_to_string(sicherung).unwrap(), GERUEST);
    assert_eq!(std::fs::read_dir(p.parent().unwrap()).unwrap().count(), 2, "keine Zwischendatei bleibt liegen");
}

#[test]
fn daten_allein_bestaetigen_nicht_erst_der_eintrag_nach_msfs_ende() {
    let w = Welt::neu(&["738", "739"]);
    w.schreibe("738", "737_Options.ini", GERUEST);
    let mut m = ja();
    w.lauf(&mut m, None, Some(false));
    // Fliegt mit Daten, PMDG setzt die Datei beim Beenden zurueck.
    assert!(w.lauf(&mut m, Some("738"), Some(true)));
    assert_eq!(w.lage(&m, "738"), (Lage::An, 1));
    assert!(finden(&w.ablagen, &m)[0].daten_gesehen);
    w.schreibe("738", "737_Options.ini", GERUEST);
    w.lauf(&mut m, None, Some(false));
    assert_eq!(w.lage(&m, "738"), (Lage::An, 2), "zweites Mal: CDU-Anleitung");
    // Ohne Aenderung und ohne neue Daten bleibt es offen; ein Rest der alten
    // Verbindung nach MSFS-Ende zaehlt nicht.
    assert!(!w.lauf(&mut m, Some("738"), Some(false)));
    assert!(!w.lauf(&mut m, Some("739"), Some(true)), "Daten einer anderen Variante");
    assert_eq!(w.lage(&m, "738"), (Lage::An, 2));
    // Naechster Flug mit Daten, Eintrag steht nach dem Beenden noch: gehalten.
    w.lauf(&mut m, Some("738"), Some(true));
    assert!(w.lauf(&mut m, None, Some(false)));
    assert_eq!(w.lage(&m, "738"), (Lage::An, 0));
    // Spaeter von einem Update geloescht: beginnt wieder bei 1.
    w.schreibe("738", "737_Options.ini", GERUEST);
    w.lauf(&mut m, None, Some(false));
    assert_eq!(w.lage(&m, "738"), (Lage::An, 1));
}

#[test]
fn daten_aus_einem_simulator_bestaetigen_den_anderen_nicht() {
    let mut w = Welt::neu(&["738"]);
    let b = Welt::neu(&["738"]);
    w.schreibe("738", "737_Options.ini", GERUEST);
    b.schreibe("738", "737_Options.ini", GERUEST);
    w.ablagen.push(Ablage { simulator: "MSFS 2020 (Steam)", ..b.ablagen[0].clone() });
    let mut m = ja();
    w.lauf(&mut m, None, Some(false));
    assert!(!w.lauf(&mut m, Some("738"), Some(true)));
    assert!(finden(&w.ablagen, &m).iter().all(|v| v.schreibungen == 1 && !v.daten_gesehen));
}

#[test]
fn eintrag_ohne_zeilenende_wird_ergaenzt() {
    let alt = "[SDK]\r\nEnableDataBroadcast=1";
    assert!(!ist_freigeschaltet(alt.as_bytes()));
    assert_eq!(neu(alt), "[SDK]\r\nEnableDataBroadcast=1\r\n\r\n");
}

#[test]
fn von_pmdg_neu_geschrieben_und_behalten_gilt_als_bestaetigt() {
    let w = Welt::neu(&["738"]);
    let p = w.schreibe("738", "737_Options.ini", GERUEST);
    let mut m = ja();
    w.lauf(&mut m, None, Some(false));
    let inhalt = std::fs::read(&p).unwrap();
    std::thread::sleep(Duration::from_millis(20));
    std::fs::write(&p, inhalt).unwrap();
    assert!(!w.lauf(&mut m, None, Some(true)), "erst nach MSFS-Ende");
    assert!(w.lauf(&mut m, None, Some(false)));
    assert_eq!(w.lage(&m, "738"), (Lage::An, 0));
}

#[test]
fn startet_msfs_mittendrin_bleibt_der_rest_liegen() {
    let w = Welt::neu(&[]);
    w.schreibe("738", "737_Options.ini", GERUEST);
    w.schreibe("77w", "777_Options.ini", GERUEST);
    let mut m = ja();
    let gefragt = Cell::new(0);
    durchgang(&w.ablagen, &mut m, None, 1000, &|| {
        gefragt.set(gefragt.get() + 1);
        Some(gefragt.get() > 1)
    });
    assert_eq!(w.lage(&m, "738").0, Lage::An);
    assert_eq!(w.lage(&m, "77w").0, Lage::Aus);
}

#[test]
fn utf16_und_schreibschutz_werden_gemeldet_nicht_zerstoert() {
    let w = Welt::neu(&[]);
    let u = w.datei("77f", "777_Options.ini");
    std::fs::create_dir_all(u.parent().unwrap()).unwrap();
    std::fs::write(&u, b"[\0S\0D\0K\0]\0").unwrap();
    let p = w.schreibe("738", "737_Options.ini", GERUEST);
    let mut rechte = std::fs::metadata(&p).unwrap().permissions();
    rechte.set_readonly(true);
    std::fs::set_permissions(&p, rechte.clone()).unwrap();
    let mut m = ja();
    w.lauf(&mut m, None, Some(false));
    assert_eq!(std::fs::read(&u).unwrap(), b"[\0S\0D\0K\0]\0");
    assert_eq!(w.lage(&m, "77f").0, Lage::Unlesbar);
    assert_eq!(std::fs::read_to_string(&p).unwrap(), GERUEST);
    let v = finden(&w.ablagen, &m);
    assert!(v.iter().find(|v| v.paket == "738").unwrap().fehler);
    #[allow(clippy::permissions_set_readonly_false)]
    rechte.set_readonly(false);
    std::fs::set_permissions(&p, rechte).unwrap();
}

#[test]
fn merker_ueberlebt_den_neustart() {
    let dir = tempfile::tempdir().unwrap();
    let pfad = dir.path().join("x").join(CONFIG_FILE);
    assert_eq!(merker_lesen(&pfad), Merker::default());
    let mut m = ja();
    m.eintraege.insert("a|738".into(), Eintrag { schreibungen: 2, am: 5, datei_ns: 7, daten_gesehen: true });
    merker_schreiben(&pfad, &m).unwrap();
    assert_eq!(merker_lesen(&pfad), m);
    std::fs::write(&pfad, "kaputt").unwrap();
    assert_eq!(merker_lesen(&pfad).zustimmung, None, "kaputt heisst: nicht zugestimmt");
}
