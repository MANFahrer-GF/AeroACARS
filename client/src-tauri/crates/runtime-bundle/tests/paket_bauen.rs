//! Das gebaute Paket traegt die Fassung des Bewertungsmoduls (06.12.2026):
//! Generation 120 lieferte das Modul mit Fassung 28 aus, das Manifest sagte 27,
//! weil `paket-bauen` die Zahl fest einschrieb. Laeuft das echte Programm.
use std::process::Command;

fn bauen(extra: &[&str]) -> (std::process::Output, tempfile::TempDir) {
    let d = tempfile::tempdir().unwrap();
    let quelle = d.path().join("bundle");
    std::fs::create_dir_all(quelle.join("texte")).unwrap();
    std::fs::write(quelle.join("texte/de.json"), br#"{"a":"b"}"#).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_paket-bauen"))
        .arg(&quelle)
        .arg(d.path().join("paket"))
        .args(["--generation", "7"])
        .args(extra)
        .output()
        .unwrap();
    (out, d)
}

#[test]
fn manifest_traegt_die_fassung_des_moduls() {
    let (out, d) = bauen(&[]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let m: serde_json::Value =
        serde_json::from_slice(&std::fs::read(d.path().join("paket/manifest.json")).unwrap()).unwrap();
    assert_eq!(m["score_version"].as_u64(), Some(u64::from(landing_scoring::wasm::FASSUNG)));
}

#[test]
fn abweichende_fassung_bricht_den_bau_ab() {
    let falsch = (landing_scoring::wasm::FASSUNG - 1).to_string();
    let (out, d) = bauen(&["--score-version", &falsch]);
    assert!(!out.status.success(), "Bau mit Fassung {falsch} haette scheitern muessen");
    assert!(String::from_utf8_lossy(&out.stderr).contains("weicht von der Fassung des Moduls"));
    assert!(!d.path().join("paket/manifest.json").exists());
}
