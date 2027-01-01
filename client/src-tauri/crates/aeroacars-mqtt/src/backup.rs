//! Sicherung der Landungshistorie auf dem Live-Server.
//!
//! Die Landungen liegen im Client nur lokal in `landings.json`. Wer seinen
//! Rechner neu aufsetzt oder die Datei verliert, faengt sonst bei null an.
//!
//! ## Was gesichert wird — und was nicht
//!
//! NUR die Kennzahlen. Die Messkurven (`touchdown_profile`,
//! `approach_samples`, dazu das Soll-Band ueber den Anflugproben) bleiben
//! aussen vor (`storage::fuer_sicherung`), und zwar aus zwei Gruenden:
//!
//! 1. Sie sind 95 % der Datenmenge. Gemessen an einem echten Bestand
//!    (24 Landungen, 2,4 MB): Profil 83 %, Anflugproben 12 %, alles andere
//!    3,3 % — also 3,6 KB je Landung statt 134 KB. Das war im Juli 2026;
//!    inzwischen wiegt der Rest rund 25 KB (Spur auf der Bahn, Sprit je
//!    Wegpunkt, Gleitpfad), 500 Landungen also rund 13 MB. Der Server
//!    nimmt bis 50 MiB (`LANDING_BACKUP_MAX_BYTES`).
//! 2. Sie liegen bereits auf dem Server. Die Flug-Aufzeichnungen werden nach
//!    jedem Flug hochgeladen und sind nach PIREP-Kennung benannt; zusaetzlich
//!    stehen die Touchdown-Fenster in der Recorder-Datenbank. Ein zweites Mal
//!    zu sichern, was schon gesichert ist, kostet nur Bandbreite.
//!
//! Nach einer Wiederherstellung fehlen deshalb die beiden Detaildiagramme
//! alter Landungen — die Ansicht laesst sie sauber weg (`length >= 5`), es
//! bleibt kein leerer Rahmen stehen. Liste, Werte und Statistik sind
//! vollstaendig.
//!
//! ## Schutz
//!
//! Kein Pilot sieht die Landungen eines anderen; Administratoren duerfen
//! (Entscheidung 25.07.2026, siehe docs/spec/landing-backup.md). Deshalb
//! keine Verschluesselung, sondern Zugriffskontrolle: Der Server nimmt die
//! Piloten-Kennung ausschliesslich aus dem geprueften Token, nie aus Pfad
//! oder Rumpf.

use serde::{Deserialize, Serialize};

use crate::navdata::{build_client, NavdataError, default_navdata_base};

/// Antwort auf einen erfolgreichen Upload.
#[derive(Debug, Clone, Deserialize)]
pub struct BackupPutResult {
    pub ok: bool,
    pub count: usize,
    pub bytes: usize,
}

/// Serverstand, wie er zurueckkommt.
#[derive(Debug, Clone, Deserialize)]
pub struct BackupPayload {
    pub saved_at: String,
    pub count: usize,
    pub landings: Vec<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize)]
struct BackupBody<'a, T> {
    landings: &'a [T],
}

/// Der ganze Bestand geht auf einmal hin und her. Die 10 s der
/// Navdaten-Abfragen reichen dafuer an einer langsamen Leitung nicht
/// (13 MB bei 5 Mbit/s: gut 20 s).
const ZEITLIMIT: std::time::Duration = std::time::Duration::from_secs(120);

fn url(base: Option<&str>, suffix: &str) -> String {
    let base = base.unwrap_or(default_navdata_base());
    format!("{}/api/backup/landings{suffix}", base.trim_end_matches('/'))
}

/// Der Server hat geantwortet, aber abgelehnt: kein Netzfehler. Aus dem
/// JSON-Rumpf bleibt nur die Meldung, die Zeile liest ein Pilot.
fn abweisung(status: u16, rumpf: &str) -> NavdataError {
    let meldung = serde_json::from_str::<serde_json::Value>(rumpf)
        .ok()
        .and_then(|v| ["message", "error"].iter().find_map(|k| v[k].as_str().map(str::to_owned)))
        .unwrap_or_else(|| rumpf.chars().take(120).collect());
    NavdataError::Server { status, body: meldung }
}

/// Landungen hochladen. Ersetzt den Serverstand; der vorherige wandert dort
/// in eine Historie der letzten fuenf Staende.
///
/// Nimmt die Datensaetze selbst statt `serde_json::Value`: Ueber `Value`
/// wird jeder `f32` zu `f64` und kaeme mit bis zu 17 Stellen in die Datei
/// (`3.3635244369506836` statt `3.3635244`), rund 14 % mehr ohne Inhalt.
pub async fn put_landings<T: Serialize>(
    base: Option<&str>,
    auth_token: &str,
    landings: &[T],
) -> Result<BackupPutResult, NavdataError> {
    let client = build_client().map_err(|e| NavdataError::Network(e.to_string()))?;
    let response = client
        .put(url(base, ""))
        .timeout(ZEITLIMIT)
        .header(
            reqwest::header::AUTHORIZATION,
            format!("Bearer {auth_token}"),
        )
        .json(&BackupBody { landings })
        .send()
        .await?;

    let status = response.status();
    if status.as_u16() == 401 || status.as_u16() == 403 {
        return Err(NavdataError::Unauthorized);
    }
    if !status.is_success() {
        let body = response.text().await.unwrap_or_default();
        return Err(abweisung(status.as_u16(), &body));
    }
    response
        .json::<BackupPutResult>()
        .await
        .map_err(|e| NavdataError::Network(e.to_string()))
}

/// Den eigenen letzten Stand holen. `Ok(None)` heisst: Es gibt noch keinen —
/// bewusst kein Fehler, das ist der Normalfall beim ersten Start.
pub async fn get_landings(
    base: Option<&str>,
    auth_token: &str,
) -> Result<Option<BackupPayload>, NavdataError> {
    let client = build_client().map_err(|e| NavdataError::Network(e.to_string()))?;
    let response = client
        .get(url(base, ""))
        .timeout(ZEITLIMIT)
        .header(
            reqwest::header::AUTHORIZATION,
            format!("Bearer {auth_token}"),
        )
        .send()
        .await?;

    let status = response.status();
    if status.as_u16() == 404 {
        return Ok(None);
    }
    if status.as_u16() == 401 || status.as_u16() == 403 {
        return Err(NavdataError::Unauthorized);
    }
    if !status.is_success() {
        let body = response.text().await.unwrap_or_default();
        return Err(abweisung(status.as_u16(), &body));
    }
    response
        .json::<BackupPayload>()
        .await
        .map(Some)
        .map_err(|e| NavdataError::Network(e.to_string()))
}
