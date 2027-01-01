//! Dash 8-400 von tcplanes („DH8D-fs“, MSFS 2020/2024).
//!
//! Beleg: Quelltext des Flugzeugs (github.com/tcplanes/DH8D-fs, RC-12.3,
//! Commit 741fd62). Das Flugzeug rechnet Autopilot, Zeichen, APU und Warnungen
//! selbst und haelt die Standardwerte des Simulators dafuer auf 0 oder laesst
//! sie stehen. An echten Fluegen noch nicht gesehen.

use sim_core::apu_laeuft;
use sim_core::regelschicht::{Anzeige, AnzeigeArt, Eingabe, Quelle, Wert};

use crate::bau::*;

/// Steht auf 1, sobald die Systeme des Flugzeugs rechnen. Vorher (und in einer
/// Fassung ohne diese Variablen) sind alle Werte 0 und sagen nichts.
const BEREIT: &str = "L:DH8D_SYS_READY";

/// Was der Transponder wirklich sendet (vom Flugzeug geschrieben): 0 ohne
/// Strom, 1 Standby oder Ausfall, 3 ohne Hoehe, 4 mit Hoehe.
const SENDER: &str = "xpdr_sender";

/// Werte, die nur in Felder oder Texte eingehen.
const NUR_GELESEN: &[&str] = &[
    BEREIT,
    "L:DH8D_AP_ENGAGED",
    "L:DH8D_FMA_LAT",
    "L:DH8D_FMA_VERT",
    "L:DH8D_FMA_LAT_ARM",
    "L:DH8D_FMA_VERT_ARM",
    "L:DH8D_SIGN_BELTS_ON",
    "L:DH8D_SIGN_NOSMOKE_ON",
    "L:DH8D_MASTER_CAUT",
    "L:DH8D_MASTER_WARN",
    "L:DH8D_STALL_WARN",
    "L:DH8D_AUR_OVSPD",
    "L:DH8D_AUR_TOCFG",
    "L:DH8D_BARO_STD1",
    "L:DH8D_XPDR_MODE",
    "L:DH8D_SPLR_GND",
    "L:DH8D_BUG_V1",
    "L:DH8D_BUG_VR",
    "L:DH8D_BUG_V2",
    "L:DH8D_BUG_REF1",
    "L:DH8D_PERF_LDG_SET",
    "L:DH8D_PERF_VREF",
    "L:DH8D_PERF_VAPP",
    "L:DH8D_APU_STATE",
    "L:DH8D_APU_RPM",
    "L:DH8D_DOORS_OPEN",
    "L:DH8D_AFCS_EXCESS_DEV",
    "L:DH8D_FMS_TOD",
    "L:DH8D_ENG_RATING1",
    "L:DH8D_ENG_RATING2",
];

/// Variable (ohne `L:DH8D_`), Gruppe, Einheit, Stellen, de, en, it. Die
/// Kennung der Anzeige ist die Variable klein geschrieben.
type Zeile = (&'static str, &'static str, &'static str, u8, &'static str, &'static str, &'static str);

/// 1:1 angezeigte Zahlen.
const ZAHLEN: &[Zeile] = &[
    ("ENG_TRQ1", "triebwerke", "%", 1, "Drehmoment 1", "Torque 1", "Coppia 1"),
    ("ENG_TRQ2", "triebwerke", "%", 1, "Drehmoment 2", "Torque 2", "Coppia 2"),
    ("ENG_TRQ_BUG1", "triebwerke", "%", 1, "Drehmoment-Sollwert 1", "Torque bug 1", "Riferimento coppia 1"),
    ("ENG_TRQ_BUG2", "triebwerke", "%", 1, "Drehmoment-Sollwert 2", "Torque bug 2", "Riferimento coppia 2"),
    ("ENG_NP1", "triebwerke", "1/min", 0, "Propellerdrehzahl NP 1", "Propeller speed NP 1", "Giri elica NP 1"),
    ("ENG_NP2", "triebwerke", "1/min", 0, "Propellerdrehzahl NP 2", "Propeller speed NP 2", "Giri elica NP 2"),
    ("ENG_NH1", "triebwerke", "%", 1, "Gasgenerator NH 1", "High-pressure speed NH 1", "Giri alta pressione NH 1"),
    ("ENG_NH2", "triebwerke", "%", 1, "Gasgenerator NH 2", "High-pressure speed NH 2", "Giri alta pressione NH 2"),
    ("ENG_ITT1", "triebwerke", "°C", 0, "Turbinentemperatur ITT 1", "Turbine temperature ITT 1", "Temperatura turbina ITT 1"),
    ("ENG_ITT2", "triebwerke", "°C", 0, "Turbinentemperatur ITT 2", "Turbine temperature ITT 2", "Temperatura turbina ITT 2"),
    ("ENG_OILP1", "triebwerke", "psi", 0, "Öldruck 1", "Oil pressure 1", "Pressione olio 1"),
    ("ENG_OILP2", "triebwerke", "psi", 0, "Öldruck 2", "Oil pressure 2", "Pressione olio 2"),
    ("ENG_OIL_T1", "triebwerke", "°C", 0, "Öltemperatur 1", "Oil temperature 1", "Temperatura olio 1"),
    ("ENG_OIL_T2", "triebwerke", "°C", 0, "Öltemperatur 2", "Oil temperature 2", "Temperatura olio 2"),
    ("ENG_FF1", "sprit", "kg/h", 0, "Kraftstofffluss 1", "Fuel flow 1", "Flusso carburante 1"),
    ("ENG_FF2", "sprit", "kg/h", 0, "Kraftstofffluss 2", "Fuel flow 2", "Flusso carburante 2"),
    ("FUEL_USED_KG", "sprit", "kg", 0, "Verbraucht (Bordanzeige)", "Fuel used (aircraft)", "Carburante usato (velivolo)"),
    ("APU_EGT", "systeme", "°C", 0, "APU-Abgastemperatur", "APU EGT", "EGT APU"),
    ("CAB_ALT", "systeme", "ft", 0, "Kabinenhöhe", "Cabin altitude", "Quota cabina"),
    ("CAB_RATE", "systeme", "ft/min", 0, "Kabinen-Steigrate", "Cabin rate", "Variazione quota cabina"),
    ("CAB_DIFF", "systeme", "psi", 1, "Kabinen-Differenzdruck", "Cabin differential", "Pressione differenziale cabina"),
    ("CAB_T", "systeme", "°C", 1, "Kabinentemperatur", "Cabin temperature", "Temperatura cabina"),
    ("LDG_ALT_SEL", "systeme", "ft", 0, "Gewählte Landehöhe", "Selected landing altitude", "Quota atterraggio selezionata"),
    ("OXY_PSI", "systeme", "psi", 0, "Sauerstoff Besatzung", "Crew oxygen", "Ossigeno equipaggio"),
    ("DEICE_PSI", "systeme", "psi", 1, "Druck Enteisungsmatten", "De-ice boot pressure", "Pressione guaine antighiaccio"),
    ("HYD_P1", "systeme", "psi", 0, "Hydraulikdruck 1", "Hydraulic pressure 1", "Pressione idraulica 1"),
    ("HYD_P2", "systeme", "psi", 0, "Hydraulikdruck 2", "Hydraulic pressure 2", "Pressione idraulica 2"),
    ("HYD_P3", "systeme", "psi", 0, "Hydraulikdruck 3", "Hydraulic pressure 3", "Pressione idraulica 3"),
    ("CB_OUT", "systeme", "", 0, "Gezogene Sicherungen", "Open circuit breakers", "Interruttori aperti"),
    ("CB_TRIPPED", "systeme", "", 0, "Ausgelöste Sicherungen", "Tripped circuit breakers", "Interruttori scattati"),
    ("BRAKE_TEMP", "fahrwerk", "°C", 0, "Bremstemperatur links", "Brake temperature left", "Temperatura freni sinistra"),
    ("BRAKE_TEMP_R", "fahrwerk", "°C", 0, "Bremstemperatur rechts", "Brake temperature right", "Temperatura freni destra"),
    ("PARK_ACC_PSI", "fahrwerk", "psi", 0, "Druck Parkbremsspeicher", "Parking brake accumulator", "Accumulatore freno di stazionamento"),
    ("FMS_DIST", "autopilot", "NM", 1, "Nächster Wegpunkt", "Next waypoint distance", "Distanza prossimo punto"),
    ("FMS_XTK", "autopilot", "NM", 2, "Kursablage FMS", "FMS cross track", "Scostamento rotta FMS"),
    ("FMS_VDEV", "autopilot", "ft", 0, "Höhenablage VNAV", "VNAV deviation", "Scostamento VNAV"),
    ("PERF_VGA", "anflug", "kt", 0, "VGA (Tablet)", "VGA (tablet)", "VGA (tablet)"),
    ("GPWS_DH", "anflug", "ft", 0, "Entscheidungshöhe (DH)", "Decision height (DH)", "Altezza di decisione (DH)"),
];

/// 1:1 angezeigte Schalter und Lampen: ungleich 0 ist an.
const SCHALTER: &[Zeile] = &[
    ("YD_ENGAGED", "autopilot", "", 0, "Gierdämpfer", "Yaw damper", "Smorzatore d'imbardata"),
    ("AFCS_CAT2", "anflug", "", 0, "CAT II bereit (Dual FD)", "CAT II dual FD", "CAT II doppio FD"),
    ("ALT_ALERT", "autopilot", "", 0, "Höhenwarnung", "Altitude alert", "Avviso di quota"),
    ("AP_DISC_WARN", "autopilot", "", 0, "Autopilot-Trennwarnung", "Autopilot disconnect warning", "Avviso disinserimento autopilota"),
    ("STEEP_APPR", "anflug", "", 0, "Steilanflug", "Steep approach", "Avvicinamento ripido"),
    ("GPWS_TCF", "anflug", "", 0, "GPWS: zu tief vor der Bahn", "GPWS terrain clearance floor", "GPWS: troppo basso prima della pista"),
    ("ENG_AF_ARM", "triebwerke", "", 0, "Autofeather scharf", "Autofeather armed", "Messa in bandiera automatica armata"),
    ("DEICE_BOOTS", "systeme", "", 0, "Enteisungsmatten blasen", "De-ice boots inflating", "Guaine antighiaccio in funzione"),
    ("PROP_HEAT1", "systeme", "", 0, "Propellerheizung 1", "Propeller heat 1", "Riscaldamento elica 1"),
    ("PROP_HEAT2", "systeme", "", 0, "Propellerheizung 2", "Propeller heat 2", "Riscaldamento elica 2"),
    ("WSHLD_HEAT", "systeme", "", 0, "Scheibenheizung", "Windshield heat", "Riscaldamento parabrezza"),
    ("PACK_ON_FD", "systeme", "", 0, "Klimaanlage Cockpit", "Flight deck pack", "Climatizzazione cabina di pilotaggio"),
    ("PACK_ON_CAB", "systeme", "", 0, "Klimaanlage Kabine", "Cabin pack", "Climatizzazione cabina"),
    ("ELEC_EMER", "systeme", "", 0, "Notstrom", "Emergency power", "Alimentazione di emergenza"),
    ("FUEL_IMBALANCE", "sprit", "", 0, "Tanks ungleich (über 272 kg)", "Fuel imbalance (over 272 kg)", "Squilibrio carburante (oltre 272 kg)"),
    ("SPLR_FLT_TAXI", "steuerung", "", 0, "Spoilerschalter FLIGHT", "Spoiler switch FLIGHT", "Interruttore spoiler FLIGHT"),
];

/// Berechnete Anzeigen: Kennung, Gruppe, de, en, it.
const TEXTE: &[(&str, &str, &str, &str, &str)] = &[
    ("dh8d_fma_lat_arm", "autopilot", "Quer vorgewählt", "Lateral armed", "Laterale armato"),
    ("dh8d_fma_vert_arm", "autopilot", "Vertikal vorgewählt", "Vertical armed", "Verticale armato"),
    ("dh8d_apu_state", "systeme", "APU-Zustand", "APU state", "Stato APU"),
    ("dh8d_rating", "triebwerke", "Leistungsstufe", "Engine rating", "Regime motore"),
    ("dh8d_doors", "systeme", "Offene Türen", "Open doors", "Porte aperte"),
];

fn lv(kurz: &str) -> String {
    format!("L:DH8D_{kurz}")
}

fn kennung(kurz: &str) -> String {
    format!("dh8d_{}", kurz.to_lowercase())
}

fn quellen() -> Vec<Quelle> {
    let gezeigt = ZAHLEN.iter().chain(SCHALTER).map(|z| lvar(&lv(z.0)));
    let sender = var(SENDER, "TRANSPONDER STATE:1", "Number");
    NUR_GELESEN.iter().map(|n| lvar(n)).chain(gezeigt).chain([sender]).collect()
}

fn anzeigen() -> Vec<Anzeige> {
    let zeile = |art: AnzeigeArt| move |z: &Zeile| anzeige(&kennung(z.0), art, z.1, z.2, z.3, z.4, z.5, z.6);
    let mut a: Vec<Anzeige> = ZAHLEN.iter().map(zeile(AnzeigeArt::Zahl)).collect();
    a.extend(SCHALTER.iter().map(zeile(AnzeigeArt::Schalter)));
    a.extend(TEXTE.iter().map(|t| anzeige(t.0, AnzeigeArt::Text, t.1, "", 0, t.2, t.3, t.4)));
    a.push(anzeige("dh8d_fms_tod", AnzeigeArt::Zahl, "autopilot", "NM", 1, "Entfernung zum Sinkflugbeginn", "Distance to top of descent", "Distanza inizio discesa"));
    a.push(anzeige("dh8d_dev_loc", AnzeigeArt::Schalter, "anflug", "", 0, "Ablagewarnung Landekurs", "Excess localizer deviation", "Scostamento eccessivo localizzatore"));
    a.push(anzeige("dh8d_dev_gs", AnzeigeArt::Schalter, "anflug", "", 0, "Ablagewarnung Gleitweg", "Excess glideslope deviation", "Scostamento eccessivo sentiero"));
    a
}

fn quer(n: i64) -> Option<&'static str> {
    Some(match n {
        1 => "WINGS LVL",
        2 => "ROLL",
        3 => "HDG HOLD",
        4 => "HDG SEL",
        5 | 6 => "VOR",
        7 | 12 => "VOR APP",
        8 => "LOC",
        9 => "BC",
        10 => "LNAV",
        11 => "GA",
        _ => return None,
    })
}

fn vertikal(n: i64) -> Option<&'static str> {
    Some(match n {
        1 => "PITCH",
        2 => "GA",
        3 => "IAS",
        4 => "V/S",
        5 => "ALT",
        6 => "ALT*",
        7 => "G/S",
        8 => "VNAV",
        _ => return None,
    })
}

/// Namen der gesetzten Bits.
fn bits(maske: i64, namen: &[&str]) -> String {
    let an = namen.iter().enumerate().filter(|(i, _)| maske >> i & 1 == 1);
    an.map(|(_, n)| *n).collect::<Vec<_>>().join(", ")
}

/// Startgeschwindigkeiten gelten erst, wenn sie so lange stehen: Beim Drehen
/// am Knopf kaeme sonst jeder Zwischenwert ins Flugprotokoll.
const V_RUHIG_MS: i64 = 5_000;

fn geschwindigkeiten(t: &mut Takt) {
    let v = ["V1", "VR", "V2"].map(|n| t.z(&format!("L:DH8D_BUG_{n}")).filter(|v| *v > 0.0).map(f64::round));
    let summe = v.iter().fold(0.0, |s, v| s * 1000.0 + v.unwrap_or(0.0));
    let gleich = t.gemerkt("dash8/v") == Some(summe);
    t.merken("dash8/v", summe);
    let gilt = v.iter().all(Option::is_some) && t.seit("v", gleich) >= V_RUHIG_MS;
    for (feld, v) in ["v1_kt", "vr_kt", "v2_kt"].into_iter().zip(v) {
        t.setze(feld, v.filter(|_| gilt));
    }

    // REF1 traegt beim Start VFRI, nach „Senden“ der Landedaten VREF. Nur wenn
    // beides zusammenpasst, gehoeren die Landedaten zu diesem Anflug.
    let vref = t.z("L:DH8D_PERF_VREF").filter(|v| *v > 0.0).map(f64::round);
    let marke = t.z("L:DH8D_BUG_REF1").map(f64::round);
    let gesendet = t.an("L:DH8D_PERF_LDG_SET") == Some(true) && vref.is_some() && vref == marke;
    let vapp = t.z("L:DH8D_PERF_VAPP").filter(|v| *v > 0.0).map(f64::round);
    // Das Flugzeug loescht die Landedaten nie. Was schon am Boden stand, kann
    // vom vorigen Flug sein und gilt erst nach einer Aenderung in der Luft.
    let jetzt = if gesendet { vref.unwrap_or(0.0) } else { 0.0 };
    if t.feld_an("on_ground") != Some(false) || t.gemerkt("dash8/vref_boden").is_some_and(|alt| alt != jetzt) {
        t.merken("dash8/vref_boden", if t.feld_an("on_ground") != Some(false) { jetzt } else { 0.0 });
    }
    let gilt = gesendet && t.feld_an("on_ground") == Some(false) && t.gemerkt("dash8/vref_boden") != vref;
    t.setze("vref_kt", vref.filter(|_| gilt));
    t.setze("vapp_kt", vapp.filter(|_| gilt));
}

fn autopilot(t: &mut Takt) {
    let Some(ap) = t.an("L:DH8D_AP_ENGAGED") else { return };
    let lat = t.z("L:DH8D_FMA_LAT").unwrap_or(0.0) as i64;
    let vert = t.z("L:DH8D_FMA_VERT").unwrap_or(0.0) as i64;
    t.setze("autopilot_master", Some(ap));
    t.setze("autopilot_heading", Some(ap && matches!(lat, 3 | 4)));
    // Wie im Flugzeug (afcs.cpp): LOC ist erst mit Gleitweg ein Anflug.
    let gleitweg = vert == 7 || t.z("L:DH8D_FMA_VERT_ARM").is_some_and(|m| m as i64 & 2 != 0);
    t.setze("autopilot_nav", Some(ap && (matches!(lat, 5 | 6 | 10) || lat == 8 && !gleitweg)));
    t.setze("autopilot_approach", Some(ap && (matches!(lat, 7 | 12) || lat == 8 && gleitweg)));
    t.setze("autopilot_altitude", Some(ap && matches!(vert, 5 | 6)));
    t.setze("fma_lateral_mode", quer(lat));
    t.setze("fma_vertical_mode", vertikal(vert));

    let lat_arm = t.z("L:DH8D_FMA_LAT_ARM").and_then(|n| quer(n as i64)).unwrap_or("");
    let vert_arm = t.z("L:DH8D_FMA_VERT_ARM").unwrap_or(0.0) as i64;
    t.zeige("dh8d_fma_lat_arm", Some(Wert::Text(lat_arm.into())));
    t.zeige("dh8d_fma_vert_arm", Some(Wert::Text(bits(vert_arm, &["ALT SEL", "G/S", "VNAV"]))));
}

fn apu(t: &mut Takt) {
    let Some(zustand) = t.z("L:DH8D_APU_STATE").map(|z| z as i64) else { return };
    let drehzahl = t.z("L:DH8D_APU_RPM").map(|v| runden(v, 0) as f32);
    // 6 = Auslaufen nach dem Ausschalten.
    let schalter = Some((1..=5).contains(&zustand));
    t.setze("apu_switch", schalter);
    t.setze("apu_pct_rpm", drehzahl);
    t.setze("apu_running", apu_laeuft(schalter, drehzahl));
    let text = ["OFF", "TEST", "READY", "START", "RUN", "COOLDOWN", "RUN-DOWN"].get(zustand as usize);
    t.zeige("dh8d_apu_state", text.map(|s| Wert::Text(s.to_string())));
}

fn warnungen(t: &mut Takt) {
    for (feld, quelle) in [
        ("master_caution", "L:DH8D_MASTER_CAUT"),
        ("master_warning", "L:DH8D_MASTER_WARN"),
        ("takeoff_config_warning", "L:DH8D_AUR_TOCFG"),
        ("baro_std", "L:DH8D_BARO_STD1"),
        ("ground_spoilers_active", "L:DH8D_SPLR_GND"),
    ] {
        let an = t.an(quelle);
        t.setze(feld, an);
    }
    // Ab 9800 ft Kabinenhoehe (air.cpp); die Leuchte ginge auch beim Lampentest an.
    let kabine = t.z("L:DH8D_CAB_ALT").map(|h| h > 9800.0);
    t.setze("cabin_altitude_warning", kabine);
    // Am Boden loesen die Testknoepfe beide Warnungen aus.
    let fliegt = t.feld_an("on_ground") == Some(false);
    for (feld, quelle) in [("stall_warning", "L:DH8D_STALL_WARN"), ("overspeed_warning", "L:DH8D_AUR_OVSPD")] {
        let an = t.an(quelle).map(|an| an && fliegt);
        t.setze_wenn(feld, an);
    }
}

/// Auf die angezeigten Stellen: Jeder Takt steht im Flug-Log, und volle
/// Nachkommastellen lassen sich nicht packen.
fn runden(v: f64, stellen: u8) -> f64 {
    let m = 10f64.powi(i32::from(stellen));
    (v * m).round() / m
}

fn uebrige_anzeigen(t: &mut Takt) {
    for z in ZAHLEN {
        let w = t.z(&lv(z.0)).map(|v| Wert::Zahl(runden(v, z.3)));
        t.zeige(&kennung(z.0), w);
    }
    for z in SCHALTER {
        let w = t.an(&lv(z.0)).map(Wert::Schalter);
        t.zeige(&kennung(z.0), w);
    }
    // -1 = kein Sinkflugbeginn.
    let tod = t.z("L:DH8D_FMS_TOD").filter(|v| *v >= 0.0).map(|v| Wert::Zahl(runden(v, 1)));
    t.zeige("dh8d_fms_tod", tod);
    if let Some(m) = t.z("L:DH8D_AFCS_EXCESS_DEV").map(|m| m as i64) {
        t.zeige("dh8d_dev_loc", Some(Wert::Schalter(m & 1 != 0)));
        t.zeige("dh8d_dev_gs", Some(Wert::Schalter(m & 2 != 0)));
    }
    if let Some(m) = t.z("L:DH8D_DOORS_OPEN").map(|m| m as i64) {
        let namen = ["FWD PAX", "AFT PAX", "AFT BAGG", "FWD BAGG", "EMER EXIT", "AFT SVC"];
        t.zeige("dh8d_doors", Some(Wert::Text(bits(m, &namen))));
    }
    if let (Some(a), Some(b)) = (t.z("L:DH8D_ENG_RATING1"), t.z("L:DH8D_ENG_RATING2")) {
        let name = |r: f64| ["---", "MCR", "MCL", "NTOP", "RTOP", "MTOP"].get(r as usize).copied().unwrap_or("?");
        let text = if a == b { name(a).to_string() } else { format!("{} / {}", name(a), name(b)) };
        t.zeige("dh8d_rating", Some(Wert::Text(text)));
    }
}

pub const DASH8: Regel = Regel {
    name: "tcplanes Dash 8-400",
    passt: |e: &Eingabe| ist_msfs(e) && (pfad_hat(&e.flugzeug, "dh8d-fs") || titel_hat(&e.flugzeug, &["dh8d-fs"])),
    quellen,
    braucht: &["on_ground"],
    anzeigen,
    rechnen: |t| {
        if t.an(BEREIT) != Some(true) {
            return;
        }
        autopilot(t);
        apu(t);
        warnungen(t);
        geschwindigkeiten(t);
        for (feld, quelle) in [("seatbelts_sign", "L:DH8D_SIGN_BELTS_ON"), ("no_smoking_sign", "L:DH8D_SIGN_NOSMOKE_ON")] {
            let an = t.an(quelle).map(|an| if an { 2u64 } else { 0 });
            t.setze(feld, an);
        }
        let knopf = t.z("L:DH8D_XPDR_MODE").and_then(|m| ["STBY", "ALT-OFF", "ALT", "TA", "TA-RA"].get(m as usize).copied());
        let stellung = match t.z(SENDER).map(|z| z as i64) {
            Some(0) => Some("OFF"),
            Some(1) => Some("STBY"),
            Some(3) => Some("ALT-OFF"),
            _ => knopf,
        };
        t.setze("xpdr_mode_label", stellung);
        // Gibt es in diesem Flugzeug nicht: keine Autobrake, und die
        // Bodenspoiler fahren ohne Scharfschalten aus.
        t.setze("autobrake", None::<&str>);
        t.setze("spoilers_armed", None::<bool>);
        uebrige_anzeigen(t);
    },
};
