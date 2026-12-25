//! Die Engine mit dem echten Paketmodul und dem Abnahmemodul.

use super::*;
use sim_core::regelschicht::AnzeigeArt;
use sim_core::Simulator;

const ABNAHME: &[u8] = include_bytes!("../../crates/regeln-wasm/tests/abnahme.wasm");
const PAKET: &[u8] = include_bytes!("../../../../bundle/module/regeln.wasm");
/// Kein Modul: scheitert beim Laden.
const KAPUTT: &[u8] = b"\0asm\x01\0\0\0";

struct Probe {
    w: Regelwerk,
    r: Rechner,
    t: Instant,
}

impl Probe {
    fn neu(module: Vec<(&'static str, &'static [u8])>) -> Self {
        Self { w: Regelwerk::neu(), r: Rechner::neu(module), t: Instant::now() }
    }

    /// `snapshot()` des Adapters, danach rechnet der Faden, dann noch ein
    /// `snapshot()` mit dem Ergebnis.
    fn takt(&mut self, s: &SimSnapshot, u: &Umfeld) -> (SimSnapshot, Arc<Vec<Quelle>>) {
        self.t += Duration::from_millis(200);
        let mut a = s.clone();
        self.w.schritt_um(&mut a, u.clone(), self.t);
        self.w.arbeiten(&mut self.r, self.t);
        let mut b = s.clone();
        let q = self.w.schritt_um(&mut b, u.clone(), self.t);
        (b, q)
    }
}

fn regio() -> SimSnapshot {
    SimSnapshot { simulator: Simulator::Msfs2024, aircraft_title: Some("Regio 42".into()), ..Default::default() }
}

fn umfeld(lauf: u64, w: &[(&str, f64)]) -> Umfeld {
    Umfeld { lauf, werte: w.iter().map(|(k, v)| (k.to_string(), Wert::Zahl(*v))).collect(), ..Default::default() }
}

#[test]
fn unbekanntes_flugzeug_bekommt_quellen_felder_und_anzeigen() {
    let mut p = Probe::neu(vec![("paket", ABNAHME)]);
    let (s, q) = p.takt(&regio(), &umfeld(1, &[("bat", 1.0)]));
    assert_eq!(q.len(), 11);
    assert_eq!(s.battery_master, None, "Werte von vor der Bestellung zaehlen nicht");
    let (s, _) = p.takt(&regio(), &umfeld(1, &[("bat", 1.0), ("druck", 200.0), ("kueche", 1.0)]));
    assert_eq!(s.battery_master, Some(true));
    assert_eq!(s.freie_anzeigen.as_ref().unwrap()["reifendruck"], Wert::Zahl(200.0));
    let stand = s.regelstand.unwrap();
    assert_eq!((stand.weg.as_str(), stand.name.as_deref()), ("paket", Some("Regio 42 (MSFS)")));
    assert_eq!(stand.anzeigen[1].art, AnzeigeArt::Schalter);
    // Kueche aus: Protokollzeile, aber nur, wenn bald ein Flug sie abholt.
    p.takt(&regio(), &umfeld(1, &[("kueche", 0.0)]));
    let t = p.t;
    assert_eq!(p.w.meldungen("Cruise", t).iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["Galley power OFF"]);
    p.takt(&regio(), &umfeld(1, &[("kueche", 1.0)]));
    assert!(p.w.meldungen("Cruise", t + MELDUNG_HAELT * 2).is_empty(), "veraltet");
}

#[test]
fn neues_flugzeug_erbt_nichts() {
    let mut p = Probe::neu(vec![("paket", ABNAHME)]);
    let voll = umfeld(1, &[("bat", 1.0), ("rauch", 1.0)]);
    p.takt(&regio(), &voll);
    assert_eq!(p.takt(&regio(), &voll).0.no_smoking_sign, Some(1));
    // Dasselbe Flugzeug neu geladen: Quellen sofort weg, Riegel wieder zu.
    let mut s = regio();
    p.t += Duration::from_millis(1);
    let t = p.t;
    assert!(p.w.schritt_um(&mut s, umfeld(2, &[("bat", 1.0)]), t).is_empty());
    assert!(s.regelstand.is_none() && s.battery_master.is_none());
    // Ein Aufruf mit dem alten Stand dreht nichts zurueck.
    let vorher = p.w.innen().nr;
    p.w.schritt_um(&mut regio(), voll, t);
    assert_eq!(p.w.innen().nr, vorher);
    p.takt(&regio(), &umfeld(2, &[]));
    assert_eq!(p.takt(&regio(), &umfeld(2, &[("rauch", 0.0)])).0.no_smoking_sign, None);
    // Ein ganz anderes Flugzeug: keine Quellen, nichts gesetzt.
    let fremd = SimSnapshot { aircraft_title: Some("Cessna".into()), ..regio() };
    let (s, q) = p.takt(&fremd, &umfeld(3, &[("bat", 1.0)]));
    assert!(q.is_empty() && s.battery_master.is_none() && s.freie_anzeigen.is_none());
}

/// Zeilen und Phase des vorigen Flugzeugs landen nicht beim naechsten.
#[test]
fn neues_flugzeug_erbt_weder_meldungen_noch_phase() {
    let mut p = Probe::neu(vec![("paket", ABNAHME)]);
    p.takt(&regio(), &umfeld(1, &[]));
    p.takt(&regio(), &umfeld(1, &[("kueche", 1.0)]));
    let t = p.t;
    p.w.meldungen("Cruise", t);
    p.takt(&regio(), &umfeld(1, &[("kueche", 0.0)]));
    assert_eq!(p.w.innen().meldungen.len(), 1);
    assert!(p.w.innen().phase.is_some());
    p.takt(&regio(), &umfeld(2, &[]));
    assert!(p.w.innen().phase.is_none());
    let t = p.t;
    assert!(p.w.meldungen("Boarding", t).is_empty());
}

#[test]
fn ergebnis_eines_alten_flugzeugs_wird_verworfen() {
    let mut p = Probe::neu(vec![("paket", ABNAHME)]);
    let t = p.t;
    p.w.schritt_um(&mut regio(), umfeld(1, &[]), t);
    let a = p.w.innen().auftrag.take().unwrap();
    let fremd = SimSnapshot { aircraft_title: Some("Cessna".into()), ..regio() };
    p.w.schritt_um(&mut fremd.clone(), umfeld(2, &[]), t);
    let neu = p.w.innen().auftrag.replace(a);
    p.w.arbeiten(&mut p.r, t);
    assert!(p.w.innen().quellen.is_empty() && p.w.innen().stand.is_none());
    p.w.innen().auftrag = neu;
    assert!(p.w.arbeiten(&mut p.r, t));
    assert!(p.w.innen().stand.is_some());
}

#[test]
fn rueckfall_auf_eingebaut_dann_ohne_regeln() {
    let mut p = Probe::neu(vec![("paket", KAPUTT), ("eingebaut", ABNAHME)]);
    assert_eq!(p.takt(&regio(), &umfeld(1, &[])).1.len(), 11);
    assert_eq!(p.takt(&regio(), &umfeld(1, &[])).0.regelstand.unwrap().weg, "eingebaut");
    let mut p = Probe::neu(vec![("paket", KAPUTT)]);
    let (s, q) = p.takt(&regio(), &umfeld(1, &[]));
    assert!(q.is_empty() && s.regelstand.is_none());
    assert_eq!(serde_json::to_value(&s).unwrap(), serde_json::to_value(regio()).unwrap(), "Snapshot unveraendert");
}

/// Haengt der Faden, gilt das letzte Ergebnis nach fuenf Sekunden nicht mehr.
#[test]
fn haengender_faden_laesst_nichts_stehen() {
    let mut p = Probe::neu(vec![("paket", ABNAHME)]);
    let u = umfeld(1, &[("bat", 1.0)]);
    p.takt(&regio(), &u);
    assert_eq!(p.takt(&regio(), &u).0.battery_master, Some(true));
    let mut s = regio();
    let t = p.t + Duration::from_secs(1);
    p.w.schritt_um(&mut s, u.clone(), t);
    assert_eq!(s.battery_master, Some(true));
    let mut s = regio();
    p.w.schritt_um(&mut s, u, t + ERGEBNIS_HAELT);
    assert_eq!(s.battery_master, None);
}

#[test]
fn meldungen_sind_gedeckelt() {
    let mut i = Innen::default();
    let t = Instant::now();
    let m = |n: usize| (0..n).map(|k| Meldung { text: format!("{k}{}", "x".repeat(900)), ..Default::default() }).collect::<Vec<_>>();
    i.meldungen_aufnehmen(m(100), t);
    assert_eq!(i.meldungen.len(), MELDUNGEN_JE_MINUTE);
    assert_eq!(i.meldungen[0].1.text.chars().count(), TEXT_MAX);
    i.meldungen_aufnehmen(m(1), t + Duration::from_secs(61));
    assert_eq!(i.meldungen.len(), MELDUNGEN_JE_MINUTE + 1);
}

/// Das ausgelieferte Modul besteht den Selbsttest, ein kaputtes nicht; ohne
/// Regel ruht der Faden.
#[test]
fn paketmodul_und_selbsttest() {
    assert_eq!(pruefen(PAKET), Ok(()));
    assert!(pruefen(KAPUTT).is_err());
    let mut p = Probe::neu(vec![("paket", PAKET)]);
    let ohne_regel = SimSnapshot { aircraft_profile: AircraftProfile::Pmdg777, ..regio() };
    let (_, q) = p.takt(&ohne_regel, &umfeld(1, &[]));
    assert!(q.is_empty());
    assert_eq!(p.w.innen().takt, Duration::from_secs(60));
    // Unbekanntes MSFS-Flugzeug mit festem Fahrwerk.
    let oben = SimSnapshot { gear_position: 0.0, ..regio() };
    let mut p = Probe::neu(vec![("paket", PAKET)]);
    assert_eq!(p.takt(&oben, &umfeld(1, &[])).1.len(), 1);
    p.takt(&oben, &umfeld(1, &[("fahrwerk_einziehbar", 0.0)]));
    assert_eq!(p.takt(&oben, &umfeld(1, &[("fahrwerk_einziehbar", 0.0)])).0.gear_position, 1.0);
    // iniBuilds: ueber das erkannte Profil.
    let ini = SimSnapshot { aircraft_profile: AircraftProfile::IniA350, apu_switch: Some(true), apu_pct_rpm: Some(100.0), ..regio() };
    let mut p = Probe::neu(vec![("paket", PAKET)]);
    p.takt(&ini, &umfeld(1, &[]));
    let (s, _) = p.takt(&ini, &umfeld(1, &[("L:INI_APU_N1", 55.5)]));
    assert_eq!((s.apu_pct_rpm, s.apu_running), (Some(55.5), Some(false)));
}

/// Lackierung ohne Hersteller im Titel: Das Profil kommt erst mit dem naechsten
/// Block, Titel, Pfad und Lauf bleiben gleich.
#[test]
fn spaet_erkanntes_profil_bekommt_seine_regeln() {
    let mut p = Probe::neu(vec![("paket", PAKET)]);
    let u = Umfeld { pfad: Some("SimObjects\\Airplanes\\inibuilds-aircraft-a330\\aircraft.cfg".into()), ..umfeld(1, &[]) };
    assert_eq!(p.takt(&regio(), &u).1.iter().map(Quelle::id).collect::<Vec<_>>(), ["fahrwerk_einziehbar"]);
    let erkannt = SimSnapshot { aircraft_profile: AircraftProfile::IniA330, ..regio() };
    let (_, q) = p.takt(&erkannt, &u);
    assert_eq!(q.iter().map(Quelle::id).collect::<Vec<_>>(), ["L:INI_APU_N1"]);
}

/// PMDG 737 im Anflug mit Klappen 5, Hebel nicht genau gerastet (Flug
/// Avo40YRp, 23.12.2026): Stufe und Stellung kommen aus dem SDK-Zeiger. Ohne
/// SDK-Daten bleibt, was der Simulator meldet.
#[test]
fn pmdg737_klappen_kommen_aus_dem_zeiger() {
    let gemeldet = SimSnapshot {
        aircraft_profile: AircraftProfile::Pmdg737,
        flap_handle_index: Some(8),
        flap_num_positions: Some(8),
        flaps_position: 1.0,
        ..regio()
    };
    let mit_sdk = SimSnapshot {
        pmdg: Some(sim_core::PmdgState { flap_handle_label: "5".into(), ..Default::default() }),
        ..gemeldet.clone()
    };
    let klappen = |s: &SimSnapshot| {
        let mut p = Probe::neu(vec![("paket", PAKET)]);
        p.takt(s, &umfeld(1, &[]));
        let s = p.takt(s, &umfeld(1, &[])).0;
        (s.flap_handle_index, s.flap_num_positions, s.flaps_position)
    };
    assert_eq!(klappen(&mit_sdk), (Some(3), Some(8), 0.375));
    assert_eq!(klappen(&gemeldet), (Some(8), Some(8), 1.0));
}

/// Der eigene Faden: `schritt` kehrt sofort zurueck, das Ergebnis kommt nach.
#[test]
fn faden_liefert_nach() {
    let w: &'static Regelwerk = Box::leak(Box::new(Regelwerk::neu()));
    std::thread::spawn(move || w.faden(Rechner::neu(vec![("paket", ABNAHME)])));
    let start = Instant::now();
    loop {
        let q = w.schritt_um(&mut regio(), umfeld(1, &[]), Instant::now());
        if q.len() == 11 {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(30), "kein Ergebnis");
        std::thread::sleep(Duration::from_millis(20));
    }
}
