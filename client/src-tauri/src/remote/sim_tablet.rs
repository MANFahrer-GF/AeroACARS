//! Sim-Tablet: die komplette AeroACARS-App im Tablet des Simulators
//! (MSFS-2024-EFB, später Fenix). Das Tablet zeigt die App als Bild, gerendert
//! in AeroACARS (siehe [`super::sim_bild`]); dieses Lauschen liefert Bild,
//! Eingaben und die App für das unsichtbare Fenster.
//!
//! Das Tablet im Sim lädt dieselbe Oberfläche wie ein LAN-Tablet, nur von
//! einer **festen Adresse, die ausschließlich der eigene Rechner erreicht**:
//! `http://127.0.0.1:47848`. Gleicher Router, gleiche Befehle, gleiche
//! Sperren wie die LAN-Brücke ([`super::router::build_router`]) — es kommt
//! nur dieses Lauschen hinzu.
//!
//! ## Warum ein eigenes Lauschen und nicht die LAN-Brücke
//!
//! Dieselben drei Gründe wie beim HUD-Panel (`crate::panel_server`, Runde
//! 2b): die LAN-Brücke muss man einschalten, ihr Port ist wählbar, und sie
//! verlangt eine PIN. Im Sim weiß das Tablet weder Schalter noch Port, und
//! Tippen geht dort nur über Umwege.
//!
//! ## Sicherheit (Thomas 08.12.2026: „ohne PIN mit den beiden Sperren")
//!
//! * **Nur Rückschleife:** gebunden an `127.0.0.1`, das Betriebssystem
//!   nimmt keine Verbindung von einem anderen Gerät an. Dazu prüft
//!   [`sim_tor`] die Gegenstelle bei jeder Anfrage.
//! * **Herkunftsprüfung:** Ein Browser schickt bei Abrufen aus Skripten
//!   immer `Origin`. Erlaubt sind nur: kein `Origin` (Seitenaufruf),
//!   die Seite selbst (`http://127.0.0.1:47848`) und das Sim (`coui://…`).
//!   Jede fremde Webseite wird abgewiesen — auch beim Holen des Tokens.
//! * **Adressprüfung:** `Host` muss genau `127.0.0.1:47848` sein. Das
//!   schließt DNS-Rebinding aus (eine fremde Domain, die auf 127.0.0.1
//!   zeigt, schickt ihren eigenen Namen als `Host`).
//! * **Flüchtiger Token:** [`super::auth::AuthState::fluechtig`] — nicht der
//!   Token der LAN-Brücke, nie gespeichert, mit jedem Start neu.
//!
//! * **Kein Rahmen:** Jede Antwort verbietet das Einbetten
//!   (`X-Frame-Options: DENY`, `frame-ancestors 'none'`). Eine Navigation
//!   in einem `<iframe>` schickt kein `Origin`; ohne dieses Verbot könnte
//!   eine fremde Seite die App einbetten, die sich dann mit eigener Herkunft
//!   den Token holt (Clickjacking). Das Tablet bettet nicht ein, es lädt Bilder.
//! * **Bildschlüssel:** `/sim/bild` liefert nur mit dem Schlüssel aus
//!   `/sim/schluessel` (je Programmlauf neu). Den kann nur lesen, wer die
//!   Herkunftsprüfung besteht — eine fremde Seite kann das unsichtbare
//!   Fenster also nicht per `<img>` am Leben halten.
//! * **Nur Windows:** Gezeichnet wird mit WebView2; auf anderen Systemen
//!   startet das Lauschen gar nicht (MSFS läuft nur unter Windows).
//!
//! Ein Programm auf demselben Rechner kommt hier hinein; es könnte aber
//! ohnehin die gespeicherten Zugangsdaten von AeroACARS lesen. Gegen diesen
//! Angreifer hätte auch eine PIN nichts geändert.
//!
//! Abschaltbar mit demselben Schalter wie der Panel-Server
//! ([`crate::panel_server::is_enabled`]): beides sind die Server für
//! Anzeigen im Simulator.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use axum::{
    body::Bytes,
    extract::{ConnectInfo, Query, Request, State},
    http::{header, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde_json::json;
use tauri::{AppHandle, Manager};
use tokio::sync::Semaphore;

use super::{
    auth::AuthState, router, spawn_flight_status_ticker, LimitedListener, PeerAddr,
    RemoteContext, MAX_TCP_CONNECTIONS, MAX_WS_CONNECTIONS,
};
use crate::AppState;

/// Fester Port des Sim-Tablets, direkt neben dem Panel-Server (47847).
/// `remote_server_set_port` lehnt ihn ab.
pub const SIM_TABLET_PORT: u16 = 47848;

/// Der einzige erlaubte `Host`-Kopf.
const SIM_HOST: &str = "127.0.0.1:47848";
/// Herkunft der Seite selbst (Abrufe der App aus dem Tablet heraus).
const SIM_ORIGIN: &str = "http://127.0.0.1:47848";

/// Darf diese Anfrage durch? Reine Funktion, damit die Regel ohne Server
/// prüfbar ist. Siehe Modul-Doku „Sicherheit".
pub(crate) fn anfrage_erlaubt(host: Option<&str>, origin: Option<&str>) -> bool {
    if host != Some(SIM_HOST) {
        return false;
    }
    match origin {
        None => true,
        Some(o) => o == SIM_ORIGIN || o.starts_with("coui://"),
    }
}

/// Tor vor JEDER Route dieses Lauschens, auch vor der App selbst.
/// Protokolliert bewusst nie die Adresse der Anfrage: auf `/ws` steht der
/// Token in der Abfrage (siehe `router.rs`).
async fn sim_tor(
    ConnectInfo(PeerAddr(peer)): ConnectInfo<PeerAddr>,
    req: Request,
    next: Next,
) -> Response {
    // Eigener Block: Verweise in die Anfrage dürfen nicht über das `await`
    // leben (der Rumpf ist nicht `Sync`, die Zukunft wäre nicht `Send`).
    let erlaubt = {
        let kopf = |name| req.headers().get(name).and_then(|v| v.to_str().ok());
        let (host, origin) = (kopf(header::HOST), kopf(header::ORIGIN));
        let ok = peer.ip().is_loopback() && anfrage_erlaubt(host, origin);
        if !ok {
            tracing::warn!(%peer, ?host, ?origin, "sim_tablet: Anfrage abgewiesen");
        }
        ok
    };
    if !erlaubt {
        return (StatusCode::FORBIDDEN, "forbidden").into_response();
    }
    next.run(req).await
}

/// `POST /api/sim-auth` → `{token}`. Ersetzt am Sim-Tablet die PIN-Seite.
async fn sim_auth(State(ctx): State<RemoteContext>) -> Response {
    (
        StatusCode::OK,
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({ "token": ctx.auth.token_fuer_sim_tablet() })),
    )
        .into_response()
}

/// Verbietet das Einbetten jeder Antwort (siehe Modul-Doku „Kein Rahmen").
async fn kein_rahmen(req: Request, next: Next) -> Response {
    let mut antwort = next.run(req).await;
    let k = antwort.headers_mut();
    k.insert(header::X_FRAME_OPTIONS, header::HeaderValue::from_static("DENY"));
    k.append(
        header::CONTENT_SECURITY_POLICY,
        header::HeaderValue::from_static("frame-ancestors 'none'"),
    );
    antwort
}

/// Beide Schutzschichten um einen Router: außen das Rahmenverbot (gilt
/// damit auch für Antworten, die das Tor abweist), innen das Tor.
fn geschuetzt(r: Router) -> Router {
    r.layer(middleware::from_fn(sim_tor)).layer(middleware::from_fn(kein_rahmen))
}

#[derive(serde::Deserialize)]
struct BildQuery {
    s: Option<String>,
    k: Option<String>,
}

/// `GET /sim/bild` — siehe [`super::sim_bild`].
async fn sim_bild_route(State(ctx): State<RemoteContext>, Query(q): Query<BildQuery>) -> Response {
    super::sim_bild::bild_handler(ctx.app.clone(), q.s, q.k).await
}

/// `POST /sim/eingabe` — siehe [`super::sim_bild`].
async fn sim_eingabe_route(State(ctx): State<RemoteContext>, rumpf: Bytes) -> Response {
    super::sim_bild::eingabe_handler(ctx.app.clone(), rumpf).await
}

/// Der vollständige Router: Token-Route, Bildübertragung und der Router der
/// LAN-Brücke, alles hinter [`sim_tor`].
fn sim_router(ctx: RemoteContext, spa_dir: PathBuf) -> Router {
    let r = Router::new()
        .route("/api/sim-auth", post(sim_auth))
        .route("/sim/bild", get(sim_bild_route))
        .route("/sim/eingabe", post(sim_eingabe_route))
        .route("/sim/zustand", get(|| async { super::sim_bild::zustand_antwort() }))
        .route("/sim/schluessel", get(|| async { super::sim_bild::schluessel_antwort() }))
        .with_state(ctx.clone())
        .merge(router::build_router(ctx, spa_dir));
    geschuetzt(r)
}

/// Startet das Lauschen überhaupt? Nur mit eingeschaltetem Panel-Server
/// und nur unter Windows (siehe Modul-Doku).
fn soll_starten(panel_an: bool) -> bool {
    panel_an && cfg!(windows)
}

/// Stopp-Signal, gesetzt von [`spawn`]; zugleich Doppelstart-Sperre.
static SHUTDOWN: std::sync::OnceLock<tokio::sync::watch::Sender<bool>> = std::sync::OnceLock::new();

/// Fährt das Sim-Tablet-Lauschen herunter. Aus demselben
/// `RunEvent::Exit`-Zweig wie `panel_server::shutdown` gerufen.
pub fn shutdown() {
    if let Some(tx) = SHUTDOWN.get() {
        let _ = tx.send(true);
    }
}

/// Startet das Sim-Tablet für die Laufzeit der App. Einmal beim Start.
/// Ein belegter Port wird protokolliert und alle 10 s neu versucht
/// ([`crate::panel_server::binden_bis_frei`]); die App läuft weiter.
pub fn spawn(app: AppHandle) {
    if !soll_starten(crate::panel_server::is_enabled(&app)) {
        tracing::info!("sim_tablet: aus (Panel-Server abgeschaltet oder kein Windows)");
        return;
    }
    let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
    if SHUTDOWN.set(stop_tx).is_err() {
        tracing::warn!("sim_tablet: spawn doppelt gerufen — ignoriert");
        return;
    }
    let state = app.state::<AppState>();
    let ws_slots = Arc::new(Semaphore::new(MAX_WS_CONNECTIONS));
    let ctx = RemoteContext {
        app: app.clone(),
        auth: AuthState::fluechtig(),
        events: state.remote_events.clone(),
        ws_slots: Arc::clone(&ws_slots),
        sim_tablet: true,
    };
    spawn_flight_status_ticker(
        app.clone(),
        state.remote_events.clone(),
        stop_rx.clone(),
        Some(ws_slots),
    );
    super::sim_bild::spawn_aufraeumer(app.clone(), stop_rx.clone());
    let spa_dir = router::resolve_spa_dir(&app);
    tauri::async_runtime::spawn(async move {
        let addr = SocketAddr::from(([127, 0, 0, 1], SIM_TABLET_PORT));
        // Belegt (z. B. von einem Pilot Ears mit geerbtem Lauscher): weiter
        // versuchen statt bis zum nächsten App-Start aus zu bleiben.
        let Some(listener) = crate::panel_server::binden_bis_frei(
            addr,
            "sim_tablet",
            crate::panel_server::BINDEN_WIEDERHOLUNG,
            stop_rx.clone(),
        )
        .await
        else {
            return;
        };
        tracing::info!(%addr, "sim_tablet: listening");
        let limited = LimitedListener {
            inner: listener,
            slots: Arc::new(Semaphore::new(MAX_TCP_CONNECTIONS)),
        };
        let mut stop = stop_rx;
        let serve = axum::serve(
            limited,
            sim_router(ctx, spa_dir).into_make_service_with_connect_info::<PeerAddr>(),
        )
        .with_graceful_shutdown(async move {
            let _ = stop.wait_for(|v| *v).await;
        });
        if let Err(e) = serve.await {
            tracing::error!(error = %e, "sim_tablet: beendet mit Fehler");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn konstanten_passen_zum_port() {
        assert_eq!(SIM_HOST, format!("127.0.0.1:{SIM_TABLET_PORT}"));
        assert_eq!(SIM_ORIGIN, format!("http://{SIM_HOST}"));
        assert_ne!(SIM_TABLET_PORT, crate::panel_server::PANEL_SERVER_PORT);
        assert_ne!(SIM_TABLET_PORT, super::super::DEFAULT_PORT);
    }

    #[test]
    fn erlaubt_sim_seite_und_seitenaufruf() {
        let h = Some("127.0.0.1:47848");
        assert!(anfrage_erlaubt(h, None));
        assert!(anfrage_erlaubt(h, Some("http://127.0.0.1:47848")));
        assert!(anfrage_erlaubt(h, Some("coui://html_ui")));
    }

    #[test]
    fn weist_fremde_webseiten_ab() {
        let h = Some("127.0.0.1:47848");
        for o in [
            "https://evil.example",
            "http://localhost:47848",
            "http://127.0.0.1:8765",
            "http://127.0.0.1:47848.evil.example",
            "null",
            "",
        ] {
            assert!(!anfrage_erlaubt(h, Some(o)), "Origin {o:?} muss abgewiesen werden");
        }
    }

    #[test]
    fn weist_fremden_host_ab_dns_rebinding() {
        for host in [
            None,
            Some("evil.example:47848"),
            Some("localhost:47848"),
            Some("127.0.0.1"),
            Some("127.0.0.1:8765"),
            Some("[::1]:47848"),
        ] {
            assert!(!anfrage_erlaubt(host, None), "Host {host:?} muss abgewiesen werden");
        }
    }

    /// Das Tor als echte Middleware vor einer Route, über einen echten
    /// Socket angesprochen — nicht nur die reine Regel.
    #[tokio::test]
    async fn tor_sperrt_ueber_echten_socket() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let limited = LimitedListener { inner: listener, slots: Arc::new(Semaphore::new(4)) };
        let app = geschuetzt(Router::new().route("/api/sim-auth", post(|| async { "ok" })));
        tokio::spawn(async move {
            axum::serve(limited, app.into_make_service_with_connect_info::<PeerAddr>()).await.unwrap();
        });
        async fn antwort(port: u16, kopfzeilen: &str) -> String {
            let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            let req = format!(
                "POST /api/sim-auth HTTP/1.1\r\n{kopfzeilen}Content-Length: 0\r\nConnection: close\r\n\r\n"
            );
            s.write_all(req.as_bytes()).await.unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).await.unwrap();
            out
        }
        async fn status(port: u16, kopfzeilen: &str) -> String {
            antwort(port, kopfzeilen).await.lines().next().unwrap_or_default().to_string()
        }
        let ok = "Host: 127.0.0.1:47848\r\n";
        assert!(status(port, ok).await.contains("200"));
        assert!(status(port, &format!("{ok}Origin: http://127.0.0.1:47848\r\n")).await.contains("200"));
        assert!(status(port, &format!("{ok}Origin: coui://html_ui\r\n")).await.contains("200"));
        assert!(status(port, &format!("{ok}Origin: https://evil.example\r\n")).await.contains("403"));
        assert!(status(port, "Host: evil.example:47848\r\n").await.contains("403"));
        // Rahmenverbot auf erlaubten wie abgewiesenen Antworten.
        for k in [ok.to_string(), format!("{ok}Origin: https://evil.example\r\n")] {
            let a = antwort(port, &k).await.to_ascii_lowercase();
            assert!(a.contains("x-frame-options: deny"), "{a}");
            assert!(a.contains("content-security-policy: frame-ancestors 'none'"), "{a}");
        }
    }

    #[test]
    fn startet_nur_unter_windows_und_mit_schalter() {
        assert!(!soll_starten(false));
        assert_eq!(soll_starten(true), cfg!(windows));
    }
}
