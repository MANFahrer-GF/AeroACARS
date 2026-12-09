//! LAN remote-control server (v0.16.0, #LAN-Remote).
//!
//! AeroACARS runs on the sim PC. This module lets a pilot drive the
//! *real* flight from a tablet or a second PC on the same local network:
//! it serves the genuine React SPA over HTTP and bridges every safe
//! Tauri command to that browser over `POST /api/cmd/{name}` + a WS push
//! channel, all PIN-gated.
//!
//! ## Why this is safe to bolt onto the existing command layer
//!
//! The ~67 `#[tauri::command]` fns take `(app: AppHandle,
//! state: tauri::State<'_, AppState>, ...args)` and *none* take a
//! `Window`. A command can therefore be called directly from outside the
//! IPC layer via `app.state::<AppState>()` — exactly what the auto-start
//! watcher already does (`flight_start(app, app.state::<AppState>(),
//! bid_id, None)`). The HTTP bridge reuses that same call shape. See
//! [`bridge`].
//!
//! ## Threat model
//!
//! The tablet controls a *real* PIREP, so auth is mandatory on every
//! `/api` + `/ws` route (bearer token from a 6-digit PIN). Defence in
//! depth: peers off the private LAN are rejected at the socket
//! (`ConnectInfo` → [`net::is_private_peer`]), a strict same-host
//! `CorsLayer` is applied, and WS upgrades with a foreign `Origin` are
//! refused. The server is *opt-in*: it only ever runs because the pilot
//! switched it on via the [`remote_server_start`] command. Since v0.16.16
//! that choice *persists*: the on/off state is stored next to the port in
//! `remote_server.json`, and lib.rs's setup hook restarts the server on
//! launch when the toggle was left ON (same [`start_server`] path the
//! command uses). Paired devices keep working across restarts/updates
//! because the bearer token persists in the secrets store too.
//!
//! ## Layout
//!
//! - [`auth`]   — PIN/token store, constant-time compare, rate limiter.
//! - [`net`]    — private-range peer check, LAN URL builder, QR SVG.
//! - [`router`] — axum `Router` assembly + middleware.
//! - [`bridge`] — the `POST /api/cmd/{name}` dispatch table.
//! - [`events`] — WS handler: 3 push events + a `flight_status` tick.

pub mod auth;
pub mod bridge;
pub mod events;
pub mod net;
pub mod router;
pub mod sim_bild;
pub mod sim_tablet;

use std::path::PathBuf;
use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, Manager};
use tokio::sync::{broadcast, oneshot, Semaphore};

use crate::{AppState, UiError};

/// Default TCP port the LAN server binds when the user has not chosen one.
/// Picked from the unassigned 8765 range. The effective port is
/// **user-configurable + persisted** (see [`read_persisted_port`] /
/// [`write_persisted_port`] and the `remote_server_set_port` command).
pub const DEFAULT_PORT: u16 = 8765;

/// Secrets-store account name for the persisted bearer token. Survives
/// restarts so a paired tablet keeps working without re-pairing (the
/// token lives in the same 0600 `secrets.json` as the API key).
const TOKEN_ACCOUNT: &str = "remote_access_token";

/// Broadcast capacity for the event tap. Small — WS subscribers only
/// need recent events; a slow client that lags past this just sees a
/// `Lagged` skip, which the WS handler tolerates.
const EVENT_CHANNEL_CAP: usize = 64;

/// v1.8.1: Puffer des Telemetrie-Kanals — knapp 2 s bei 10 Frames/s. Ein
/// langsames Tablet ueberspringt aeltere Frames, das ist fuer eine
/// Live-Anzeige richtig.
const TELEMETRIE_CHANNEL_CAP: usize = 16;

/// Hard cap on concurrent WebSocket sessions. The LAN audience is a
/// handful of the pilot's own devices, so this is generous; it exists to
/// bound resource use (and the amplification an unbounded fan-out would
/// allow) rather than to limit normal use. Upgrades beyond this are
/// refused cleanly with a 503.
pub const MAX_WS_CONNECTIONS: usize = 12;

/// v0.19.x FIX: hard cap on concurrent RAW TCP connections to the LAN
/// server — plain HTTP (static SPA files, `/api/*` calls) as well as WS.
/// `MAX_WS_CONNECTIONS` only bounds the WebSocket upgrade path; nothing
/// bounded connections at the TCP-accept level, so any device on the LAN
/// could open unbounded slow/half-open sockets (a classic slowloris-style
/// FD-exhaustion attack) against an otherwise-unauthenticated listener —
/// starving the SAME process's SimConnect/MQTT/log-file handles mid-flight.
/// Set comfortably above `MAX_WS_CONNECTIONS` so normal use (a handful of
/// paired devices, each holding one WS plus occasional short HTTP calls)
/// is never throttled by this.
pub const MAX_TCP_CONNECTIONS: usize = 64;

/// Cadence of the single shared `flight_status` tick (one timer total,
/// not one-per-connection). The frame is computed once per second and
/// published into the broadcast bus that every WS already subscribes to.
const FLIGHT_STATUS_TICK: std::time::Duration = std::time::Duration::from_secs(1);

/// Event name used for the periodic `flight_status` push frame.
pub const FLIGHT_STATUS_EVENT: &str = "flight_status";

/// v0.20.x QS fix: sent on the shared event bus when a pairing is revoked
/// ([`remote_server_revoke_pairing`]). `handle_socket` only checks
/// `verify_token` ONCE, at the initial upgrade — rotating the token alone
/// only blocks NEW connections, it does nothing to a session that's
/// already open. This event tells every currently-connected socket (there
/// is only ever one valid token at a time, so every open session is
/// impacted by a rotation) to close itself immediately, so a revoked
/// device actually stops receiving live data instead of streaming
/// indefinitely until it happens to disconnect on its own.
pub const PAIRING_REVOKED_EVENT: &str = "pairing_revoked";

// ----------------------------------------------------------------------
// Settings persistence (port + on/off toggle)
// ----------------------------------------------------------------------
//
// Mirrors the existing settings-persistence pattern (`auto_start.json` via
// `app_config_dir()`, lib.rs `read/write_auto_start_persisted`): a tiny
// JSON file in the app config dir. Both the chosen port AND the on/off
// toggle survive restarts: `remote_server_start` always binds the port the
// user last picked, and the setup hook auto-starts the server on launch
// when the toggle was left ON (v0.16.16).

/// On-disk shape of `<app_config_dir>/remote_server.json`.
///
/// `enabled` arrived in v0.16.16 — files written before that contain only
/// `port`, so it deserializes via the `#[serde(default)]` to `false`
/// (backwards compatible: a pre-0.16.16 install never auto-starts until
/// the pilot flips the toggle once).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
struct PersistedRemoteSettings {
    port: u16,
    #[serde(default)]
    enabled: bool,
}

impl Default for PersistedRemoteSettings {
    fn default() -> Self {
        Self {
            port: DEFAULT_PORT,
            enabled: false,
        }
    }
}

/// Path of the persisted-settings file
/// (`<app_config_dir>/remote_server.json`).
fn settings_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|p| p.join("remote_server.json"))
}

/// Read the persisted settings, falling back to the defaults (port
/// [`DEFAULT_PORT`], toggle off) if the file is unset / unreadable.
fn read_persisted_settings(app: &AppHandle) -> PersistedRemoteSettings {
    let Some(path) = settings_path(app) else {
        return PersistedRemoteSettings::default();
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return PersistedRemoteSettings::default();
    };
    parse_persisted_settings(&text)
}

/// Read the persisted remote-server port, or [`DEFAULT_PORT`] if unset /
/// unreadable / out of range.
pub fn read_persisted_port(app: &AppHandle) -> u16 {
    read_persisted_settings(app).port
}

/// Read the persisted on/off toggle (v0.16.16). `true` means the pilot
/// left the LAN server switched ON, so the setup hook should auto-start
/// it on launch. Unset / unreadable / legacy port-only file → `false`.
pub fn read_persisted_enabled(app: &AppHandle) -> bool {
    read_persisted_settings(app).enabled
}

/// Persist the full settings to `<app_config_dir>/remote_server.json`.
/// Best-effort — a write failure is logged but not fatal (the chosen
/// values still apply to the running process, they just won't survive
/// restart).
fn write_persisted_settings(app: &AppHandle, settings: PersistedRemoteSettings) {
    let Some(path) = settings_path(app) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Err(e) = std::fs::write(&path, serialize_persisted_settings(settings)) {
        tracing::warn!(error = %e, "remote: failed to persist settings");
    }
}

/// Persist `port`, preserving the stored `enabled` flag (read-modify-write
/// so one write always lands BOTH fields).
fn write_persisted_port(app: &AppHandle, port: u16) {
    let mut settings = read_persisted_settings(app);
    settings.port = port;
    write_persisted_settings(app, settings);
}

/// Persist the on/off toggle, preserving the stored port (read-modify-write
/// so one write always lands BOTH fields).
fn write_persisted_enabled(app: &AppHandle, enabled: bool) {
    let mut settings = read_persisted_settings(app);
    settings.enabled = enabled;
    write_persisted_settings(app, settings);
}

/// Serialize the settings to the on-disk JSON body. Pure (testable).
fn serialize_persisted_settings(settings: PersistedRemoteSettings) -> String {
    format!(
        "{{\"port\":{},\"enabled\":{}}}",
        settings.port, settings.enabled
    )
}

/// Parse the on-disk JSON body back to settings, falling back to the
/// defaults on malformed/empty input. A zero port is invalid and falls
/// back to [`DEFAULT_PORT`] (the parsed `enabled` flag is kept). Pure
/// (testable).
fn parse_persisted_settings(text: &str) -> PersistedRemoteSettings {
    match serde_json::from_str::<PersistedRemoteSettings>(text) {
        Ok(s) if s.port != 0 => s,
        Ok(s) => PersistedRemoteSettings {
            port: DEFAULT_PORT,
            ..s
        },
        Err(_) => PersistedRemoteSettings::default(),
    }
}

// ----------------------------------------------------------------------
// Event tap
// ----------------------------------------------------------------------

/// One push frame sent to every connected WS client as
/// `{"event": <name>, "payload": <json>}`. The three `name` values mirror
/// the existing `tauri::Emitter::emit` event names so the SPA's remote
/// transport can register the same listeners it uses under Tauri IPC.
#[derive(Debug, Clone, Serialize)]
pub struct RemoteEvent {
    /// Event name, e.g. `"integrity-flag"`, `"pirep_auto_filed"`,
    /// `"pirep_cancelled_remotely"`, or `"flight_status"` (the tick).
    pub event: String,
    /// Arbitrary JSON payload — the same value the Tauri emit site sends.
    pub payload: serde_json::Value,
}

impl RemoteEvent {
    pub fn new(event: impl Into<String>, payload: serde_json::Value) -> Self {
        Self {
            event: event.into(),
            payload,
        }
    }
}

/// `Default`-able wrapper around a `broadcast::Sender<RemoteEvent>`.
///
/// `AppState` derives `Default`, but `broadcast::Sender` does not
/// implement `Default`, so we can't add a bare sender field. This newtype
/// creates the channel in its own `Default` impl, keeping the giant
/// `#[derive(Default)] struct AppState` untouched. The tap is *always*
/// live (created at app start) even before the server is running, so the
/// three `emit` sites can fan out unconditionally with one cheap
/// `send` — `send` on a sender with zero receivers is a no-op `Err`
/// we ignore.
#[derive(Debug, Clone)]
pub struct RemoteEventBus {
    sender: broadcast::Sender<RemoteEvent>,
    /// v1.8.1: eigener Kanal fuer den Telemetrie-Strom (10 Frames/s). Liefe
    /// er ueber `sender`, koennte ein traeges Tablet bei `Lagged` die
    /// wichtigen Ereignisse (PIREP abgegeben, Integritaet) verlieren —
    /// hier verliert es hoechstens ein paar Telemetrie-Frames.
    telemetrie: broadcast::Sender<RemoteEvent>,
}

impl Default for RemoteEventBus {
    fn default() -> Self {
        let (sender, _rx) = broadcast::channel(EVENT_CHANNEL_CAP);
        let (telemetrie, _rx) = broadcast::channel(TELEMETRIE_CHANNEL_CAP);
        Self { sender, telemetrie }
    }
}

impl RemoteEventBus {
    /// Fan out one event to all current WS subscribers. No-op (ignored
    /// `Err`) when nobody is connected — callers at the emit sites use
    /// `let _ = state.remote_events.send(...)`.
    pub fn send(&self, event: RemoteEvent) {
        let _ = self.sender.send(event);
    }

    /// Subscribe a fresh WS connection to the tap.
    pub fn subscribe(&self) -> broadcast::Receiver<RemoteEvent> {
        self.sender.subscribe()
    }

    /// v1.8.1: einen Telemetrie-Frame an die Tablets geben (eigener Kanal).
    pub fn send_telemetrie(&self, event: RemoteEvent) {
        let _ = self.telemetrie.send(event);
    }

    /// v1.8.1: Telemetrie-Kanal fuer eine WS-Verbindung.
    pub fn subscribe_telemetrie(&self) -> broadcast::Receiver<RemoteEvent> {
        self.telemetrie.subscribe()
    }
}

// ----------------------------------------------------------------------
// Server handle
// ----------------------------------------------------------------------

/// Lives in `AppState::remote_server` while the server is running. Holds
/// the graceful-shutdown trigger, the bound port, and the LIVE auth state.
/// Dropping the handle (via `remote_server_stop`) fires the oneshot, which
/// axum's `with_graceful_shutdown` awaits.
pub struct RemoteServerHandle {
    /// `Some` until shutdown is triggered; taking it fires the oneshot.
    shutdown: Option<oneshot::Sender<()>>,
    /// Port the server actually bound (always `DEFAULT_PORT` today).
    pub port: u16,
    /// The SAME `Arc<AuthState>` the running axum task holds. Status calls
    /// MUST read the PIN from here (`auth.pin()`) so the Settings panel/QR
    /// show the EXACT PIN the live server accepts — never a throwaway minted
    /// by `resolve_auth()`/`load_or_init` (which would regenerate a fresh PIN
    /// the server rejects). A global-backstop rotation mutates this very
    /// instance, so status automatically tracks the rotated PIN.
    pub auth: Arc<auth::AuthState>,
}

impl RemoteServerHandle {
    /// Fire the graceful-shutdown signal. Idempotent.
    pub fn trigger_shutdown(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
    }
}

impl Drop for RemoteServerHandle {
    fn drop(&mut self) {
        self.trigger_shutdown();
    }
}

/// Per-process server state shared into axum handlers as
/// `axum::extract::State`. Cheap to clone (all `Arc`/`AppHandle`).
#[derive(Clone)]
pub struct RemoteContext {
    pub app: AppHandle,
    pub auth: Arc<auth::AuthState>,
    pub events: RemoteEventBus,
    /// Bounds concurrent WS sessions to [`MAX_WS_CONNECTIONS`]. The WS
    /// handler holds an `OwnedSemaphorePermit` for the life of the socket;
    /// when the cap is reached the upgrade is refused.
    pub ws_slots: Arc<Semaphore>,
    /// Lauschen des Sim-Tablets (127.0.0.1:47848) statt der LAN-Brücke.
    /// „Geräte trennen" der LAN-Brücke betrifft diese Sockets nicht.
    pub sim_tablet: bool,
}

// ----------------------------------------------------------------------
// Status DTO + Tauri commands
// ----------------------------------------------------------------------

/// Returned by `remote_server_start` / `remote_server_status`. The SPA's
/// settings panel renders the PIN, the candidate LAN URLs, and the QR.
#[derive(Debug, Serialize)]
pub struct RemoteServerStatus {
    pub running: bool,
    pub port: u16,
    /// `http://<lan-ip>:<port>` for every RFC1918 / link-local interface.
    pub urls: Vec<String>,
    /// 6-digit pairing PIN (also embedded in the QR as `?pin=`).
    pub pin: String,
    /// QR of the primary URL + `?pin=<pin>`, as an `<svg>` data-URL.
    pub qr_svg: String,
}

/// Resolve (or lazily generate + persist) the PIN/token, building the
/// shared [`auth::AuthState`]. Called once per server start.
fn resolve_auth() -> Arc<auth::AuthState> {
    auth::AuthState::load_or_init(TOKEN_ACCOUNT)
}

/// Build the status DTO from the bound port and (when the server is
/// running) the LIVE auth state.
///
/// `auth_state` is `Some` ONLY when the server is actually running — it is
/// the very `Arc<AuthState>` the axum task holds, so the reported `pin`
/// equals the PIN the server accepts (and tracks a rotation). When the
/// server is stopped (`None`), the status reports an EMPTY PIN and a QR
/// without a `?pin=` so the panel shows a "stopped" state rather than a
/// throwaway PIN that implies pairing would work.
fn build_status(
    running: bool,
    port: u16,
    auth_state: Option<&auth::AuthState>,
) -> RemoteServerStatus {
    let urls = net::lan_urls(port);
    let pin = auth_state.map(|a| a.pin()).unwrap_or_default();
    let qr_target = qr_target_url(urls.first().map(String::as_str), port, &pin);
    let qr_svg = net::qr_svg(&qr_target);
    RemoteServerStatus {
        running,
        port,
        urls,
        pin,
        qr_svg,
    }
}

/// Compute the URL the QR encodes: the primary LAN URL, or a `localhost`
/// fallback when no LAN interface was found. A `?pin=` query is appended
/// ONLY when `pin` is non-empty (i.e. the server is running); a stopped
/// server's QR carries no PIN. Pure (testable).
fn qr_target_url(primary: Option<&str>, port: u16, pin: &str) -> String {
    let base = match primary {
        Some(p) if !p.is_empty() => p.to_string(),
        _ => format!("http://localhost:{port}"),
    };
    if pin.is_empty() {
        format!("{base}/")
    } else {
        format!("{base}/?pin={pin}")
    }
}

/// v0.19.x FIX: wraps a `TcpStream`, holding a connection-slot permit for
/// the stream's entire lifetime. The permit releases (via `Drop`) exactly
/// when the connection closes, whichever side closes it — that's what
/// makes the cap self-correcting instead of needing an explicit "done"
/// callback threaded through axum/hyper's connection handling.
struct LimitedStream {
    inner: tokio::net::TcpStream,
    _permit: tokio::sync::OwnedSemaphorePermit,
}

impl tokio::io::AsyncRead for LimitedStream {
    fn poll_read(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().inner).poll_read(cx, buf)
    }
}

impl tokio::io::AsyncWrite for LimitedStream {
    fn poll_write(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.get_mut().inner).poll_write(cx, buf)
    }

    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }

    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }
}

/// v0.19.x FIX: wraps a `TcpListener`, gating every accepted connection
/// behind a semaphore permit — bounds CONCURRENT CONNECTIONS, not just
/// concurrent requests within an already-open one. That's the actual
/// slowloris mitigation: an attacker holding many slow/half-open sockets
/// never gets past `accept()` once the cap is hit, so the OS's own TCP
/// backlog absorbs the excess instead of this process handing out
/// unbounded file descriptors for them.
struct LimitedListener {
    inner: tokio::net::TcpListener,
    slots: Arc<Semaphore>,
}

impl axum::serve::Listener for LimitedListener {
    type Io = LimitedStream;
    type Addr = std::net::SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        // Blocks accepting a NEW connection until a slot frees up — the
        // permit is acquired BEFORE the OS-level accept, not after.
        let permit = Arc::clone(&self.slots)
            .acquire_owned()
            .await
            .expect("connection-limit semaphore is never closed");
        // `TcpListener`'s own `Listener::accept` impl already retries
        // forever on transient accept errors (EMFILE backoff etc.), so
        // this never needs its own retry loop.
        let (stream, addr) =
            <tokio::net::TcpListener as axum::serve::Listener>::accept(&mut self.inner).await;
        (
            LimitedStream {
                inner: stream,
                _permit: permit,
            },
            addr,
        )
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        self.inner.local_addr()
    }
}

/// `into_make_service_with_connect_info` (used so every handler/middleware
/// — including [`router::lan_only`], which is the FIRST line of defence for
/// this whole server — can read the peer's real address) needs
/// `C: Connected<IncomingStream<'_, L>>` for whichever listener type `L`
/// is in use. axum only provides a `Connected` impl straight on
/// `SocketAddr` for its own built-in `TcpListener`, and Rust's orphan
/// rules don't allow adding one for `SocketAddr` against a foreign
/// `IncomingStream<'_, LimitedListener>` either (neither `Connected` nor
/// `SocketAddr` nor `IncomingStream` are local to this crate) — hence this
/// thin local wrapper, which IS a legal impl target.
#[derive(Debug, Clone, Copy)]
pub struct PeerAddr(pub std::net::SocketAddr);

impl axum::extract::connect_info::Connected<axum::serve::IncomingStream<'_, LimitedListener>>
    for PeerAddr
{
    fn connect_info(stream: axum::serve::IncomingStream<'_, LimitedListener>) -> Self {
        PeerAddr(*stream.remote_addr())
    }
}

/// Start the LAN remote-control server. Idempotent: if already running it
/// returns the current status instead of double-binding (the `AppState`
/// mutex is held across the whole start, so concurrent callers serialize).
///
/// This is the ONE shared start path: the [`remote_server_start`] command
/// delegates here, and lib.rs's setup hook calls it directly for the
/// launch-time auto-start (v0.16.16) and the `AEROACARS_LAN_AUTOSTART`
/// env hook — same pattern as the bridge calling commands outside IPC via
/// `app.state()`. Deliberately does NOT touch the persisted `enabled`
/// flag: persisting is the command's job (it captures the pilot's toggle
/// intent), so a failed auto-start can never flip the stored state.
pub async fn start_server(app: &AppHandle) -> Result<RemoteServerStatus, UiError> {
    let state = app.state::<AppState>();
    let mut guard = state.remote_server.lock().await;
    if let Some(handle) = guard.as_ref() {
        // Already running — surface the current status from the LIVE auth
        // state the running server holds (NOT a throwaway), so the reported
        // PIN is the one the server actually accepts.
        return Ok(build_status(true, handle.port, Some(&handle.auth)));
    }

    // Use the user-configured + persisted port (defaults to DEFAULT_PORT).
    let port = read_persisted_port(app);
    let auth_state = resolve_auth();
    let ctx = RemoteContext {
        app: app.clone(),
        auth: Arc::clone(&auth_state),
        events: state.remote_events.clone(),
        ws_slots: Arc::new(Semaphore::new(MAX_WS_CONNECTIONS)),
        sim_tablet: false,
    };

    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();

    // A `watch` lets BOTH the serve task's graceful-shutdown future and the
    // shared status-ticker observe the same stop signal, so the ticker is
    // torn down exactly when the server stops (it never stacks across
    // stop/start cycles). The oneshot above still drives `trigger_shutdown`;
    // we forward it into the watch below.
    let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);

    // One shared 1 Hz timer computes the `flight_status` frame ONCE per
    // second and publishes it onto the broadcast bus every WS already
    // subscribes to — instead of every connection polling it itself (an
    // O(connections) amplifier). It stops when the server stops.
    spawn_flight_status_ticker(app.clone(), state.remote_events.clone(), stop_rx, None);

    // Resolve the SPA dir + bind the listener up front so a failure is
    // reported synchronously to the caller (not swallowed in the task).
    let serve_dir = router::resolve_spa_dir(app);
    let listener = router::bind(port).await.map_err(|e| {
        if e.kind() == std::io::ErrorKind::AddrInUse {
            UiError::new(
                "remote_port_in_use",
                format!(
                    "Port {port} ist bereits belegt. Bitte in den Einstellungen einen \
                     anderen Port wählen oder das andere Programm beenden."
                ),
            )
        } else {
            UiError::new(
                "remote_bind_failed",
                format!("Konnte LAN-Server nicht an Port {port} binden: {e}"),
            )
        }
    })?;

    let router = router::build_router(ctx, serve_dir);
    let limited_listener = LimitedListener {
        inner: listener,
        slots: Arc::new(Semaphore::new(MAX_TCP_CONNECTIONS)),
    };
    tauri::async_runtime::spawn(async move {
        tracing::info!(port, "LAN remote-control server listening");
        let serve = axum::serve(
            limited_listener,
            router.into_make_service_with_connect_info::<PeerAddr>(),
        )
        .with_graceful_shutdown(async move {
            let _ = shutdown_rx.await;
            // Signal the shared status-ticker to stop too.
            let _ = stop_tx.send(true);
            tracing::info!("LAN remote-control server shutting down");
        });
        if let Err(e) = serve.await {
            tracing::error!(error = %e, "LAN remote-control server exited with error");
        }
    });

    *guard = Some(RemoteServerHandle {
        shutdown: Some(shutdown_tx),
        port,
        // Store the SAME `Arc<AuthState>` the spawned axum task uses, so
        // later status polls read the live PIN (incl. after a rotation).
        auth: Arc::clone(&auth_state),
    });
    drop(guard);

    Ok(build_status(true, port, Some(&auth_state)))
}

/// Settings-toggle ON: start the LAN server via the shared
/// [`start_server`] path, then persist `enabled=true` so the server
/// auto-starts on the next launch (v0.16.16). Persisted HERE — on the
/// command, i.e. the pilot's explicit toggle action — and only on
/// success, so a failed start (port busy) leaves the stored state as-is.
#[tauri::command]
pub async fn remote_server_start(app: AppHandle) -> Result<RemoteServerStatus, UiError> {
    let status = start_server(&app).await?;
    write_persisted_enabled(&app, true);
    Ok(status)
}

/// Settings-toggle OFF: stop the LAN server (graceful shutdown; no-op if
/// not running) and persist `enabled=false` so the next launch does NOT
/// auto-start it (v0.16.16).
#[tauri::command]
pub async fn remote_server_stop(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<RemoteServerStatus, UiError> {
    let mut guard = state.remote_server.lock().await;
    let port = guard
        .as_ref()
        .map(|h| h.port)
        .unwrap_or_else(|| read_persisted_port(&app));
    // Dropping the handle fires the graceful-shutdown oneshot.
    *guard = None;
    drop(guard);
    write_persisted_enabled(&app, false);
    // Server is now stopped: report no PIN (don't mint a throwaway that
    // would imply pairing works).
    Ok(build_status(false, port, None))
}

/// Current server status (running flag, port, URLs, PIN, QR).
///
/// When the server is RUNNING, the reported PIN comes from the LIVE
/// `AuthState` the server holds (via the handle), so it is byte-for-byte the
/// PIN the server accepts — and it tracks a global-backstop rotation, since
/// rotation mutates that very instance.
///
/// When the server is STOPPED, it reports the persisted port that a
/// `remote_server_start` would bind (so the panel can preview the URLs) but
/// an EMPTY PIN — there is no live auth to honor a PIN, so showing one would
/// be a throwaway that falsely implies pairing works.
#[tauri::command]
pub async fn remote_server_status(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<RemoteServerStatus, UiError> {
    let guard = state.remote_server.lock().await;
    match guard.as_ref() {
        Some(h) => {
            let status = build_status(true, h.port, Some(&h.auth));
            drop(guard);
            Ok(status)
        }
        None => {
            drop(guard);
            let port = read_persisted_port(&app);
            Ok(build_status(false, port, None))
        }
    }
}

/// Set + persist the LAN-server port. Validated to a non-privileged range
/// (1024..=65535) so a tablet can't ask the host to bind a privileged
/// port. Takes effect on the next `remote_server_start`; if the server is
/// currently running the caller should stop+start to rebind. Returns the
/// refreshed status (with the new port + recomputed URLs/QR).
#[tauri::command]
pub async fn remote_server_set_port(
    port: u16,
    app: AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<RemoteServerStatus, UiError> {
    if port < 1024 {
        return Err(UiError::new(
            "remote_port_invalid",
            format!("Port {port} ist reserviert — bitte einen Port ab 1024 wählen."),
        ));
    }
    // v0.2.0 (#msfs-panel, round 2c): the MSFS panel server
    // (crate::panel_server) binds a FIXED port that this command must
    // never be allowed to collide with — see panel_server's module doc.
    // Round 2b already decoupled the two entirely; this closes the one
    // remaining way a pilot could still accidentally re-create the exact
    // conflict that fix was for (Thomas's request, 2026-08-08).
    if port == sim_tablet::SIM_TABLET_PORT {
        return Err(UiError::new(
            "remote_port_reserved_for_sim_tablet",
            format!(
                "Port {port} ist für das Tablet im Simulator reserviert — bitte einen anderen Port wählen."
            ),
        ));
    }
    if port == crate::panel_server::PANEL_SERVER_PORT {
        return Err(UiError::new(
            "remote_port_reserved_for_panel",
            format!(
                "Port {port} ist für das MSFS-In-Sim-Panel reserviert — bitte einen anderen Port wählen."
            ),
        ));
    }
    write_persisted_port(&app, port);

    // The new port takes effect on the next start; if the server is running
    // it keeps its current bound port until restarted. Report the status
    // with the just-set port. When running, read the PIN from the LIVE auth
    // (so it matches what the server accepts); when stopped, report no PIN.
    let guard = state.remote_server.lock().await;
    let status = match guard.as_ref() {
        Some(h) => build_status(true, port, Some(&h.auth)),
        None => build_status(false, port, None),
    };
    drop(guard);
    Ok(status)
}

/// Revoke pairing: mint a fresh bearer token and invalidate the old one.
///
/// v0.19.x FIX: previously a paired tablet's token was permanent — lost,
/// stolen, or unintentionally-shared-PIN pairings had no way to be
/// revoked short of manually editing the secrets file outside the app.
/// This rotates the persisted token (so it takes effect even if the
/// server is currently stopped) and, if the server IS running, swaps it
/// into the LIVE `AuthState` so already-issued tokens stop verifying on
/// the very next request — no restart required. Any device wanting
/// access again must re-pair with the CURRENT pairing PIN; the PIN
/// itself is untouched by this call.
///
/// v0.20.x QS fix: rotating the token alone left an already-open WS
/// session (the channel actually streaming live flight data) completely
/// unaffected — `handle_socket` never re-checks `verify_token` after its
/// initial upgrade. Now also broadcasts [`PAIRING_REVOKED_EVENT`] on the
/// shared event bus, which every open socket treats as an immediate
/// close (see `events::handle_socket`), so a revoked device actually
/// stops receiving data instead of streaming until it disconnects itself.
#[tauri::command]
pub async fn remote_server_revoke_pairing(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<RemoteServerStatus, UiError> {
    let guard = state.remote_server.lock().await;
    match guard.as_ref() {
        Some(h) => {
            h.auth.rotate_token(TOKEN_ACCOUNT);
            state.remote_events.send(RemoteEvent::new(
                PAIRING_REVOKED_EVENT,
                serde_json::json!({}),
            ));
            let status = build_status(true, h.port, Some(&h.auth));
            drop(guard);
            Ok(status)
        }
        None => {
            drop(guard);
            // Not running: still invalidate the persisted token so a
            // device that paired in a previous session can't come back
            // without the server ever starting again.
            auth::rotate_persisted_token(TOKEN_ACCOUNT);
            let port = read_persisted_port(&app);
            Ok(build_status(false, port, None))
        }
    }
}

// ----------------------------------------------------------------------
// Shared flight_status ticker
// ----------------------------------------------------------------------

/// Compute the current `flight_status` payload as a JSON value, or `null`
/// when no flight is active. Synchronous — `crate::flight_status` does not
/// span an `.await`, so it is safe to call inside the timer task without
/// holding a lock across a yield point.
pub(crate) fn current_flight_status_value(app: &AppHandle) -> serde_json::Value {
    let state = app.state::<AppState>();
    let status = crate::flight_status(app.clone(), state);
    serde_json::to_value(status).unwrap_or(serde_json::Value::Null)
}

/// Spawn the single process-wide 1 Hz `flight_status` ticker for the
/// running server. It computes the frame ONCE per tick and publishes it to
/// the broadcast bus (which every WS subscribes to), so `flight_status` is
/// computed once/sec total — NOT once/sec per connection. Publishes only
/// when the JSON actually changed, so an idle tablet sees a quiet stream.
/// Exits when `stop_rx` flips to `true` (server stop / app shutdown).
///
/// `nur_bei_verbindung`: ist er gesetzt (Sim-Tablet), rechnet der Takt nur,
/// solange mindestens ein WS-Steckplatz dieses Servers belegt ist. Das
/// Sim-Tablet-Lauschen ist immer an; ohne geöffnetes Tablet soll es nichts
/// kosten.
/// Wie viele Takte ohne Verbindungsbedingung (LAN-Brücke) gerade laufen.
/// Beide Lauschen teilen sich EINEN Ereignis-Bus; läuft der Takt der
/// LAN-Brücke, versorgt er auch das Sim-Tablet, und dessen eigener Takt
/// schweigt (sonst ginge jeder Stand doppelt an alle Sockets).
static FREIE_TAKTE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Soll ein Takt, der nur bei Verbindung sendet, diesmal schweigen?
fn takt_schweigt(nur_bei_verbindung: bool, freie_takte: usize, frei: usize) -> bool {
    nur_bei_verbindung && (freie_takte > 0 || frei >= MAX_WS_CONNECTIONS)
}

fn spawn_flight_status_ticker(
    app: AppHandle,
    events: RemoteEventBus,
    mut stop_rx: tokio::sync::watch::Receiver<bool>,
    nur_bei_verbindung: Option<Arc<Semaphore>>,
) {
    use std::sync::atomic::Ordering;
    let frei_laufend = nur_bei_verbindung.is_none();
    if frei_laufend {
        FREIE_TAKTE.fetch_add(1, Ordering::SeqCst);
    }
    tauri::async_runtime::spawn(async move {
        let mut ticker = tokio::time::interval(FLIGHT_STATUS_TICK);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut last: Option<serde_json::Value> = None;
        loop {
            tokio::select! {
                res = stop_rx.changed() => {
                    // Sender dropped or signalled stop → end the ticker.
                    if res.is_err() || *stop_rx.borrow() {
                        break;
                    }
                }
                _ = ticker.tick() => {
                    if let Some(slots) = &nur_bei_verbindung {
                        // Niemand verbunden oder der LAN-Takt sendet schon:
                        // schweigen; danach kommt der erste Stand sofort.
                        if takt_schweigt(true, FREIE_TAKTE.load(Ordering::SeqCst), slots.available_permits()) {
                            last = None;
                            continue;
                        }
                    }
                    let value = current_flight_status_value(&app);
                    if last.as_ref() != Some(&value) {
                        last = Some(value.clone());
                        events.send(RemoteEvent::new(FLIGHT_STATUS_EVENT, value));
                    }
                }
            }
        }
        if frei_laufend {
            FREIE_TAKTE.fetch_sub(1, Ordering::SeqCst);
        }
        tracing::debug!("LAN remote: flight_status ticker stopped");
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sim_takt_schweigt_solange_der_lan_takt_laeuft() {
        // Sim-Tablet verbunden (ein Platz belegt), LAN-Takt läuft → schweigen.
        assert!(takt_schweigt(true, 1, MAX_WS_CONNECTIONS - 1));
        // LAN aus, Sim verbunden → senden.
        assert!(!takt_schweigt(true, 0, MAX_WS_CONNECTIONS - 1));
        // Niemand verbunden → schweigen.
        assert!(takt_schweigt(true, 0, MAX_WS_CONNECTIONS));
        // Der LAN-Takt selbst schweigt nie.
        assert!(!takt_schweigt(false, 1, MAX_WS_CONNECTIONS));
    }

    #[test]
    fn settings_persistence_round_trips() {
        // The on-disk JSON body a write produces parses back to the same
        // settings (the file-IO wrapper just reads/writes this body
        // verbatim).
        for port in [8765u16, 1024, 49152, 65535] {
            for enabled in [false, true] {
                let settings = PersistedRemoteSettings { port, enabled };
                let body = serialize_persisted_settings(settings);
                assert_eq!(parse_persisted_settings(&body), settings);
            }
        }
    }

    // v0.16.16 backwards compatibility: a pre-0.16.16 file carries only
    // `port` — it must keep its port and default the new toggle to OFF
    // (an old install never auto-starts until the pilot opts in once).
    #[test]
    fn legacy_port_only_file_defaults_enabled_false() {
        let s = parse_persisted_settings("{\"port\":9000}");
        assert_eq!(s.port, 9000);
        assert!(!s.enabled, "legacy file must NOT enable auto-start");
    }

    #[test]
    fn parse_persisted_settings_falls_back_on_garbage() {
        for garbage in ["", "not json", "{}", "{\"enabled\":true}", "[1,2]"] {
            assert_eq!(
                parse_persisted_settings(garbage),
                PersistedRemoteSettings::default(),
                "garbage {garbage:?} must yield the defaults"
            );
        }
        // Defaults = DEFAULT_PORT + toggle off.
        let d = PersistedRemoteSettings::default();
        assert_eq!(d.port, DEFAULT_PORT);
        assert!(!d.enabled);
        // Port 0 is invalid → fall back to DEFAULT_PORT, but the parsed
        // toggle survives.
        let zero = parse_persisted_settings("{\"port\":0,\"enabled\":true}");
        assert_eq!(zero.port, DEFAULT_PORT);
        assert!(zero.enabled);
    }

    // The write helpers are read-modify-write over the whole struct: prove
    // the pure core (parse → mutate ONE field → serialize → parse) keeps
    // the other field — toggling `enabled` never loses the chosen port,
    // and changing the port never loses the toggle.
    #[test]
    fn read_modify_write_preserves_the_other_field() {
        // Toggle ON against a legacy port-only file (what the first
        // `remote_server_start` after the v0.16.16 update does).
        let mut s = parse_persisted_settings("{\"port\":9000}");
        s.enabled = true;
        let s = parse_persisted_settings(&serialize_persisted_settings(s));
        assert_eq!(s.port, 9000, "toggling enabled must preserve the port");
        assert!(s.enabled);

        // Now change the port (remote_server_set_port) — toggle survives.
        let mut s2 = s;
        s2.port = 9001;
        let s2 = parse_persisted_settings(&serialize_persisted_settings(s2));
        assert_eq!(s2.port, 9001);
        assert!(s2.enabled, "changing the port must preserve the toggle");

        // And toggle OFF — port survives.
        let mut s3 = s2;
        s3.enabled = false;
        let s3 = parse_persisted_settings(&serialize_persisted_settings(s3));
        assert_eq!(s3.port, 9001, "toggling off must preserve the port");
        assert!(!s3.enabled);
    }

    #[test]
    fn qr_target_uses_primary_lan_url_with_pin() {
        let url = qr_target_url(Some("http://192.168.1.10:8765"), 8765, "123456");
        assert_eq!(url, "http://192.168.1.10:8765/?pin=123456");
    }

    #[test]
    fn qr_target_falls_back_to_localhost() {
        // No LAN interface found (offline host) → localhost on the port.
        let url = qr_target_url(None, 9999, "000000");
        assert_eq!(url, "http://localhost:9999/?pin=000000");
        // Empty-string primary treated the same as None.
        let url2 = qr_target_url(Some(""), 9999, "000000");
        assert_eq!(url2, "http://localhost:9999/?pin=000000");
    }

    #[test]
    fn qr_target_omits_pin_when_stopped() {
        // A stopped server reports an empty PIN → the QR must carry NO
        // `?pin=` (showing one would imply pairing works when it can't).
        assert_eq!(
            qr_target_url(Some("http://192.168.1.10:8765"), 8765, ""),
            "http://192.168.1.10:8765/"
        );
        assert_eq!(qr_target_url(None, 9999, ""), "http://localhost:9999/");
    }

    // FIX A regression: the status DTO's PIN must come from the LIVE
    // `AuthState` the running server holds (read via the handle), so it is
    // exactly the PIN the server accepts — and it must track a global-backstop
    // rotation (since rotation mutates that very instance).
    #[test]
    fn running_status_pin_matches_live_auth_and_tracks_rotation() {
        use crate::remote::auth::{AuthError, AuthState};
        use std::net::IpAddr;

        // Stand in for the live `Arc<AuthState>` stored in RemoteServerHandle.
        let live = Arc::new(AuthState::for_test("424242", "tok"));

        // A running server's status reports the EXACT live PIN — proving the
        // Settings/QR PIN is the one `verify`/`try_pin` accepts (the pairing
        // flow now works).
        let status = build_status(true, 8765, Some(&live));
        assert!(status.running);
        assert_eq!(status.pin, "424242");
        assert_eq!(status.pin, live.pin());

        // The token the server accepts is unchanged by all of this.
        assert!(live.verify_token("tok"));

        // Drive the global-backstop rotation on THIS SAME instance, spread
        // across fresh spoofed IPs so no per-IP lockout bites.
        for i in 0..crate::remote::auth::GLOBAL_ROTATE_THRESHOLD {
            let ip: IpAddr = format!("10.0.{}.{}", i / 256, i % 256).parse().unwrap();
            assert_eq!(live.try_pin(ip, "000000"), Err(AuthError::BadPin));
        }
        let rotated = live.pin();
        assert_ne!(rotated, "424242", "PIN must rotate after the backstop");

        // Status read AFTER the rotation reflects the rotated PIN — because
        // it reads the same live instance, not a throwaway. This is the core
        // of FIX A: the reported PIN always equals the accepted PIN.
        let status_after = build_status(true, 8765, Some(&live));
        assert_eq!(status_after.pin, rotated);
        assert_eq!(status_after.pin, live.pin());
        // The persisted bearer token still works through a rotation.
        assert!(live.verify_token("tok"));
    }

    // FIX A: a STOPPED server reports no PIN (no throwaway).
    #[test]
    fn stopped_status_reports_no_pin() {
        let status = build_status(false, 8765, None);
        assert!(!status.running);
        assert!(status.pin.is_empty(), "stopped server must report no PIN");
    }

    #[test]
    fn ws_semaphore_caps_concurrent_sessions() {
        // The router uses `try_acquire_owned` on exactly this semaphore to
        // bound concurrent WS sessions; a permit is held for the life of
        // the socket. Prove: MAX_WS_CONNECTIONS permits are grantable, the
        // next is refused, and releasing one frees a slot again.
        let sem = Arc::new(Semaphore::new(MAX_WS_CONNECTIONS));
        let mut held = Vec::new();
        for _ in 0..MAX_WS_CONNECTIONS {
            held.push(
                Arc::clone(&sem)
                    .try_acquire_owned()
                    .expect("permit within cap"),
            );
        }
        // One past the cap is refused (router returns 503 here).
        assert!(Arc::clone(&sem).try_acquire_owned().is_err());
        // A disconnect releases its permit → a new session fits again.
        drop(held.pop());
        assert!(Arc::clone(&sem).try_acquire_owned().is_ok());
    }

    // v0.19.x FIX: LimitedListener must bound RAW TCP connections at the
    // accept() level (not just WS upgrades) — the actual slowloris
    // mitigation. Real listener, real TCP connections, no mocking.
    #[tokio::test]
    async fn tcp_connection_cap_blocks_accept_beyond_the_limit() {
        use axum::serve::Listener as _;
        let raw = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback");
        let addr = raw.local_addr().expect("local_addr");
        let slots = Arc::new(Semaphore::new(2));
        let mut limited = LimitedListener {
            inner: raw,
            slots: Arc::clone(&slots),
        };

        // First two connections fit within the cap and accept promptly.
        let _c1 = tokio::net::TcpStream::connect(addr)
            .await
            .expect("client 1 connects");
        let (s1, _) = limited.accept().await;
        let _c2 = tokio::net::TcpStream::connect(addr)
            .await
            .expect("client 2 connects");
        let (s2, _) = limited.accept().await;

        // A third connection: the OS backlog accepts the client-side
        // connect() regardless, but our accept() must NOT resolve while
        // both slots are still held — race it against a short timeout.
        let _c3 = tokio::net::TcpStream::connect(addr)
            .await
            .expect("client 3 connects (OS backlog, not our accept)");
        let blocked =
            tokio::time::timeout(std::time::Duration::from_millis(200), limited.accept()).await;
        assert!(
            blocked.is_err(),
            "accept() must block once MAX_TCP_CONNECTIONS-equivalent slots are exhausted"
        );

        // Closing one held connection releases its permit — the pending
        // accept() can now complete.
        drop(s1);
        let freed = tokio::time::timeout(std::time::Duration::from_secs(2), limited.accept()).await;
        assert!(freed.is_ok(), "accept() must proceed once a slot frees up");

        drop(s2);
    }
}
