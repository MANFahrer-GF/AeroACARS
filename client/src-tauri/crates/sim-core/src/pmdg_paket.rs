//! PMDG-Pakete der 737- und 777-Familie: welches Flugzeug in welchem Ordner
//! steckt. Eine Quelle fuer den MSFS-Adapter (Wechsel erkennen) und die
//! Freischaltung (Options-Dateien finden).

pub const VORSATZ: &str = "pmdg-aircraft-";

/// Bekannte Pakete: Kuerzel hinter `pmdg-aircraft-`, Name, was noch im selben
/// Paket steckt. Jedes Paket hat genau eine Options-Datei; BBJ, Frachter und
/// 900ER haben keine eigene. Ein Kuerzel, das hier fehlt, wird trotzdem
/// erkannt (`ist_paket`).
pub const PAKETE: [(&str, &str, &str); 8] = [
    ("736", "737-600", ""),
    ("737", "737-700", "BBJ, BDSF"),
    ("738", "737-800", "BBJ2, BCF, BDSF"),
    ("739", "737-900", "900ER"),
    ("77er", "777-200ER", ""),
    ("77l", "777-200LR", ""),
    ("77w", "777-300ER", ""),
    ("77f", "777F", ""),
];

/// 737- oder 777-Paket? Bemalungsordner (`738-liveries`) zaehlen nicht.
pub fn ist_paket(kuerzel: &str) -> bool {
    (3..=5).contains(&kuerzel.len())
        && kuerzel.bytes().all(|b| b.is_ascii_alphanumeric())
        && (kuerzel.starts_with("73") || kuerzel.starts_with("77"))
}

/// Paketkuerzel des geladenen Flugzeugs aus dem aircraft.cfg-Pfad. Bemalungen
/// liegen teils in eigenen Paketen (`pmdg-aircraft-738-sxs-…`).
pub fn aus_pfad(pfad: &str) -> Option<String> {
    let p = pfad.to_lowercase();
    if let Some(i) = p.find(VORSATZ) {
        let k: String = p[i + VORSATZ.len()..].chars().take_while(char::is_ascii_alphanumeric).collect();
        if ist_paket(&k) {
            return Some(k);
        }
    }
    // Bemalung in fremd benanntem Paket: der Flugzeugordner nennt das Muster.
    PAKETE
        .iter()
        .find(|(_, name, _)| p.contains(&format!("pmdg {}", name.to_lowercase())))
        .map(|(k, _, _)| k.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jede_ausfuehrung_findet_ihr_paket() {
        for (pfad, soll) in [
            (r"E:\Community\pmdg-aircraft-736\SimObjects\Airplanes\PMDG 737-600\aircraft.cfg", "736"),
            (r"E:\Community\pmdg-aircraft-737\SimObjects\Airplanes\PMDG 737-700BBJ\aircraft.cfg", "737"),
            (r"E:\Community\pmdg-aircraft-737\SimObjects\Airplanes\PMDG 737-700BDSF\aircraft.cfg", "737"),
            (r"E:\Community\pmdg-aircraft-738\SimObjects\Airplanes\PMDG 737-800BCF\aircraft.cfg", "738"),
            (r"E:\Community\pmdg-aircraft-738-sxs-tc-snn\SimObjects\Airplanes\X\aircraft.cfg", "738"),
            (r"E:\Community\pmdg-aircraft-739\SimObjects\Airplanes\PMDG 737-900ER\aircraft.cfg", "739"),
            (r"E:\Community\pmdg-aircraft-77er\SimObjects\Airplanes\PMDG 777-200ER\aircraft.cfg", "77er"),
            (r"E:\Community\pmdg-aircraft-77l\SimObjects\Airplanes\PMDG 777-200LR\aircraft.cfg", "77l"),
            (r"E:\Community\pmdg-aircraft-77w-liveries\SimObjects\Airplanes\PMDG 777-300ER\aircraft.cfg", "77w"),
            (r"E:\Community\pmdg-aircraft-77f\SimObjects\Airplanes\PMDG 777F\aircraft.cfg", "77f"),
            (r"SimObjects\Airplanes\PMDG 737-800BBJ2\aircraft.cfg", "738"),
            (r"SimObjects\Airplanes\PMDG 777-200LR\aircraft.cfg", "77l"),
        ] {
            assert_eq!(aus_pfad(pfad).as_deref(), Some(soll), "{pfad}");
        }
        assert_eq!(aus_pfad(r"Community\pmdg-aircraft-dc6\x\aircraft.cfg"), None);
        assert_eq!(aus_pfad(r"Community\fnx-aircraft-320\x\aircraft.cfg"), None);
    }
}
