// 01.01.2027: Landungs-Sicherung bei vollem Bestand. Der Server wies sie ab
// November 2026 mit 413 ab, die App schrieb nur eine debug-Zeile.
use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Ein Server fuer genau eine Anfrage; liefert, was die App geschickt hat.
async fn einmal_server(antwort: &'static str) -> (String, tokio::task::JoinHandle<String>) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let h = tokio::spawn(async move {
        let (mut s, _) = l.accept().await.unwrap();
        let mut alles = Vec::new();
        let mut puffer = [0u8; 65536];
        loop {
            let n = s.read(&mut puffer).await.unwrap();
            alles.extend_from_slice(&puffer[..n]);
            let text = String::from_utf8_lossy(&alles);
            if let Some((kopf, rumpf)) = text.split_once("\r\n\r\n") {
                let laenge: usize = kopf
                    .lines()
                    .find_map(|z| z.to_ascii_lowercase().strip_prefix("content-length: ").map(str::to_owned))
                    .unwrap()
                    .parse()
                    .unwrap();
                if rumpf.len() >= laenge {
                    break;
                }
            }
            assert!(n > 0, "Anfrage unvollstaendig");
        }
        s.write_all(antwort.as_bytes()).await.unwrap();
        String::from_utf8(alles).unwrap()
    });
    (base, h)
}

fn landung() -> storage::LandingRecord {
    let mut r = canonical_landing_rate_fpm_tests::landing_record_fixture();
    r.lateral_samples = vec![storage::LateralSample { laengs_m: 1217.8257, quer_m: 3.3635244 }];
    r.modul_sollband = Some(storage::ModulSollband { punkte: Vec::new(), faktor: 1.0, toleranz: 100.0 });
    r
}

/// Der echte Upload-Weg: kurze Zahlen (kein Umweg ueber `Value`), kein Soll-Band.
#[tokio::test]
async fn upload_geht_gekuerzt_hinaus() {
    let (base, server) = einmal_server(
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 32\r\nconnection: close\r\n\r\n{\"ok\":true,\"count\":1,\"bytes\":99}",
    )
    .await;
    let res = landungen_sichern(Some(&base), "t", vec![landung()]).await.unwrap();
    assert_eq!(res.count, 1);
    let anfrage = server.await.unwrap();
    assert!(anfrage.starts_with("PUT /api/backup/landings "));
    assert!(anfrage.contains(r#""quer_m":3.3635244}"#), "{anfrage}");
    assert!(!anfrage.contains("modul_sollband"));
}

/// Ein 413 des Servers wird zur sichtbaren Zeile mit dem Statuscode.
#[tokio::test]
async fn abweisung_des_servers_wird_gemeldet() {
    let (base, _server) = einmal_server(
        "HTTP/1.1 413 Payload Too Large\r\ncontent-length: 84\r\nconnection: close\r\n\r\n{\"statusCode\":413,\"error\":\"Payload Too Large\",\"message\":\"Request body is too large\"}",
    )
    .await;
    let e = landungen_sichern(Some(&base), "t", vec![landung()]).await.unwrap_err();
    let t = sicherung_meldung(&e).expect("sichtbar");
    assert_eq!(t.zeile.schluessel, "activity.upload.landing_backup_failed");
    assert_eq!(t.detail[0].schluessel, "activity.upload.landing_backup_upload");
    // Abgelehnt ist nicht „unreachable“, und kein roher JSON-Rumpf.
    assert_eq!(t.detail[0].werte["fehler"], "VPS error 413: Request body is too large");
    // Derselbe Grund geht an den Knopf in den Einstellungen.
    let ui = serde_json::to_value(sicherung_ui_fehler("landing_backup_failed", &e)).unwrap();
    assert_eq!(ui["details"]["schluessel"], "activity.upload.landing_backup_upload");
}

/// Abgelehnter Zugang wird gemeldet, ein Pilot ohne Live-Server nicht.
#[tokio::test]
async fn abgelehnter_zugang_ja_fehlender_zugang_still() {
    let (base, _server) = einmal_server(
        "HTTP/1.1 401 Unauthorized\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
    )
    .await;
    let e = landungen_sichern(Some(&base), "t", vec![landung()]).await.unwrap_err();
    assert!(matches!(e, SicherungsFehler::Abgelehnt));
    assert_eq!(sicherung_meldung(&e).unwrap().detail[0].schluessel, "activity.upload.landing_backup_abgelehnt");
    assert!(sicherung_meldung(&SicherungsFehler::OhneZugang).is_none());
}
