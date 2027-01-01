//! Das Regelmodul des Pakets (`bundle/module/regeln.wasm`).
#![cfg(not(feature = "abnahme"))]

use bewertung_host::{Host, Instanz};
use serde_json::{json, Value};

const FUEL: u64 = 200_000_000;

fn wasm() -> Vec<u8> {
    let p = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../bundle/module/regeln.wasm");
    std::fs::read(p).expect("bundle/module/regeln.wasm")
}

fn instanz(wasm: &[u8]) -> Instanz {
    Host::neu_mit(wasm, &["memory", "alloc", "regeln"]).unwrap().instanz("regeln", FUEL).unwrap()
}

fn takt(i: &mut Instanz, e: &Value) -> Value {
    serde_json::from_str(&i.aufrufen(&e.to_string(), FUEL).unwrap().0).unwrap()
}

/// Ein Takt: Sekunde, Felder des Snapshots, Quellenwerte.
type Takt = (i64, Value, Value);

fn folge(sim: &str, profil: &str, takte: &[Takt]) -> Vec<Value> {
    let e = |neu: bool, t: &Takt| {
        json!({"schnittstelle": 1, "neu": neu, "jetzt_ms": t.0 * 1000, "sim": sim,
            "flugzeug": {"titel": "X", "profil": profil}, "felder": t.1, "werte": t.2})
    };
    std::iter::once(e(true, &(0, json!({}), json!({})))).chain(takte.iter().map(|t| e(false, t))).collect()
}

const N1: &str = "L:INI_APU_N1";
const A22X: &str = "L:A22X APU RPM";

fn ini(takte: &[(i64, bool, f64)]) -> Vec<Value> {
    folge("Msfs2024", "ini_a350", &takte.iter().map(|(s, an, n)| (*s, json!({"apu_switch": an}), json!({N1: n}))).collect::<Vec<_>>())
}

fn a220(takte: &[(i64, bool, f64)]) -> Vec<Value> {
    folge("Msfs2024", "synaptic_a220", &takte.iter().map(|(s, an, n)| (*s, json!({"apu_switch": an}), json!({A22X: n}))).collect::<Vec<_>>())
}

fn pmdg(takte: &[u8]) -> Vec<Value> {
    folge("Msfs2024", "pmdg737", &takte.iter().map(|z| (1, json!({"no_smoking_sign": z}), json!({}))).collect::<Vec<_>>())
}

fn fenix(takte: &[(f64, bool)]) -> Vec<Value> {
    folge("Msfs2024", "fenix_a321", &takte.iter().map(|(q, b)| (1, json!({"qnh_hpa": q, "on_ground": b}), json!({}))).collect::<Vec<_>>())
}

fn mit_titel(sim: &str, titel: &str, takte: &[Takt]) -> Vec<Value> {
    let mut f = folge(sim, "default", takte);
    f.iter_mut().for_each(|e| e["flugzeug"]["titel"] = json!(titel));
    f
}

fn mit_pfad(profil: &str, pfad: &str, takte: &[Takt]) -> Vec<Value> {
    let mut f = folge("Msfs2024", profil, takte);
    f.iter_mut().for_each(|e| e["flugzeug"]["pfad"] = json!(pfad));
    f
}

/// Folge mit nur einem Feld.
fn feld(sim: &str, profil: &str, name: &str, takte: &[(i64, Value)]) -> Vec<Value> {
    folge(sim, profil, &takte.iter().map(|(s, w)| (*s, json!({name: w}), json!({}))).collect::<Vec<_>>())
}

fn fahrwerk(takte: &[(f64, Option<f64>)]) -> Vec<Value> {
    let werte = |e: &Option<f64>| e.map_or(json!({}), |e| json!({"fahrwerk_einziehbar": e}));
    folge("Msfs2020", "default", &takte.iter().map(|(g, e)| (1, json!({"gear_position": g}), werte(e))).collect::<Vec<_>>())
}

/// Takte ueber alle ausgelieferten Regeln, je Flugzeug eine Folge.
fn faelle() -> Vec<Vec<Value>> {
    vec![
        folge("Msfs2024", "pmdg777", &[(1, json!({}), json!({}))]),
        folge("XPlane12", "default", &[]),
        ini(&[(1, false, 0.0), (2, true, 0.0), (5, true, 48.5), (30, true, 100.0), (60, false, 60.0), (90, false, 0.0)]),
        ini(&[(1, true, 0.0), (15, true, 0.0), (16, true, 0.0)]),
        a220(&[(1, true, 0.0), (5, true, 60.0), (10, true, 99.0), (24, true, 99.0), (25, true, 100.0), (40, false, 50.0)]),
        a220(&[(1, true, 100.0), (2, true, 24_000.0), (30, true, 100.0), (60, true, 100.0)]),
        pmdg(&[0, 0, 1, 0]),
        ini(&[(1, true, 0.0), (20, true, 0.0), (22, true, 8.0), (40, true, 100.0), (50, true, 40.0), (60, false, 0.0), (70, true, 0.0), (90, true, 0.0)]),
        fenix(&[(1013.25, true), (1013.0, true), (1022.0, false), (1013.25, false), (1013.1875, false), (1013.0, false), (1032.0, false), (1013.25, true)]),
        folge("Msfs2024", "fenix_a320", &[(1, json!({}), json!({}))]),
        // 10–12: Fahrwerk fest, einziehbar, fest gemeldet aber beweglich
        fahrwerk(&[(0.0, None), (1.0, Some(0.0)), (0.0, Some(0.0))]),
        fahrwerk(&[(1.0, Some(1.0)), (0.0, Some(1.0))]),
        fahrwerk(&[(1.0, Some(0.0)), (0.5, Some(0.0)), (0.0, Some(0.0))]),
        // 13–14: Avionik
        feld("Msfs2024", "blue_bird757", "avionics_master", &[(1, json!(false)), (2, json!(true)), (3, json!(false)), (4, Value::Null)]),
        mit_titel("Msfs2024", "A400M Cargo", &[(1, json!({"avionics_master": false}), json!({}))]),
        // 15–17: Pitotheizung X-Plane
        mit_titel("XPlane12", "Boeing 777-Freighter", &[(1, json!({"pitot_heat": false}), json!({})), (2, json!({"pitot_heat": true}), json!({})), (3, json!({"pitot_heat": false}), json!({}))]),
        mit_titel("XPlane12", "Dassault Aviation Falcon 8X", &[(1, json!({"pitot_heat": false}), json!({}))]),
        mit_titel("Msfs2024", "777F", &[(1, json!({"pitot_heat": false}), json!({}))]),
        // 18–20: A330, MD-11, E-Jet
        folge("Msfs2024", "ini_a330", &[(0u8, false), (0, true), (1, false), (2, true), (0, false)].map(|(n, p)| (1, json!({"engines_running": n, "pitot_heat": p}), json!({})))),
        feld("Msfs2024", "tfdi_md11", "pitot_heat", &[(1, json!(false)), (2, json!(true)), (5, json!(false)), (8, json!(true)), (11, json!(false)), (70, json!(false)), (71, json!(false))]),
        folge("Msfs2024", "fss_ejet", &[(1, false, false), (2, true, true), (5, false, true), (8, false, false), (66, false, false), (70, false, false)].map(|(s, w, e)| (s, json!({"wing_anti_ice": w, "engine_anti_ice": e, "avionics_master": true}), json!({})))),
        // 21: 787
        mit_titel("Msfs2024", "Boeing 787-9 (RR)", &[(false, true, "V/S"), (false, false, "V/S"), (true, false, "V/S"), (true, false, "FLCH")].map(|(b, a, m)| (1, json!({"on_ground": b, "autopilot_master": a, "fma_vertical_mode": m}), json!({})))),
        // 22–23: FBW, gleiches Profil
        mit_pfad("fbw_a32nx", "SimObjects\\Airplanes\\FlyByWire_A380_842\\aircraft.CFG", &[(1, json!({"avionics_master": false}), json!({}))]),
        mit_pfad("fbw_a32nx", "SimObjects\\Airplanes\\FlyByWire_A320_NEO\\aircraft.CFG", &[(1, json!({"avionics_master": false}), json!({}))]),
        // 24: PMDG 737, Hebelstufe gegen Zeiger
        folge("Msfs2024", "pmdg737", &[(8u8, Some("5")), (0, Some("40")), (8, Some("UP")), (7, Some("30")), (8, Some("")), (8, None)].map(|(i, z)| {
            let mut f = json!({"flap_handle_index": i, "flap_num_positions": 8});
            z.into_iter().for_each(|z| f["pmdg.flap_handle_label"] = json!(z));
            (1, f, json!({}))
        })),
        // 25–28: Dash 8 von tcplanes: Reiseflug, Ablauf, nicht bereit, fremde Dash 8
        dash8(&[(1, false, json!({"AP_ENGAGED": 1, "YD_ENGAGED": 1, "FMA_LAT": 10, "FMA_VERT": 5, "FMA_LAT_ARM": 8, "FMA_VERT_ARM": 6,
            "SIGN_BELTS_ON": 1, "XPDR_MODE": 4, "BARO_STD1": 1, "ENG_TRQ1": 71.5437, "ENG_RATING1": 1, "ENG_RATING2": 2,
            "FMS_TOD": -1, "DOORS_OPEN": 9, "AFCS_EXCESS_DEV": 2}))]),
        dash8(&[
            (1, true, json!({"APU_STATE": 3, "APU_RPM": 40, "STALL_WARN": 1, "AUR_OVSPD": 1, "BUG_V1": 110, "BUG_VR": 112, "BUG_V2": 118})),
            (2, true, json!({"APU_STATE": 4, "APU_RPM": 100, "BUG_V1": 110, "BUG_VR": 112, "BUG_V2": 118})),
            (7, true, json!({"APU_STATE": 6, "APU_RPM": 60, "BUG_V1": 110, "BUG_VR": 112, "BUG_V2": 118})),
            (8, false, json!({"STALL_WARN": 1, "AP_ENGAGED": 0, "FMA_LAT": 4, "PERF_LDG_SET": 1, "PERF_VREF": 121.4, "PERF_VAPP": 126, "BUG_REF1": 135})),
            (9, false, json!({"AP_ENGAGED": 1, "FMA_LAT": 8, "FMA_VERT": 7, "PERF_LDG_SET": 1, "PERF_VREF": 121.4, "PERF_VAPP": 126, "BUG_REF1": 121})),
        ]),
        dash8(&[(1, true, json!({"SYS_READY": 0, "SIGN_BELTS_ON": 1}))]),
        mit_titel("Msfs2024", "Majestic Dash 8 Q400", &[(1, json!({"on_ground": true}), json!({"L:DH8D_SYS_READY": 1}))]),
        // 29: Transponder (Knopf, Sender); 30: Kabine; 31: LOC ohne und mit Gleitweg; 32: zweiter Flug
        dash8(&[(1, 3), (4, 4), (4, 1), (4, 0), (4, 3), (0, 1), (2, 4)].map(|(k, s)| (1, true, json!({"XPDR_MODE": k, "xpdr_sender": s})))),
        dash8(&[(1, true, json!({"CAB_ALT": 300.4, "MASTER_WARN": 1})), (2, false, json!({"CAB_ALT": 9801}))]),
        dash8(&[(8, 1, 0), (8, 1, 2), (8, 7, 0)].map(|(l, v, a)| (1, false, json!({"AP_ENGAGED": 1, "FMA_LAT": l, "FMA_VERT": v, "FMA_VERT_ARM": a})))),
        dash8(&[(true, 121, 121), (false, 121, 121), (false, 124, 121), (false, 124, 124), (false, 121, 121), (true, 121, 121), (false, 121, 121)]
            .map(|(b, v, r)| (1, b, json!({"PERF_LDG_SET": 1, "PERF_VREF": v, "PERF_VAPP": v + 5, "BUG_REF1": r})))),
        // 33-36: DC-10 von Aero Dynamics: Reiseflug, ganzer Flug, KC-10 und MD-10, Cockpit nicht geladen
        dc10("DC-10-30 Late", &[(1, json!({"AD_P_AUTOP": 2, "AD_C_AUTOP": 1, "AD_AP_ATS1": 1, "AD_AP_ALT": 33000, "AD_AP_HDG": 271, "AD_AP_SPD": 280, "AD_AP_VSI": -1200,
            "AD_AP_BANK": 4, "AD_P_THRUST_MODE": 6, "AD_IGNITION_SW": 2, "AD_P_ENG2_N1_NEED": 97.4321, "AD_FE_CABINALT": 65.432, "AD_FE_HYDROPRES1": 2987.6, "AD_STAB_POS": 3.14159,
            "AD_SEATBELT": 1, "AD_NOSMOKE": 1, "INF_XPDR_DIGITAL_ACTIVE": 1, "AD_TRANS_NEW_MODE": 4, "AD_METERSEL": 1, "AD_ANTI_ICE_ENG2": 1, "AD_FE_WINGANTICE": 1, "AD_FE_BAT": 1,
            "AD_P_AP1_E": 1, "AD_FELFWDDR_E": 1, "AD_FECGODRB_E": 1, "AD_YD_A_UPPER": 1, "AD_YD_B_LOWER": 1, "AD_LDG_LT_L_POS": 2, "AD_P_RADKNOB": 200}))]),
        dc10("DC-10-30 Late", &[
            (0, json!({"AD_PARKING_BRAKE": 0, "DC_AUTO_BRAKES": 1})),
            (1, json!({"AD_PARKING_BRAKE": 1, "AD_FE_APUSTART": 1, "AERO_APU_N2": 40, "DC_AUTO_BRAKES": 1})),
            (60, json!({"AD_PARKING_BRAKE": 1, "AD_FE_APUSTART": 1, "AERO_APU_N2": 100, "DC_AUTO_BRAKES": 0})),
            (60, json!({"AD_FLAP_HANDLE_COMMANDED_POSITION": 18.5, "AD_SLAT_HANDLE_COMMANDED_POSITION": 50, "DC_AUTO_BRAKES": 0, "DC_AUTO_BRAKES_ARM": 1, "AD_SPOILER_ARM": 1})),
            (60, json!({"AD_SLAT_HANDLE_COMMANDED_POSITION": 50, "DC_AUTO_BRAKES": 1})),
            (60, json!({"DC_AUTO_BRAKES": 1})),
            (60, json!({"AD_FLAP_HANDLE_COMMANDED_POSITION": 22, "AD_SLAT_HANDLE_COMMANDED_POSITION": 50, "DC_AUTO_BRAKES": 2})),
            (60, json!({"AD_FLAP_HANDLE_COMMANDED_POSITION": 35, "AD_SLAT_HANDLE_COMMANDED_POSITION": 100, "DC_AUTO_BRAKES": 2, "DC_AUTO_BRAKES_ARM": 1, "AD_SPOILER_ARM": 1})),
            (60, json!({"AD_FLAP_HANDLE_COMMANDED_POSITION": 50, "AD_SLAT_HANDLE_COMMANDED_POSITION": 100, "DC_AUTO_BRAKES": 2, "DC_AUTO_BRAKES_ARM": 1})),
            (60, json!({"AD_PARKING_BRAKE": 1, "INF_PMS_ON_ACTIVE": 1})),
        ]),
        dc10("DC-10-30 KC-10A", &[(1, json!({"INF_FAMILY_KC10": 1, "AD_SEATBELTS": 1, "AD_SEATBELT": 0, "DC_AUTO_BRAKES": 2, "DC_AUTO_BRAKES_ARM": 1, "AD_P_AUTOP": 1, "INF_XPDR_DIGITAL_ACTIVE": 1}))]),
        dc10("MD-10-30", &[(1, json!({"INF_FAMILY_MD10": 1, "AD_SEATBELTS_ALRT": 2, "AD_NO_SMOKE_ALRT": 1, "AD_P_AUTOP": 2, "AERO_APU_N2": 99.6, "AD_EMER_LTS": 1, "AD_FLAP_HANDLE_COMMANDED_POSITION": 35}))]),
        dc10("DC-10-30 Late", &[(1, json!({"AD_LANDING_GEAR_POSITION_INIT_DONE": 0, "AD_P_AUTOP": 2}))]),
        // 38: eine andere DC-10; 39: alter Transponder
        mit_titel("Msfs2024", "Hangar Addons DC-10-40", &[(1, json!({}), json!({"L:AD_LANDING_GEAR_POSITION_INIT_DONE": 1}))]),
        dc10("DC-10-10 Early", &[(0, 1), (1, 0), (2, 1)].map(|(m, h)| (1, json!({"INF_XPDR_ANALOG_ACTIVE": 1, "AD_TRANS_OLD_MODE": m, "AD_TRANS_OLD_ALTRPTS": h})))),
    ]
}

/// Dash 8 von tcplanes: alle bestellten Variablen 0, bis auf `SYS_READY` und die genannten.
fn dash8(takte: &[(i64, bool, Value)]) -> Vec<Value> {
    let pfad = "SimObjects\\Airplanes\\DH8D-fs\\presets\\x\\aircraft.cfg";
    let start = mit_pfad("default", pfad, &[]);
    let quellen = takt(&mut instanz(&wasm()), &start[0])["quellen"].clone();
    let takte: Vec<Takt> = takte
        .iter()
        .map(|(s, boden, w)| {
            let mut werte = json!({"fahrwerk_einziehbar": 1, "L:DH8D_SYS_READY": 1, "xpdr_sender": 4});
            for q in quellen.as_array().unwrap() {
                let id = q["id"].as_str().unwrap();
                if werte.get(id).is_none() {
                    werte[id] = json!(0);
                }
            }
            for (k, v) in w.as_object().unwrap() {
                let id = if k == "xpdr_sender" { k.clone() } else { format!("L:DH8D_{k}") };
                assert!(werte.get(&id).is_some(), "{id} ist nicht bestellt");
                werte[&id] = v.clone();
            }
            (*s, json!({"on_ground": boden, "gear_position": 0.0}), werte)
        })
        .collect();
    mit_pfad("default", pfad, &takte)
}

/// Aero Dynamics: alle bestellten Variablen 0, bis auf „Cockpit geladen“ und die genannten.
fn dc10(muster: &str, takte: &[(i64, Value)]) -> Vec<Value> {
    let titel = format!("Aero Dynamics {muster}");
    let start = mit_titel("Msfs2024", &titel, &[]);
    let quellen = takt(&mut instanz(&wasm()), &start[0])["quellen"].clone();
    let takte: Vec<Takt> = takte
        .iter()
        .map(|(s, w)| {
            let mut werte = json!({"fahrwerk_einziehbar": 1, "L:AD_LANDING_GEAR_POSITION_INIT_DONE": 1});
            for q in quellen.as_array().unwrap() {
                let id = q["id"].as_str().unwrap();
                if werte.get(id).is_none() {
                    werte[id] = json!(0);
                }
            }
            for (k, v) in w.as_object().unwrap() {
                let id = format!("L:{k}");
                assert!(werte.get(&id).is_some(), "{id} ist nicht bestellt");
                werte[&id] = v.clone();
            }
            (*s, json!({"on_ground": false, "gear_position": 0.0, "parking_brake": true}), werte)
        })
        .collect();
    mit_titel("Msfs2024", &titel, &takte)
}

fn felder(folge: &[Value]) -> Vec<Value> {
    let mut i = instanz(&wasm());
    folge.iter().map(|e| takt(&mut i, e)["felder"].clone()).skip(1).collect()
}

fn apu(pct: Value, laeuft: Value) -> Value {
    json!({"apu_pct_rpm": pct, "apu_running": laeuft})
}

/// `modul-bauen.sh regeln --pruefen`: frisch gebaut, Ablage und Quellstand
/// rechnen gleich.
#[test]
fn frisch_gebautes_modul_rechnet_wie_das_eingecheckte() {
    let mut staende = vec![wasm()];
    if let Ok(p) = std::env::var("REGELN_WASM_FRISCH") {
        staende.push(std::fs::read(p).unwrap());
    }
    for w in &staende {
        for folge in faelle() {
            let mut i = instanz(w);
            for e in folge {
                let nativ: Value = serde_json::from_str(&regeln_wasm::takt_json(&e.to_string())).unwrap();
                assert_eq!(takt(&mut i, &e), nativ, "{e}");
            }
        }
    }
}

#[test]
fn ohne_passende_regel_kostet_es_nichts() {
    let a = takt(&mut instanz(&wasm()), &folge("Msfs2024", "pmdg777", &[])[0]);
    assert_eq!((&a["quellen"], &a["takt_ms"], &a["felder"]), (&json!([]), &json!(60_000), &json!({})));
}

/// iniBuilds: hochdrehen, laufen, aus — „laeuft“ kommt einmal, nicht schon
/// beim Einschalten.
#[test]
fn inibuilds_apu_drehzahl() {
    let nichts = || json!({});
    assert_eq!(
        felder(&faelle()[2]),
        [nichts(), apu(Value::Null, Value::Null), apu(json!(48.5), json!(false)), apu(json!(100.0), json!(true)), nichts(), nichts()]
    );
    // Gibt es die Variable nicht, gilt nach 15 s wieder die eingebaute Logik.
    assert_eq!(felder(&faelle()[3]), [apu(Value::Null, Value::Null), apu(Value::Null, Value::Null), nichts()]);
}

/// Hauptschalter an, START erst nach dem Rueckfall: kein „aus“ zwischen
/// „laeuft“ (eingebaut) und der echten Drehzahl. Danach gilt nur noch sie.
#[test]
fn inibuilds_apu_spaeter_start_ohne_falsche_abschaltung() {
    assert_eq!(
        felder(&faelle()[7]),
        [
            apu(Value::Null, Value::Null),
            json!({}),
            json!({"apu_pct_rpm": 8.0}),
            apu(json!(100.0), json!(true)),
            apu(json!(40.0), json!(false)),
            json!({}),
            apu(json!(0.0), json!(false)),
            apu(json!(0.0), json!(false)),
        ]
    );
}

/// A220: Prozent erst nach 15 s bei rund 100, eine andere Skala nie.
#[test]
fn a220_apu_drehzahl_belegt_ihre_skala_selbst() {
    let f = felder(&faelle()[4]);
    assert_eq!(f[..4], vec![json!({}); 4]);
    assert_eq!(f[4..], [apu(json!(100.0), json!(true)), apu(json!(50.0), json!(false))]);
    assert_eq!(felder(&faelle()[5]), vec![json!({}); 4]);
}

/// Der Wahlschalter der PMDG 737 meldet richtig (Flug Avo40YRp11w7DoPR vom
/// 23.12.2026: 1, 0, 1 bei laufendem SDK). Auch ein „aus“ vor der ersten Bewegung bleibt stehen.
#[test]
fn pmdg737_rauchzeichen_bleibt_unangetastet() {
    assert_eq!(felder(&faelle()[6]), vec![json!({}); 4]);
}

/// Fenix: Flug 8aGXBVaN0D614oBv vom 23.12.2026 stand den ganzen Reiseflug auf
/// QNH, weil der Knopf nur beim Druecken 1 war.
#[test]
fn fenix_standard_kommt_aus_dem_druck() {
    let std = |v: Value| json!({"baro_std": v});
    let (an, aus, offen) = (|| std(json!(true)), || std(json!(false)), || std(Value::Null));
    assert_eq!(felder(&faelle()[8]), [offen(), aus(), aus(), an(), aus(), aus(), aus(), offen()]);
    assert_eq!(felder(&faelle()[9]), [json!({})], "ohne Druck gilt die eingebaute Logik");
}

/// An-2, Skyhawk, DA40: der Hebel eines festen Fahrwerks heisst nicht „oben“.
#[test]
fn festes_fahrwerk_ist_immer_unten() {
    let (unten, nichts) = (|| json!({"gear_position": 1.0}), || json!({}));
    assert_eq!(felder(&faelle()[10]), [nichts(), unten(), unten()]);
    assert_eq!(felder(&faelle()[11]), [nichts(), nichts()], "einziehbar: Messwert");
    assert_eq!(felder(&faelle()[12]), [unten(), nichts(), nichts()], "es faehrt doch");
}

#[test]
fn avionik_und_pitot_aus_erst_nach_dem_ersten_an() {
    let (nichts, avionik, pitot) = (|| json!({}), || json!({"avionics_master": null}), || json!({"pitot_heat": null}));
    assert_eq!(felder(&faelle()[13]), [avionik(), nichts(), nichts(), nichts()]);
    assert_eq!(felder(&faelle()[14]), [avionik()]);
    assert_eq!(felder(&faelle()[15]), [pitot(), nichts(), nichts()]);
    assert_eq!(felder(&faelle()[16]), [pitot()]);
    assert_eq!(felder(&faelle()[17]), [nichts()], "MSFS hat eigene Quellen");
    assert_eq!(felder(&faelle()[22]), [avionik()]);
    assert_eq!(felder(&faelle()[23]), [nichts()], "A32NX meldet richtig");
}

#[test]
fn getaktete_heizungen_springen_nicht() {
    let (nichts, an) = (|| json!({}), || json!({"pitot_heat": true}));
    assert_eq!(felder(&faelle()[18]), [nichts(), nichts(), an(), an(), nichts()], "A330: Triebwerk laeuft");
    assert_eq!(felder(&faelle()[19]), [nichts(), nichts(), an(), nichts(), an(), an(), nichts()], "MD-11: 60 s halten");
    let eis = |w: Option<bool>, e: Option<bool>| {
        let mut f = json!({"pitot_heat": null});
        w.into_iter().for_each(|w| f["wing_anti_ice"] = json!(w));
        e.into_iter().for_each(|e| f["engine_anti_ice"] = json!(e));
        f
    };
    let ja = Some(true);
    assert_eq!(felder(&faelle()[20]), [eis(None, None), eis(None, None), eis(ja, None), eis(ja, ja), eis(None, ja), eis(None, None)]);
}

#[test]
fn b787_ohne_autopilot_am_boden_kein_vs() {
    assert_eq!(felder(&faelle()[21]), [json!({}), json!({}), json!({"fma_vertical_mode": null}), json!({})]);
}

/// Fluege Avo40YRp, NM49rbql, QJ6LbB3v (Dezember 2026): Stufe 8 von 8, waehrend
/// die Klappen minutenlang auf 1 bis 25 standen; einmal 0 bei Klappen 40.
#[test]
fn pmdg737_klappenstufe_folgt_dem_zeiger() {
    let stufe = |i: u8, p: f64| json!({"flap_handle_index": i, "flaps_position": p});
    assert_eq!(
        felder(&faelle()[24]),
        [stufe(3, 0.375), stufe(8, 1.0), stufe(0, 0.0), stufe(7, 0.875), json!({}), json!({})],
        "ohne SDK-Daten gilt die eingebaute Stufe"
    );
}

fn teil(f: &Value, erwartet: Value) {
    for (k, v) in erwartet.as_object().unwrap() {
        assert_eq!(f.get(k), Some(v), "{k}");
    }
}

#[test]
fn dash8_reiseflug_kommt_aus_den_eigenen_systemen() {
    let folge = &faelle()[25];
    let mut i = instanz(&wasm());
    let start = takt(&mut i, &folge[0]);
    let a = takt(&mut i, &folge[1]);
    teil(&a["felder"], json!({
        "autopilot_master": true, "autopilot_heading": false, "autopilot_nav": true, "autopilot_approach": false, "autopilot_altitude": true,
        "fma_lateral_mode": "LNAV", "fma_vertical_mode": "ALT", "seatbelts_sign": 2, "no_smoking_sign": 0,
        "xpdr_mode_label": "TA-RA", "baro_std": true, "autobrake": null, "spoilers_armed": null, "stall_warning": false,
    }));
    assert_eq!(a["felder"].get("gear_position"), None, "einziehbar: Messwert");
    teil(&a["werte"], json!({
        "dh8d_fma_lat_arm": "LOC", "dh8d_fma_vert_arm": "G/S, VNAV", "dh8d_eng_trq1": 71.5, "dh8d_yd_engaged": true,
        "dh8d_rating": "MCR / MCL", "dh8d_doors": "FWD PAX, FWD BAGG", "dh8d_dev_loc": false, "dh8d_dev_gs": true,
    }));
    assert_eq!(a["werte"].get("dh8d_fms_tod"), None, "-1 heisst: keiner");

    // Jede Anzeige ist angemeldet, einmalig und in einer Gruppe des Monitors.
    let gruppen = ["triebwerke", "sprit", "fahrwerk", "steuerung", "autopilot", "anflug", "systeme"];
    let an = start["anzeigen"].as_array().unwrap();
    let ids: std::collections::BTreeSet<_> = an.iter().map(|a| a["id"].as_str().unwrap()).collect();
    assert_eq!(ids.len(), an.len());
    assert!(an.iter().all(|a| gruppen.contains(&a["gruppe"].as_str().unwrap())));
    assert!(a["werte"].as_object().unwrap().keys().all(|k| ids.contains(k.as_str())));
    assert_eq!(a["werte"].as_object().unwrap().len(), ids.len() - 1, "alle ausser TOD");
}

#[test]
fn dash8_apu_warnungen_und_geschwindigkeiten() {
    let f = felder(&faelle()[26]);
    teil(&f[0], json!({"apu_switch": true, "apu_pct_rpm": 40.0, "apu_running": false, "stall_warning": false, "overspeed_warning": false, "v1_kt": null}));
    teil(&f[1], json!({"apu_running": true, "v1_kt": null}));
    teil(&f[2], json!({"apu_switch": false, "apu_running": false, "v1_kt": 110.0, "vr_kt": 112.0, "v2_kt": 118.0}));
    teil(&f[3], json!({"stall_warning": true, "autopilot_heading": false, "fma_lateral_mode": "HDG SEL", "fma_vertical_mode": null, "vref_kt": null, "vapp_kt": null}));
    teil(&f[4], json!({"autopilot_approach": true, "fma_vertical_mode": "G/S", "vref_kt": 121.0, "vapp_kt": 126.0}));
}

#[test]
fn dash8_befunde_der_pruefung() {
    let spalte = |n: usize, feld: &str| felder(&faelle()[n]).iter().map(|f| f[feld].clone()).collect::<Vec<_>>();
    assert_eq!(spalte(29, "xpdr_mode_label"), ["ALT-OFF", "TA-RA", "STBY", "OFF", "ALT-OFF", "STBY", "ALT"]);
    assert_eq!(spalte(30, "cabin_altitude_warning"), [false, true], "nicht beim Lampentest");
    assert_eq!(spalte(31, "autopilot_nav"), [true, false, false]);
    assert_eq!(spalte(31, "autopilot_approach"), [false, true, true]);
    // Landedaten, die schon am Boden standen, gelten erst nach einer Aenderung.
    let v = json!([null, null, null, 124.0, 121.0, null, null]);
    assert_eq!(json!(spalte(32, "vref_kt")), v);
}

#[test]
fn dash8_schweigt_ohne_bereite_systeme_und_bei_anderen() {
    assert_eq!(felder(&faelle()[27]), [json!({})]);
    assert_eq!(felder(&faelle()[28]), [json!({})]);
}

#[test]
fn dc10_reiseflug_kommt_aus_den_eigenen_systemen() {
    let folge = &faelle()[33];
    let mut i = instanz(&wasm());
    let start = takt(&mut i, &folge[0]);
    let a = takt(&mut i, &folge[1]);
    teil(&a["felder"], json!({
        "aircraft_icao": "DC10", "autopilot_master": true, "autopilot_heading": null, "autothrottle_on": true,
        "fcu_selected_altitude_ft": 33000, "fcu_selected_heading_deg": 271, "fcu_selected_speed_kt": 280, "fcu_selected_vs_fpm": -1200,
        "seatbelts_sign": 2, "no_smoking_sign": 1, "xpdr_mode_label": "TA-RA", "pitot_heat": true, "engine_anti_ice": true, "wing_anti_ice": false,
        "battery_master": true, "apu_switch": false, "apu_running": false, "flaps_position": 0.0, "flap_handle_index": 0, "flap_num_positions": 5,
        "master_warning": false, "cabin_altitude_warning": false,
    }));
    teil(&a["werte"], json!({
        "dc10_ap": "CMD / CWS", "dc10_ats": "ON / OFF", "dc10_bank": 25.0, "dc10_schub": "CRUISE", "dc10_zuendung": "OFF", "dc10_n1_2": 97.4,
        "dc10_ad_fe_cabinalt": 6500.0, "dc10_ad_fe_hydropres1": 3000.0, "dc10_ad_stab_pos": 3.1, "dc10_ad_p_ap1_e": true, "dc10_tueren": "L FWD, CARGO B",
        "dc10_gierdaempfer": 2.0, "dc10_landelichter": "ON / OFF", "dc10_ad_p_radknob": 200.0, "dc10_autobrake": "RTO (DISARM)",
    }));

    let gruppen = ["triebwerke", "sprit", "fahrwerk", "steuerung", "autopilot", "anflug", "systeme"];
    let an = start["anzeigen"].as_array().unwrap();
    let ids: std::collections::BTreeSet<_> = an.iter().map(|a| a["id"].as_str().unwrap()).collect();
    assert_eq!(ids.len(), an.len());
    assert!(an.len() <= sim_core::regelschicht::ANZEIGEN_MAX);
    assert!(an.iter().all(|a| gruppen.contains(&a["gruppe"].as_str().unwrap())));
    assert!(a["werte"].as_object().unwrap().keys().all(|k| ids.contains(k.as_str())));
    let fehlt: Vec<_> = ids.iter().filter(|k| a["werte"].get(**k).is_none()).collect();
    assert!(fehlt.is_empty(), "in der DC-10 kommt jede Anzeige: {fehlt:?}");
}

#[test]
fn dc10_ueber_einen_ganzen_flug() {
    let f = felder(&faelle()[34]);
    let spalte = |feld: &str| f.iter().map(|f| f.get(feld).cloned().unwrap_or(json!("-"))).collect::<Vec<_>>();
    // Erst der Hebel, der einmal gezogen war, gilt; vorher der Simulator.
    let n = json!("-");
    assert_eq!(spalte("parking_brake")[..4], [n, json!(true), json!(true), json!(false)]);
    assert_eq!(spalte("parking_brake")[9], json!(true));
    assert_eq!(json!(spalte("flap_handle_index")), json!([0, 0, 0, 2, 1, 0, 3, 4, 5, 0]));
    let klappen: Vec<f64> = spalte("flaps_position").iter().map(|v| v.as_f64().unwrap()).collect();
    for (ist, soll) in klappen.iter().zip([0.0, 0.0, 0.0, 0.5, 0.2, 0.0, 0.6, 0.8, 1.0, 0.0]) {
        assert!((ist - soll).abs() < 1e-9, "{klappen:?}");
    }
    assert_eq!(json!(spalte("autobrake")), json!(["OFF", "OFF", "OFF", "RTO", "OFF", "OFF", "OFF", "MIN", "MIN", null]));
    assert_eq!(json!(spalte("spoilers_armed")), json!([false, false, false, true, false, false, false, true, false, false]));
    assert_eq!(json!(spalte("apu_running")[..4]), json!([false, false, true, false]));
}

#[test]
fn dc10_varianten_haben_nur_was_verbaut_ist() {
    let eins = |n: usize| {
        let folge = &faelle()[n];
        let mut i = instanz(&wasm());
        takt(&mut i, &folge[0]);
        takt(&mut i, &folge[1])
    };
    let kc = eins(35);
    teil(&kc["felder"], json!({"aircraft_icao": "DC10", "seatbelts_sign": 1, "autobrake": null, "autopilot_master": false, "xpdr_mode_label": null}));
    teil(&kc["werte"], json!({"dc10_ap": "CWS / OFF"}));
    assert_eq!(kc["werte"].get("dc10_ad_duallandselected_e"), None);

    let md = eins(36);
    teil(&md["felder"], json!({
        "aircraft_icao": "DC10", "seatbelts_sign": 2, "no_smoking_sign": 1, "autopilot_master": null, "autothrottle_on": null, "fcu_selected_altitude_ft": null,
        "pitot_heat": null, "master_warning": null, "apu_running": true, "flaps_position": 0.8,
    }));
    teil(&md["werte"], json!({"dc10_notlicht": "ARM"}));
    assert_eq!(md["werte"].get("dc10_ap"), None);
    assert_eq!(md["werte"].get("dc10_ad_p_eng1_n2_need"), None);

    // Cockpit noch nicht geladen: nur das Muster, sonst nichts.
    let leer = eins(37);
    assert_eq!(leer["felder"], json!({"aircraft_icao": "DC10"}));
    assert_eq!(felder(&faelle()[38]), [json!({})], "andere DC-10");
    let alt: Vec<_> = felder(&faelle()[39]).iter().map(|f| f["xpdr_mode_label"].clone()).collect();
    assert_eq!(alt, ["STBY", "ALT-OFF", "ALT"]);
}

#[test]
fn verbrauch_bleibt_weit_unter_der_grenze() {
    for (n, folge) in faelle().into_iter().enumerate() {
        // Dash 8: rund 60 eigene Anzeigen, gemessen 3,8 Mio. je Takt (0,5 ms).
        let grenze = if (33..=39).contains(&n) && n != 38 { FUEL / 10 } else if (25..33).contains(&n) && n != 28 { FUEL / 30 } else { FUEL / 200 };
        let mut i = instanz(&wasm());
        for e in folge {
            let (_, v) = i.aufrufen(&e.to_string(), FUEL).unwrap();
            assert!(v < grenze, "Folge {n}: {v}");
        }
    }
}
