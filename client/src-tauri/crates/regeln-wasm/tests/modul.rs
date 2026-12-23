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

/// Takte ueber alle ausgelieferten Regeln, je Flugzeug eine Folge.
fn faelle() -> Vec<Vec<Value>> {
    vec![
        folge("Msfs2024", "default", &[(1, json!({}), json!({}))]),
        folge("XPlane12", "default", &[]),
        ini(&[(1, false, 0.0), (2, true, 0.0), (5, true, 48.5), (30, true, 100.0), (60, false, 60.0), (90, false, 0.0)]),
        ini(&[(1, true, 0.0), (15, true, 0.0), (16, true, 0.0)]),
        a220(&[(1, true, 0.0), (5, true, 60.0), (10, true, 99.0), (24, true, 99.0), (25, true, 100.0), (40, false, 50.0)]),
        a220(&[(1, true, 100.0), (2, true, 24_000.0), (30, true, 100.0), (60, true, 100.0)]),
        pmdg(&[0, 0, 1, 0]),
        ini(&[(1, true, 0.0), (20, true, 0.0), (22, true, 8.0), (40, true, 100.0), (50, true, 40.0), (60, false, 0.0), (70, true, 0.0), (90, true, 0.0)]),
    ]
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
    let a = takt(&mut instanz(&wasm()), &faelle()[0][0]);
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

#[test]
fn verbrauch_bleibt_weit_unter_der_grenze() {
    for folge in faelle() {
        let mut i = instanz(&wasm());
        for e in folge {
            let (_, v) = i.aufrufen(&e.to_string(), FUEL).unwrap();
            assert!(v < FUEL / 200, "{v}");
        }
    }
}
