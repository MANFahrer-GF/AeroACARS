//! Abnahme der Regelschicht (`docs/flugzeugregeln.md`): vier Aufgaben, die
//! frueher einen neuen Client brauchten, hier nur mit einem Modul geloest.
//! Das Modul liegt als `tests/abnahme.wasm` und geht nie ins Paket.
//!
//! Welche Aufgabe laeuft, waehlt die Kennung des Testflugzeugs.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::mem::offset_of;

use serde_json::Value;
use sim_core::regelschicht::{AnzeigeArt, Eingabe, Quelle, Wert, Zahltyp, GESPERRT};
use sim_core::{SimSnapshot, Simulator};

use crate::bau::*;
use crate::pmdg::{ng3::Pmdg738RawData, x777::Pmdg777XRawData};
use crate::{dataref as xp, eingabe_events, profile, telemetry as ms};

pub static ALLE: &[Regel] =
    &[NEUFLUG_MSFS, NEUFLUG_XPLANE, APU_FENIX, APU_PMDG737, APU_PMDG777, HUB_MSFS, HUB_XPLANE];

fn aufgabe(e: &Eingabe, name: &str) -> bool {
    e.flugzeug.kennzeichen.as_deref() == Some(name)
}

// ---- 1 und 4: unbekanntes Flugzeug, neue Anzeigen ---------------------------

fn neuflug_anzeigen() -> Vec<sim_core::regelschicht::Anzeige> {
    vec![
        anzeige("reifendruck", AnzeigeArt::Zahl, "fahrwerk", "psi", 1, "Reifendruck", "Tyre pressure", "Pressione gomme"),
        anzeige("kueche_strom", AnzeigeArt::Schalter, "systeme", "", 0, "Küchenstrom", "Galley power", "Corrente cucina"),
        anzeige("efb_seite", AnzeigeArt::Text, "systeme", "", 0, "EFB-Seite", "EFB page", "Pagina EFB"),
    ]
}

fn neuflug_rechnen(t: &mut Takt) {
    let bat = t.an("bat");
    t.setze_wenn("battery_master", bat);
    let strobe = t.z("strobe").map(|v| v >= 1.5);
    t.setze_wenn("light_strobe", strobe);
    // Nur mit Hauptschalter: Die Variable bleibt nach dem Abschalten stehen.
    let beacon = t.an("beacon").map(|b| b && bat == Some(true));
    t.setze_wenn("light_beacon", beacon);
    let landing = t.an("landing");
    t.setze_wenn("light_landing", landing);
    let gurt = t.z("gurt").map(|v| v as u8);
    t.setze_wenn("seatbelts_sign", gurt);
    // Erst gueltig, wenn einmal an; vorher ausdruecklich unbekannt.
    let rauch = t.nach_einmal_an("rauch").map(|v| v as u8);
    t.setze("no_smoking_sign", rauch);
    let stufe = t.z("abrk").and_then(|v| ["OFF", "LO", "MED", "MAX"].get(v as usize).copied());
    t.setze_wenn("autobrake", stufe);
    let modus = t.text("modus").map(str::to_string);
    t.setze_wenn("fma_vertical_mode", modus);

    let druck = t.z("druck");
    t.zeige("reifendruck", druck.map(Wert::Zahl));
    let kueche = t.an("kueche");
    t.zeige("kueche_strom", kueche.map(Wert::Schalter));
    let seite = t.text("seite").map(str::to_string);
    t.zeige("efb_seite", seite.map(Wert::Text));
    t.melde_wechsel("kueche", kueche, "Galley power ON", "Galley power OFF");
}

const NEUFLUG_MSFS: Regel = Regel {
    name: "Regio 42 (MSFS)",
    passt: |e| ist_msfs(e) && titel_hat(&e.flugzeug, &["regio 42"]),
    quellen: || {
        let block = |id: &str, stelle, typ, laenge| Quelle::Klientdaten {
            id: id.into(),
            bereich: "REGIO42_DATA".into(),
            groesse: 64,
            stelle,
            typ,
            laenge,
        };
        vec![
            var("bat", "L:R42_BATTERY", "Number"),
            var("strobe", "L:R42_STROBE_KNOB", "Number"),
            var("beacon", "L:R42_BEACON", "Number"),
            var("landing", "A:LIGHT LANDING", "Bool"),
            ereignis("gurt", "B:R42_SEATBELT"),
            ereignis("modus", "R42_FMA_VERTICAL"),
            var("rauch", "L:R42_NO_SMOKING", "Number"),
            block("abrk", 3, Zahltyp::U8, 0),
            block("druck", 4, Zahltyp::F32, 0),
            block("kueche", 8, Zahltyp::U16, 0),
            text_var("seite", "L:R42_EFB_PAGE"),
        ]
    },
    braucht: &[],
    anzeigen: neuflug_anzeigen,
    rechnen: neuflug_rechnen,
};

const NEUFLUG_XPLANE: Regel = Regel {
    name: "Regio 42 (X-Plane)",
    passt: |e| ist_xplane(e) && pfad_hat(&e.flugzeug, "regio42.acf"),
    quellen: || {
        let mut q: Vec<Quelle> = [
            ("bat", "r42/elec/battery"),
            ("strobe", "r42/lights/strobe"),
            ("beacon", "r42/lights/beacon"),
            ("landing", "sim/cockpit2/switches/landing_lights_on"),
            ("gurt", "r42/signs/seatbelt"),
            ("rauch", "r42/signs/smoking"),
            ("abrk", "r42/gear/autobrake"),
            ("druck", "r42/gear/tyre_pressure[2]"),
            ("kueche", "r42/elec/galley"),
        ]
        .into_iter()
        .map(|(i, n)| dataref(i, n))
        .collect();
        q.push(dataref_text("modus", "r42/fma/vertical", 16));
        q.push(dataref_text("seite", "r42/efb/page", 32));
        q
    },
    braucht: &[],
    anzeigen: neuflug_anzeigen,
    rechnen: neuflug_rechnen,
};

// ---- 2: APU-Korrektur -------------------------------------------------------

/// Drehzahl zaehlt erst, wenn die Variable einmal ueber 0 war.
fn apu_drehzahl(t: &mut Takt) {
    let n = t.feld_z("apu_pct_rpm");
    let belegt = t.war_einmal("drehzahl", n.is_some_and(|n| n > 0.0));
    t.setze("apu_pct_rpm", n.filter(|_| belegt));
}

const APU_FENIX: Regel = Regel {
    name: "Fenix APU",
    passt: |e| aufgabe(e, "ABN-APU") && e.flugzeug.profil.starts_with("fenix"),
    quellen: || vec![lvar("L:I_OH_ELEC_APU_START_U")],
    braucht: &["apu_switch", "apu_pct_rpm"],
    anzeigen: keine_anzeigen,
    rechnen: |t| {
        apu_drehzahl(t);
        let Some(schalter) = t.feld_an("apu_switch") else { return };
        let Some(avail) = t.an("L:I_OH_ELEC_APU_START_U") else { return };
        let gesehen = t.war_einmal("avail", schalter && avail);
        t.setze("apu_running", if schalter { gesehen.then_some(avail) } else { Some(false) });
    },
};

const APU_PMDG737: Regel = Regel {
    name: "PMDG 737 APU",
    passt: |e| aufgabe(e, "ABN-APU") && e.flugzeug.profil == "pmdg737",
    quellen: || {
        vec![
            pmdg737("waehler", offset_of!(Pmdg738RawData, APU_Selector) as u32, Zahltyp::U8),
            pmdg737("egt", offset_of!(Pmdg738RawData, APU_EGTNeedle) as u32, Zahltyp::F32),
        ]
    },
    braucht: &["apu_pct_rpm"],
    anzeigen: keine_anzeigen,
    rechnen: |t| {
        apu_drehzahl(t);
        let laeuft = t.z("waehler").zip(t.z("egt")).map(|(w, egt)| w == 1.0 && egt > 350.0);
        t.setze_wenn("apu_running", laeuft);
    },
};

const APU_PMDG777: Regel = Regel {
    name: "PMDG 777 APU",
    passt: |e| aufgabe(e, "ABN-APU") && e.flugzeug.profil == "pmdg777",
    quellen: || vec![pmdg777("laeuft", offset_of!(Pmdg777XRawData, APURunning) as u32, Zahltyp::U8)],
    braucht: &["apu_pct_rpm"],
    anzeigen: keine_anzeigen,
    rechnen: |t| {
        apu_drehzahl(t);
        let laeuft = t.an("laeuft");
        t.setze_wenn("apu_running", laeuft);
    },
};

// ---- 3: alles aus dem HubHop-Abgleich ----------------------------------------
//
// Die ganze Auswertung des Clients (alle Muster) laeuft im Modul; es liest
// jede Quelle selbst und setzt jedes Feld, das eine Regel setzen darf.

thread_local! {
    static MSFS_SPERRE: RefCell<ms::StandardAnschnallSperre> = RefCell::default();
    static XP_STAND: RefCell<xp::XPlaneState> = RefCell::default();
}

/// Alles aus `s` setzen, was nicht gesperrt ist.
fn alles_setzen(t: &mut Takt, s: &SimSnapshot) {
    let Some(o) = sim_core::regelschicht::als_objekt(s) else { return };
    for (k, v) in o.into_iter().filter(|(k, _)| !GESPERRT.contains(&k.as_str())) {
        t.setze(&k, Some(v).filter(|v| !v.is_null()));
    }
    // Leer stehen sie nicht im JSON.
    if s.engine_signals.is_none() {
        t.setze::<Value>("engine_signals", None);
    }
}

/// Block der Hauptdefinition aus einzelnen Werten; fehlende Felder gelten
/// als nicht registriert.
pub fn msfs_block(werte: &BTreeMap<String, Wert>) -> (Vec<u8>, Vec<usize>) {
    let (mut block, mut fehlt) = (Vec::new(), Vec::new());
    for (i, f) in ms::TELEMETRY_FIELDS.iter().enumerate() {
        match (werte.get(&format!("h{i}")), f.kind) {
            (Some(Wert::Zahl(z)), ms::FieldKind::Float64) => block.extend(z.to_le_bytes()),
            (Some(Wert::Zahl(z)), ms::FieldKind::Int32) => block.extend((*z as i32).to_le_bytes()),
            (Some(Wert::Text(t)), ms::FieldKind::String256) => {
                let mut b = t.as_bytes().to_vec();
                b.resize(256, 0);
                block.extend(b);
            }
            _ => fehlt.push(i),
        }
    }
    (block, fehlt)
}

pub fn msfs_quellen() -> Vec<Quelle> {
    let mut q: Vec<Quelle> = ms::TELEMETRY_FIELDS
        .iter()
        .enumerate()
        .map(|(i, f)| match f.kind {
            ms::FieldKind::String256 => text_var(&format!("h{i}"), f.name),
            _ => var(&format!("h{i}"), f.name, f.unit),
        })
        .collect();
    q.extend(ms::OPTIONALE_FELDER.iter().enumerate().map(|(i, f)| var(&format!("o{i}"), f.name, f.unit)));
    q.extend(eingabe_events::POSITIVLISTE.iter().map(|n| ereignis(&format!("e:{n}"), n)));
    q
}

/// Wie der MSFS-Adapter: Block, optionale Werte und Input-Events auswerten.
pub fn msfs_auswerten(
    werte: &BTreeMap<String, Wert>,
    sim: Simulator,
    pfad: Option<&str>,
    sperre: &mut ms::StandardAnschnallSperre,
) -> SimSnapshot {
    let (block, fehlt) = msfs_block(werte);
    let mut opt = ms::OptionaleWerte::default();
    let mut events = BTreeMap::new();
    for (id, w) in werte {
        let Wert::Zahl(z) = w else { continue };
        if let Some(n) = id.strip_prefix("e:") {
            events.insert(n.to_string(), *z);
        } else if let Some(i) = id.strip_prefix('o').and_then(|i| i.parse::<usize>().ok()) {
            opt.einlesen(i, &z.to_le_bytes());
        }
    }
    ms::parse_mit_eingaben(&block, sim, pfad, &events, &opt, &fehlt, sperre)
}

const HUB_MSFS: Regel = Regel {
    name: "HubHop-Abgleich (MSFS)",
    passt: |e| ist_msfs(e) && aufgabe(e, "ABN-HUB"),
    quellen: msfs_quellen,
    braucht: &[],
    anzeigen: keine_anzeigen,
    rechnen: |t| {
        if t.ein.neu {
            MSFS_SPERRE.set(Default::default());
        }
        // Erst vollstaendig, dann rechnen.
        if t.ein.werte.len() < ms::TELEMETRY_FIELDS.len() {
            return;
        }
        let sim = if t.ein.sim == "Msfs2020" { Simulator::Msfs2020 } else { Simulator::Msfs2024 };
        let s = MSFS_SPERRE.with_borrow_mut(|sp| msfs_auswerten(&t.ein.werte, sim, t.ein.flugzeug.pfad.as_deref(), sp));
        alles_setzen(t, &s);
    },
};

fn xp_katalog(titel: Option<&str>) -> Vec<profile::ActiveEntry> {
    profile::build_active_catalog(titel.and_then(|t| profile::profile().iter().find(|p| p.matches_title(t))))
}

/// Wie der X-Plane-Adapter: jeden Dataref des Katalogs einsortieren.
pub fn xplane_auswerten(werte: &BTreeMap<String, Wert>, titel: Option<&str>, sim: Simulator, stand: &mut xp::XPlaneState) -> SimSnapshot {
    for (i, e) in xp_katalog(titel).iter().enumerate() {
        if let Some(Wert::Zahl(z)) = werte.get(&i.to_string()) {
            stand.profil_rohwert(e.field, &e.mapping, *z as f32);
        }
    }
    stand.to_snapshot(sim)
}

/// Quellen des X-Plane-Katalogs mit allen Profil-Ersetzungen: Das Flugzeug
/// steht beim ersten Takt fest, die Liste gilt fuer genau dieses.
fn xplane_quellen(titel: Option<&str>) -> Vec<Quelle> {
    xp_katalog(titel).iter().enumerate().map(|(i, e)| dataref(&i.to_string(), e.name)).collect()
}

const HUB_XPLANE: Regel = Regel {
    name: "HubHop-Abgleich (X-Plane)",
    passt: |e| ist_xplane(e) && aufgabe(e, "ABN-HUB"),
    quellen: Vec::new,
    braucht: &[],
    anzeigen: keine_anzeigen,
    rechnen: |t| {
        let titel = t.ein.flugzeug.titel.clone();
        if t.ein.neu {
            XP_STAND.set(Default::default());
            t.quellen_setzen(xplane_quellen(titel.as_deref()));
        }
        if t.ein.werte.is_empty() {
            return;
        }
        let sim = if t.ein.sim == "XPlane11" { Simulator::XPlane11 } else { Simulator::XPlane12 };
        let mut s = XP_STAND.with_borrow_mut(|st| xplane_auswerten(&t.ein.werte, titel.as_deref(), sim, st));
        // Kennung kommt vom Plugin bzw. der Web-API, nicht aus dem Katalog.
        s.aircraft_title = titel;
        s.aircraft_registration.clone_from(&t.ein.flugzeug.kennzeichen);
        s.aircraft_icao.clone_from(&t.ein.flugzeug.icao);
        alles_setzen(t, &s);
    },
};
