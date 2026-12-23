//! Abnahme der Regelschicht (`docs/flugzeugregeln.md`): Das Modul
//! `tests/abnahme.wasm` loest vier Aufgaben, der Client bleibt gleich.
//!
//! `cargo test -p regeln-wasm --features abnahme --test abnahme`

use std::collections::BTreeMap;
use std::mem::offset_of;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bewertung_host::{Host, Instanz};
use regeln_wasm::abnahme;
use serde_json::{Map, Value};
use sim_core::regelschicht::{als_objekt, anwenden, quellen_pruefen, AnzeigeArt, Ausgabe, Eingabe, Flugzeug, Quelle, Wert, GESPERRT, SCHNITTSTELLE};
use sim_core::{SimSnapshot, Simulator};
use sim_msfs::{eingabe_events::EingabeState, regelquellen::RegelQuellen};

const FUEL: u64 = 200_000_000;

/// Der Client, soweit ihn die Regeln betreffen: gibt Werte hinein, wendet
/// die Antwort an.
struct Klient {
    modul: Instanz,
    neu: bool,
    pfad: Option<String>,
    quellen: Vec<Quelle>,
    braucht: Vec<String>,
    letzte: Ausgabe,
    verbrauch: u64,
}

impl Klient {
    fn neu(pfad: Option<&str>) -> Self {
        let p = std::env::var("ABNAHME_WASM_FRISCH").unwrap_or(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/abnahme.wasm").into());
        let modul = Host::neu_mit(&std::fs::read(p).unwrap(), &["memory", "alloc", "regeln"]).unwrap().instanz("regeln", FUEL).unwrap();
        Self { modul, neu: true, pfad: pfad.map(Into::into), quellen: vec![], braucht: vec![], letzte: Ausgabe::default(), verbrauch: 0 }
    }

    fn takt(&mut self, snap: &mut SimSnapshot, werte: &BTreeMap<String, Wert>) {
        let alle = als_objekt(snap).unwrap();
        let e = Eingabe {
            schnittstelle: SCHNITTSTELLE,
            neu: std::mem::take(&mut self.neu),
            jetzt_ms: snap.timestamp.timestamp_millis(),
            sim: format!("{:?}", snap.simulator),
            flugzeug: Flugzeug {
                titel: snap.aircraft_title.clone(),
                ui_name: None,
                icao: snap.aircraft_icao.clone(),
                kennzeichen: snap.aircraft_registration.clone(),
                pfad: self.pfad.clone(),
                profil: als_objekt(snap).unwrap()["aircraft_profile"].as_str().unwrap().into(),
            },
            felder: self.braucht.iter().filter_map(|f| Some((f.clone(), alle.get(f)?.clone()))).collect::<Map<_, _>>(),
            werte: werte.clone(),
            ..Default::default()
        };
        let (aus, v) = self.modul.aufrufen(&serde_json::to_string(&e).unwrap(), FUEL).unwrap();
        self.verbrauch = self.verbrauch.max(v);
        self.letzte = serde_json::from_str(&aus).unwrap();
        if let Some(q) = self.letzte.quellen.take() {
            let n = q.len();
            self.quellen = quellen_pruefen(q);
            assert_eq!(self.quellen.len(), n, "keine Quelle abgelehnt");
        }
        if let Some(b) = self.letzte.braucht.take() {
            self.braucht = b;
        }
        assert_eq!(anwenden(snap, &self.letzte.felder), Vec::<String>::new());
    }
}

fn zahlen(w: &[(&str, f64)]) -> BTreeMap<String, Wert> {
    w.iter().map(|(k, v)| (k.to_string(), Wert::Zahl(*v))).collect()
}

fn flugzeug(sim: Simulator, titel: &str, kennung: &str) -> SimSnapshot {
    SimSnapshot { simulator: sim, aircraft_title: Some(titel.into()), aircraft_registration: Some(kennung.into()), ..Default::default() }
}

// ---- 1 und 4 ----------------------------------------------------------------

fn neuflug_pruefen(k: &Klient, s: &SimSnapshot) {
    assert_eq!(
        (s.battery_master, s.light_strobe, s.light_beacon, s.light_landing),
        (Some(true), Some(true), Some(true), Some(true))
    );
    assert_eq!((s.seatbelts_sign, s.no_smoking_sign), (Some(2), None), "Rauchzeichen war nie an: unbekannt");
    assert_eq!((s.autobrake.as_deref(), s.fma_vertical_mode.as_deref()), (Some("MED"), Some("VNAV PTH")));
    let w = &k.letzte.werte;
    assert_eq!(w["reifendruck"], Wert::Zahl(204.5));
    assert_eq!(w["kueche_strom"], Wert::Schalter(true));
    assert_eq!(w["efb_seite"], Wert::Text("PERF".into()));
}

/// MSFS: unbekanntes Flugzeug ueber alle Quellenarten, mit den echten
/// Sammlern des Adapters (nur die Nachrichten von SimConnect sind gebaut).
#[test]
fn a1_unbekanntes_flugzeug_msfs() {
    let mut s = flugzeug(Simulator::Msfs2024, "Regio 42 Prototyp", "D-ABNA");
    let mut k = Klient::neu(None);
    let (mut q, mut events) = (RegelQuellen::default(), EingabeState::default());
    let t = Instant::now().checked_sub(Duration::from_secs(60)).unwrap();
    k.takt(&mut s, &q.werte(&events));
    let anzeigen = k.letzte.anzeigen.clone().unwrap();
    assert_eq!(anzeigen.iter().map(|a| a.art).collect::<Vec<_>>(), [AnzeigeArt::Zahl, AnzeigeArt::Schalter, AnzeigeArt::Text]);
    assert_eq!(anzeigen[0].name["de"], "Reifendruck");
    assert!(s.light_strobe.is_none(), "ohne Werte bleibt alles, wie es ist");

    q.setzen(&Arc::new(k.quellen.clone()), &mut events, t);
    // SimVars: Block in der bestellten Reihenfolge.
    let felder = q.var.zu_registrieren();
    let mut block = Vec::new();
    for (_, f) in &felder {
        if f.ist_text() {
            let mut b = b"PERF".to_vec();
            b.resize(256, 0);
            block.extend(b);
        } else {
            let v: f64 = match f.simvar.as_str() {
                "L:R42_STROBE_KNOB" => 2.0,
                "L:R42_NO_SMOKING" => 0.0,
                _ => 1.0,
            };
            block.extend(v.to_le_bytes());
        }
    }
    let n = felder.len();
    q.var.registriert((0..n).collect(), (0..n).map(|i| (i as u32, i)).collect(), t);
    q.var.einlesen(&block, Instant::now());
    // Input-Events: Aufzaehlung, dann je eine Meldung (Zahl und Text).
    let req = events.aufzaehlung_starten(t).unwrap();
    let mut liste = Vec::new();
    for x in [0u32, 6, 40, req, 2, 0, 1] {
        liste.extend(x.to_le_bytes());
    }
    for (name, hash, typ) in [("R42_SEATBELT", 7u64, 0u32), ("R42_FMA_VERTICAL", 8, 1)] {
        let mut b = name.as_bytes().to_vec();
        b.resize(64, 0);
        liste.extend(b);
        liste.extend(hash.to_le_bytes());
        liste.extend(typ.to_le_bytes());
    }
    events.liste_aufnehmen(&liste, t).unwrap();
    let kopf = |hash: u64, typ: u32| {
        let mut v = Vec::new();
        for x in [0u32, 6, 42] {
            v.extend(x.to_le_bytes());
        }
        v.extend(hash.to_le_bytes());
        v.extend(typ.to_le_bytes());
        v
    };
    let mut m = kopf(7, 0);
    m.extend(2.0f64.to_le_bytes());
    events.abo_aufnehmen(&m);
    let mut m = kopf(8, 1);
    m.extend(b"VNAV PTH\0");
    events.abo_aufnehmen(&m);
    // Hersteller-Schnittstelle.
    let auftrag = q.klient_auftrag().unwrap();
    let (platz, (bereich, groesse), _) = &auftrag.anfordern[0];
    assert_eq!((bereich.as_str(), *groesse), ("REGIO42_DATA", 64));
    q.angefordert(*platz);
    let mut b = vec![0u8; 64];
    b[3] = 2;
    b[4..8].copy_from_slice(&204.5f32.to_le_bytes());
    b[8..10].copy_from_slice(&1u16.to_le_bytes());
    q.klient_einlesen(*platz, b.clone());

    k.takt(&mut s, &q.werte(&events));
    neuflug_pruefen(&k, &s);
    assert!(k.letzte.meldungen.is_empty(), "erster Stand meldet nichts");

    // Kueche aus → eine Protokollzeile, Anzeige folgt.
    b[8] = 0;
    q.klient_einlesen(*platz, b);
    k.takt(&mut s, &q.werte(&events));
    assert_eq!(k.letzte.meldungen.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["Galley power OFF"]);
    assert_eq!(k.letzte.werte["kueche_strom"], Wert::Schalter(false));

    // Batterie aus: Beacon nur mit Hauptschalter.
    let mut w = q.werte(&events);
    w.insert("bat".into(), Wert::Zahl(0.0));
    k.takt(&mut s, &w);
    assert_eq!((s.battery_master, s.light_beacon), (Some(false), Some(false)));
}

#[test]
fn a1_unbekanntes_flugzeug_xplane() {
    let mut s = flugzeug(Simulator::XPlane12, "R42", "D-ABNX");
    let mut k = Klient::neu(Some("Aircraft/Regio/Regio42.acf"));
    k.takt(&mut s, &BTreeMap::new());
    assert!(k.quellen.iter().all(|q| matches!(q, Quelle::Dataref { .. })) && k.quellen.len() == 11);
    let mut w = zahlen(&[
        ("bat", 1.0), ("strobe", 2.0), ("beacon", 1.0), ("landing", 1.0), ("gurt", 2.0), ("rauch", 0.0), ("abrk", 2.0),
        ("druck", 204.5), ("kueche", 1.0),
    ]);
    w.insert("modus".into(), Wert::Text("VNAV PTH".into()));
    w.insert("seite".into(), Wert::Text("PERF".into()));
    k.takt(&mut s, &w);
    neuflug_pruefen(&k, &s);
}

// ---- 2 ------------------------------------------------------------------------

/// Der Client von vor der Korrektur: Drehzahl 0, „laeuft“ unbekannt.
fn vor_der_korrektur(titel: &str, schalter: bool) -> SimSnapshot {
    let mut s = flugzeug(Simulator::Msfs2024, titel, "ABN-APU");
    s.aircraft_profile = sim_core::AircraftProfile::detect(titel, "");
    (s.apu_switch, s.apu_pct_rpm, s.apu_running) = (Some(schalter), Some(0.0), None);
    s
}

#[test]
fn a2_apu_fenix() {
    let mut k = Klient::neu(None);
    let mut l = |an: bool, avail: f64| {
        let mut s = vor_der_korrektur("FenixA320 CFM WF", an);
        k.takt(&mut s, &zahlen(&[("L:I_OH_ELEC_APU_START_U", avail)]));
        assert_eq!(s.apu_pct_rpm, None, "unbekannt statt 0 %");
        s.apu_running
    };
    l(false, 0.0);
    // Dieselbe Folge wie `fenix_apu_laeuft_aus_der_avail_lampe` im Client.
    assert_eq!(l(false, 1.0), Some(false), "Lampentest zaehlt nicht");
    assert_eq!(l(true, 0.0), None, "Lampe noch nie gesehen");
    assert_eq!(l(true, 1.0), Some(true));
    assert_eq!(l(false, 0.0), Some(false));
    assert_eq!(l(true, 0.0), Some(false));
}

#[test]
fn a2_apu_pmdg() {
    use regeln_wasm::pmdg_roh::{Pmdg738RawData, Pmdg777XRawData};
    let laufen = |titel: &str, groesse: usize, bloecke: &[(Vec<(usize, Vec<u8>)>, bool)]| {
        let mut k = Klient::neu(None);
        let (mut q, mut e) = (RegelQuellen::default(), EingabeState::default());
        k.takt(&mut vor_der_korrektur(titel, false), &BTreeMap::new());
        q.setzen(&Arc::new(k.quellen.clone()), &mut e, Instant::now());
        let a = q.klient_auftrag().unwrap();
        assert_eq!((a.anfordern.len(), a.anfordern[0].1 .1 as usize), (1, groesse));
        q.angefordert(0);
        for (teile, laeuft) in bloecke {
            let mut b = vec![0u8; groesse];
            for (ab, w) in teile {
                b[*ab..ab + w.len()].copy_from_slice(w);
            }
            q.klient_einlesen(0, b);
            let mut s = vor_der_korrektur(titel, true);
            k.takt(&mut s, &q.werte(&e));
            assert_eq!((s.apu_running, s.apu_pct_rpm), (Some(*laeuft), None), "{titel}");
        }
    };
    let (w, egt) = (offset_of!(Pmdg738RawData, APU_Selector), offset_of!(Pmdg738RawData, APU_EGTNeedle));
    let ng3 = |sel: u8, grad: f32| vec![(w, vec![sel]), (egt, grad.to_le_bytes().to_vec())];
    laufen(
        "PMDG 737-800",
        size_of::<Pmdg738RawData>(),
        &[(ng3(0, 0.0), false), (ng3(2, 200.0), false), (ng3(1, 400.0), true), (ng3(0, 400.0), false)],
    );
    let r = offset_of!(Pmdg777XRawData, APURunning);
    laufen("PMDG 777-300ER", size_of::<Pmdg777XRawData>(), &[(vec![(r, vec![0])], false), (vec![(r, vec![1])], true)]);
}

// ---- 3 ------------------------------------------------------------------------

/// Reproduzierbare Zufallszahlen.
struct Wuerfel(u64);
impl Wuerfel {
    fn naechste(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    /// Schalterstellungen, Anteile, Prozente, Frequenzen.
    fn wert(&mut self) -> f64 {
        const W: &[f64] = &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 3.0, 4.0, 5.0, 10.0, 0.5, 0.25, 20.0, 50.0, 100.0, -1.0, 122.8, 7000.0];
        W[(self.naechste() % W.len() as u64) as usize]
    }
}

/// Muss Feld fuer Feld gleich sein; gesperrte Messwerte kommen vom Adapter.
fn vergleichen(regeln: &SimSnapshot, eingebaut: &SimSnapshot, titel: &str) -> usize {
    let (a, b) = (als_objekt(regeln).unwrap(), als_objekt(eingebaut).unwrap());
    let mut belegt = 0;
    for (k, soll) in b.iter().filter(|(k, _)| !GESPERRT.contains(&k.as_str())) {
        assert_eq!(a.get(k), Some(soll), "{titel}: {k}");
        belegt += usize::from(*soll != Value::Null);
    }
    assert_eq!(a.keys().filter(|k| !GESPERRT.contains(&k.as_str())).count(), b.keys().filter(|k| !GESPERRT.contains(&k.as_str())).count(), "{titel}");
    belegt
}

/// Jedes Muster, das der MSFS-Teil unterscheidet.
const MSFS_MUSTER: &[(&str, &str)] = &[
    ("Asobo A320 Neo", "A20N"), ("FenixA320 CFM WF", "A320"), ("FenixA319 IAE", "A319"), ("FenixA321 NEO LR", "A321"),
    ("737-800 PAX BW SC", "B738"), ("PMDG 737-800", "B738"), ("777-300ER", "B77W"), ("PMDG 777-300ER", "B77W"),
    ("FlyByWire A32NX", "A20N"), ("FlyByWire A380X", "A388"), ("Headwind A330-900neo", "A339"),
    ("iniBuilds A340-300", "A343"), ("iniBuilds A350-900", "A359"), ("iniBuilds A350-1000", "A35K"), ("iniBuilds A380-800", "A388"),
    ("iniBuilds A330-300", "A333"), ("microsoft-aircraft-a330 A330-200", "A332"), ("iniBuilds A320neo V2", "A20N"),
    ("Aerosoft A346 Pro", "A346"), ("FSReborn Phenom 300E Oberon Interior", "E55P"), ("TFDi Design MD-11F", "MD11"),
    ("iFly 737 MAX 8", "B38M"), ("FSLabs A321", "A321"), ("Flysimware Learjet 35A", "LJ35"), ("Flight Factor 757-200", "B752"),
    ("Synaptic A220-300", "BCS3"), ("Falcon 50", "FA50"), ("FSS Embraer E175", "E175"), ("Just Flight BAe 146-200", "B462"),
    ("BlueBird 757-200", "B752"), ("ATR 72-600", "AT76"), ("Black Square Baron 58", "BE58"), ("Leonardo MD-82", "MD82"), ("Cessna 172 Skyhawk", "C172"),
];

#[test]
fn a3_hubhop_abgleich_msfs() {
    let quellen = abnahme::msfs_quellen();
    let text = |q: &Quelle| matches!(q, Quelle::Var { text: true, .. });
    let name = |q: &Quelle| match q {
        Quelle::Var { name, .. } => name.clone(),
        _ => String::new(),
    };
    let mut wuerfel = Wuerfel(0x2026_1223);
    let mut verbrauch = 0;
    for (titel, icao) in MSFS_MUSTER {
        let mut k = Klient::neu(None);
        let mut sperre = Default::default();
        for takt in 0..12 {
            let mut werte = BTreeMap::new();
            for q in &quellen {
                let w = match (text(q), name(q).as_str()) {
                    (true, "TITLE") => Wert::Text(titel.to_string()),
                    (true, "ATC MODEL") => Wert::Text(icao.to_string()),
                    (true, "ATC ID") => Wert::Text("ABN-HUB".into()),
                    (true, _) => Wert::Text(String::new()),
                    _ => Wert::Zahl(wuerfel.wert()),
                };
                werte.insert(q.id().to_string(), w);
            }
            let soll = abnahme::msfs_auswerten(&werte, Simulator::Msfs2024, None, &mut sperre);
            // Der Client kennt von diesem Flugzeug nur Messwerte und Kennung.
            let mut s = SimSnapshot {
                simulator: Simulator::Msfs2024,
                timestamp: soll.timestamp,
                aircraft_title: Some(titel.to_string()),
                aircraft_registration: Some("ABN-HUB".into()),
                ..Default::default()
            };
            if takt == 0 {
                k.takt(&mut s.clone(), &BTreeMap::new());
                assert_eq!(k.quellen, quellen);
            }
            k.takt(&mut s, &werte);
            let belegt = vergleichen(&s, &soll, titel);
            assert!(belegt > 40, "{titel}: nur {belegt} Felder belegt");
        }
        verbrauch = verbrauch.max(k.verbrauch);
    }
    println!("Verbrauch je Takt hoechstens {verbrauch}");
    assert!(verbrauch < FUEL / 4, "{verbrauch}");
}

#[test]
fn a3_hubhop_abgleich_xplane() {
    let mut titel: Vec<Option<String>> = regeln_wasm::xplane_testtitel().into_iter().map(Some).collect();
    assert!(titel.len() >= 9, "{}", titel.len());
    titel.push(Some("Cessna 172 SP".into()));
    let mut wuerfel = Wuerfel(0x1223_2026);
    for titel in titel {
        let mut k = Klient::neu(None);
        let mut stand = Default::default();
        let name = titel.clone().unwrap_or_default();
        k.takt(&mut flugzeug(Simulator::XPlane12, &name, "ABN-HUB"), &BTreeMap::new());
        assert!(k.quellen.len() > 100);
        for _ in 0..12 {
            let werte: BTreeMap<String, Wert> = k.quellen.iter().map(|q| (q.id().to_string(), Wert::Zahl(wuerfel.wert()))).collect();
            let mut soll = abnahme::xplane_auswerten(&werte, titel.as_deref(), Simulator::XPlane12, &mut stand);
            soll.aircraft_title.clone_from(&titel);
            soll.aircraft_registration = Some("ABN-HUB".into());
            let mut s = flugzeug(Simulator::XPlane12, &name, "ABN-HUB");
            k.takt(&mut s, &werte);
            assert!(vergleichen(&s, &soll, &name) > 30, "{name}");
        }
    }
}
