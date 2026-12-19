//! Mehr-Airline: Seiten der Airline-Webseite, die der Client verlinkt
//! (Buchungswege, Wetter-Briefing, Dashboard).
//!
//! GSG hat feste Seiten (wie bis 3.3.7). Jede andere Airline meldet ueber das
//! Begleitmodul AeroACARS-Connect (`GET /api/aeroacars/faehigkeiten`,
//! oeffentlich), welche Seiten dort installiert sind. Von dort kommen nur
//! **Pfade**; der Host ist immer der aus der signierten Airline-Liste, ein
//! Pfad mit fremdem Host, Abfrage oder ungueltigen Zeichen wird verworfen.

use crate::UiError;
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::Duration;

/// Linkschluessel, die die Oberflaeche kennt.
const SCHLUESSEL: &[&str] = &["dashboard", "flights", "live_schedules", "freeflight", "adventures", "weatherbriefing"];
/// Seiten der Stamm-Airline (bisher fest in der Oberflaeche).
const STAMM: &[(&str, &str)] = &[
    ("dashboard", "/dashboard"),
    ("flights", "/flights"),
    ("live_schedules", "/live-schedules"),
    ("freeflight", "/dfreeflight"),
    ("adventures", "/adventures"),
    ("weatherbriefing", "/weatherbriefing"),
];
const PFAD_MAX: usize = 120;
const ANTWORT_MAX_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub(crate) struct AirlineLinks {
    /// Linkschluessel → volle Adresse (`https://<host der Airline>/<pfad>`).
    pub links: BTreeMap<String, String>,
}

/// Ein Pfad der Airline-Seite: beginnt mit `/`, nur `[A-Za-z0-9/_.-]`, kein
/// `..`, kein `//`, hoechstens [`PFAD_MAX`] Zeichen.
fn pfad_ok(p: &str) -> bool {
    p.starts_with('/')
        && p.len() <= PFAD_MAX
        && p.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'.' | b'-'))
        && !p.contains("..")
        && !p.contains("//")
}

/// Liest `links` aus der Fähigkeiten-Antwort des Begleitmoduls.
pub(crate) fn links_lesen(host: &str, body: &str) -> BTreeMap<String, String> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else {
        return BTreeMap::new();
    };
    let Some(links) = v.get("links").and_then(|l| l.as_object()) else {
        return BTreeMap::new();
    };
    SCHLUESSEL
        .iter()
        .filter_map(|k| {
            let pfad = links.get(*k)?.as_str()?;
            pfad_ok(pfad).then(|| (k.to_string(), format!("https://{host}{pfad}")))
        })
        .collect()
}

fn stamm_links(host: &str) -> BTreeMap<String, String> {
    STAMM.iter().map(|(k, p)| (k.to_string(), format!("https://{host}{p}"))).collect()
}

/// Ergebnis je Profil fuer die Dauer des Programmlaufs (nur Erfolge).
static ZWISCHENSPEICHER: Mutex<Option<(String, BTreeMap<String, String>)>> = Mutex::new(None);

#[tauri::command]
pub(crate) async fn airline_links() -> Result<AirlineLinks, UiError> {
    let profil = secrets::profil();
    let host = crate::laufzeit_paket::stand()
        .airlines
        .finde(&profil)
        .map(|a| a.phpvms_host.clone())
        .ok_or_else(|| UiError::new("airline_unbekannt", "airline not in list"))?;
    if profil == secrets::PROFIL_STAMM {
        return Ok(AirlineLinks { links: stamm_links(&host) });
    }
    if let Some((p, l)) = ZWISCHENSPEICHER.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        if *p == profil {
            return Ok(AirlineLinks { links: l.clone() });
        }
    }
    let url = format!("https://{host}/api/aeroacars/faehigkeiten");
    let antwort = async {
        let c = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("AeroACARS/", env!("CARGO_PKG_VERSION")))
            .build()
            .ok()?;
        let r = c.get(&url).header("Accept", "application/json").send().await.ok()?;
        if !r.status().is_success() {
            return None;
        }
        let bytes = r.bytes().await.ok()?;
        (bytes.len() <= ANTWORT_MAX_BYTES).then(|| String::from_utf8_lossy(&bytes).into_owned())
    }
    .await;
    // Ohne Antwort (Modul fehlt, Netz): keine Links, die Oberflaeche blendet
    // die Seiten aus. Nicht merken, damit der naechste Aufruf es neu versucht.
    let Some(body) = antwort else {
        return Ok(AirlineLinks { links: BTreeMap::new() });
    };
    let links = links_lesen(&host, &body);
    *ZWISCHENSPEICHER.lock().unwrap_or_else(|e| e.into_inner()) = Some((profil, links.clone()));
    Ok(AirlineLinks { links })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nur_bekannte_schluessel_und_saubere_pfade_auf_dem_eigenen_host() {
        let body = serde_json::json!({ "links": {
            "flights": "/flights",
            "freeflight": "/dfreeflight",
            "adventures": "https://boese.example/x",
            "weatherbriefing": "/wetter?x=1",
            "dashboard": "/../admin",
            "live_schedules": "//boese.example/x",
            "unbekannt": "/x"
        }})
        .to_string();
        let l = links_lesen("va.example.org", &body);
        assert_eq!(
            l.into_iter().collect::<Vec<_>>(),
            vec![
                ("flights".to_string(), "https://va.example.org/flights".to_string()),
                ("freeflight".to_string(), "https://va.example.org/dfreeflight".to_string()),
            ]
        );
        assert!(links_lesen("va.example.org", "kein json").is_empty());
        assert!(links_lesen("va.example.org", r#"{"links":[]}"#).is_empty());
        let lang = format!("/{}", "a".repeat(PFAD_MAX));
        assert!(links_lesen("h.example", &serde_json::json!({"links":{"flights": lang}}).to_string()).is_empty());
    }

    #[test]
    fn stamm_links_wie_bis_3_3_7() {
        let l = stamm_links("german-sky-group.eu");
        assert_eq!(l["weatherbriefing"], "https://german-sky-group.eu/weatherbriefing");
        assert_eq!(l["live_schedules"], "https://german-sky-group.eu/live-schedules");
        assert_eq!(l["freeflight"], "https://german-sky-group.eu/dfreeflight");
        assert_eq!(l["adventures"], "https://german-sky-group.eu/adventures");
        assert_eq!(l["flights"], "https://german-sky-group.eu/flights");
        assert_eq!(l.len(), SCHLUESSEL.len());
    }
}
