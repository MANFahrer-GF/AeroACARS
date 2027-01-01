//! Hoppie ACARS network PDC/CPDLC wiring (v1.3.0, #Hoppie-PDC-CPDLC —
//! see docs/spec/v1.3.0-hoppie-pdc-cpdlc.md).
//!
//! AeroACARS talks to the free Hoppie ACARS network
//! (`hoppie.nl/acars/`) to let a pilot request a PDC (Pre-Departure
//! Clearance) and exchange CPDLC messages without leaving the app —
//! the protocol/data logic (wire codec, GOLD element table, MIN/MRN
//! threading, PDC formatting) lives in the pure `hoppie-protocol`
//! crate; this module is the thin Tauri-facing wiring layer: shared
//! HTTP client, settings/secrets persistence, the background poller,
//! and the commands the settings panel + (from Phase 2 on) the CPDLC
//! tab call.
//!
//! ## Opt-in by default
//!
//! [`settings::HoppieSettings::enabled`] defaults to `false`. Until a
//! pilot switches it on AND stores a logon code, [`hoppie_connect`]
//! refuses to start — no poller, no requests to hoppie.nl, no
//! notifications. Pilots who don't want PDC/CPDLC at all are entirely
//! unaffected, matching how the LAN remote-control server
//! ([`crate::remote`]) is opt-in.
//!
//! ## Logon-code validation
//!
//! The official docs (`hoppie.nl/acars/system/tech.html`) describe a
//! `ping` request as the way to "test whether the link works" without
//! registering the station as online or locking the callsign — see
//! [`verify_logon`]. [`hoppie_verify_logon_code`] exposes this
//! standalone (for a "Test code" button in the settings panel, before
//! the pilot even saves it), and [`hoppie_connect`] runs the same
//! check before starting the poller, so a stale/typo'd code surfaces
//! immediately as a clear error instead of polling silently into the
//! void.
//!
//! ## Lifecycle
//!
//! [`HoppieHandle`] mirrors `remote::RemoteServerHandle`'s shape: an
//! `Option<HoppieHandle>` field on `AppState`, `Some` while the poller
//! is running, dropping it (via [`hoppie_disconnect`] or app shutdown)
//! fires the stop signal.

pub mod poller;
mod session;
pub mod settings;

use session::HoppieSession;

use std::sync::{Arc, Mutex as StdMutex};

use serde::Serialize;
use tauri::AppHandle;
use tokio::sync::watch;

use crate::{akt, log_activity_handle_t, ActivityLevel, AppState, UiError};

pub use settings::HoppieSettings;

/// `crates/secrets` account name for the Hoppie logon code — treated
/// as a credential, same as the existing MQTT/phpVMS API keys.
const HOPPIE_LOGON_CODE_ACCOUNT: &str = "hoppie_logon_code";

/// Hoppie `connect.html` aus dem Laufzeit-Paket (P-3.60).
fn base_url() -> &'static str {
    &paket_endpunkte::endpunkte().hoppie
}

/// Shared HTTP client — built ONCE and reused, mirroring
/// `crates/api-client`'s `Client::new` (which explicitly warns against
/// constructing a fresh `reqwest::Client` per request). The rustls
/// `CryptoProvider` pitfall that comment describes is moot here in
/// practice, since `run()` installs the process-wide default before
/// `.setup()` (and therefore this code) ever executes — but reusing
/// one client is still the right call for connection pooling.
pub struct HoppieHttp {
    http: reqwest::Client,
    /// Always [`base_url()`] in the app; the replay tests point it at a
    /// local stand-in (see `HoppieHttp::for_test`).
    base_url: String,
}

/// Frist einer Hoppie-Anfrage (auch der Abmeldung beim Beenden,
/// `beenden::FRIST_HOPPIE_MQTT` rechnet damit).
pub(crate) const HTTP_FRIST: std::time::Duration = std::time::Duration::from_secs(15);

impl HoppieHttp {
    fn new() -> Result<Self, UiError> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("AeroACARS/", env!("CARGO_PKG_VERSION")))
            // 15s connection timeout per the official docs'
            // recommendation (this is the CONNECT timeout, not the
            // polling rate — see poller.rs for that).
            .timeout(HTTP_FRIST)
            .build()
            .map_err(|e| UiError::new("hoppie_http_init", e.to_string()))?;
        Ok(Self {
            http,
            base_url: base_url().to_string(),
        })
    }

    /// v1.9.5 (#hoppie-replay): a client talking to a local stand-in
    /// server instead of hoppie.nl — tests only.
    #[cfg(test)]
    pub(crate) fn for_test(base_url: &str) -> Self {
        Self {
            http: reqwest::Client::new(),
            base_url: base_url.to_string(),
        }
    }

    async fn send(
        &self,
        req: &hoppie_protocol::wire::HoppieRequest,
    ) -> Result<hoppie_protocol::wire::HoppieResponseLine, UiError> {
        let pairs = hoppie_protocol::wire::query_pairs(req);
        // POST, not GET. The official docs: "in most cases, you will
        // want to use POST protocol to avoid having to URL-encode the
        // packet and/or run into maximum URL length limits. Good
        // practice is to always keep URLs under 256 characters." A
        // single free-text element blows past that as a query string —
        // the logon code alone is ~24 chars and every '/' in the
        // /data2/ prefix percent-encodes to three.
        let resp = self
            .http
            .post(&self.base_url)
            .form(&pairs)
            .send()
            .await
            .map_err(redact_transport_error)?;
        let body = resp.text().await.map_err(redact_transport_error)?;
        hoppie_protocol::wire::parse_response(&body)
            .map_err(|e| UiError::new("hoppie_protocol", e.to_string()))
    }
}

/// Turn a transport failure into something safe to show a pilot.
///
/// `reqwest`'s `Display` appends the request URL, and ours carries
/// `?logon=<the pilot's secret>`. That string was ending up in a UI
/// tooltip. The real cause still reaches the log, where it belongs.
fn redact_transport_error(e: reqwest::Error) -> UiError {
    tracing::warn!(error = %e, "hoppie: transport error");
    let kind = if e.is_timeout() {
        "Zeitüberschreitung"
    } else if e.is_connect() {
        "Keine Verbindung zum Hoppie-Netz"
    } else {
        "Netzwerkfehler"
    };
    UiError::new("hoppie_network", kind)
}

/// Result of a logon-code check.
#[derive(Debug, Clone, Serialize)]
pub struct VerifyOutcome {
    pub valid: bool,
    pub reason: Option<String>,
}

/// Test a logon code with a single side-effect-free `ping` (see the
/// module docs). Shared by [`hoppie_verify_logon_code`] (standalone,
/// settings-panel "Test code" button) and [`hoppie_connect`] (run once
/// automatically before starting the poller).
async fn verify_logon(http: &HoppieHttp, logon: &str, callsign: &str) -> VerifyOutcome {
    let req = hoppie_protocol::wire::HoppieRequest {
        logon: logon.to_string(),
        from: callsign.to_string(),
        to: settings::DEFAULT_STATION_ID.to_string(),
        kind: hoppie_protocol::wire::PacketKind::Ping,
        packet: None,
    };
    match http.send(&req).await {
        Ok(hoppie_protocol::wire::HoppieResponseLine::Ok)
        | Ok(hoppie_protocol::wire::HoppieResponseLine::OkWithPayload(_)) => VerifyOutcome {
            valid: true,
            reason: None,
        },
        Ok(hoppie_protocol::wire::HoppieResponseLine::Error(reason)) => VerifyOutcome {
            valid: false,
            reason: Some(reason),
        },
        Err(e) => VerifyOutcome {
            valid: false,
            reason: Some(e.message),
        },
    }
}

/// What we know about one CPDLC message beyond its GOLD content: when
/// it crossed the wire and which station it crossed to/from.
///
/// v1.6.12 (#pdc-station): the station is recorded PER MESSAGE. It used
/// to be reconstructed at render time from whatever station the UI had
/// configured, which meant a reply's "sent to" label could change
/// retroactively while the pilot typed in the recipient box — and left
/// no way at all to check where an acknowledgement actually went after a
/// clearance was cancelled for a missing ACK.
#[derive(Debug, Clone)]
pub(crate) struct MsgMeta {
    pub at: chrono::DateTime<chrono::Utc>,
    /// Sender for an uplink, addressee for our own downlink — the value
    /// that was on the wire, never a UI field.
    ///
    /// KNOWN LIMIT (QS 19.08.2026), inherited from `CpdlcThread`: the key
    /// is `(direction, MIN)`, not `(station, direction, MIN)`. Two
    /// facilities each numbering their uplinks from 1 therefore share a
    /// slot, and the newer message wins — the same "newest entry for this
    /// MIN is the live one" rule `CpdlcThread::find_current_entry_mut`
    /// applies. That's exactly right for what THIS table is for —
    /// resolving where a REPLY must go (`resolve_reply_station`), which
    /// only ever cares about the current, live entry for a MIN, never a
    /// superseded one. Keying by station too is a protocol-crate change
    /// (`ThreadEntry` carries no station field — `thread.rs` is
    /// deliberately wall-clock- and station-free) and still isn't done.
    ///
    /// v1.7.20 (#pdc-cpdlc-session-end) QS round 2: this table used to
    /// ALSO back `hoppie_get_thread`'s displayed station/timestamp for
    /// every history row, including already-superseded ones — which
    /// broke the instant `resolve_min_collision`'s `SupersedeExisting`
    /// case started being reachable (a manual switch or an `END SERVICE`
    /// with no named successor, then the OLD station's already-queued
    /// traffic finally arriving and colliding with a live MIN from the
    /// facility we're now on): the superseded row's card showed the NEW
    /// station/time, not its own — a `HashMap`, not a `Vec`, so the
    /// same key can only ever hold one occupant. Display now reads
    /// [`HistoryMeta`] instead, keyed by each entry's stable position in
    /// `history()` rather than by MIN — never mixed up across a
    /// collision, because every occurrence gets its own slot. This table
    /// keeps its old, MIN-keyed shape unchanged for reply routing, which
    /// needs "the current one" semantics, not "this exact one".
    pub station: String,
    /// Uplinks only: the MIN as it was ON THE WIRE, when the thread holds
    /// the message under a wiring-internal MIN instead (see
    /// `HoppieSession::allocate_internal_uplink_min`). A reply's MRN must
    /// carry this value, never the internal one. `None` for downlinks.
    pub wire_min: Option<u32>,
}

/// Per-message metadata keyed by `(is_uplink, MIN)`.
///
/// The direction is part of the key because the two MIN spaces are
/// independent — ATC numbers uplinks, we number downlinks, and both
/// typically start near 1. Sharing one key let an inbound message
/// overwrite the timestamp of our own.
pub(crate) type MinMeta = std::collections::HashMap<(bool, u32), MsgMeta>;

/// Per-message metadata keyed by an uplink's stable position in
/// `CpdlcThread::history()` (its index at the moment it was pushed —
/// never reused, since `history` is append-only and existing entries are
/// only ever mutated in place, never removed or reordered).
///
/// v1.7.20 (#pdc-cpdlc-session-end) QS round 2: exists specifically so
/// `hoppie_get_thread` can show the CORRECT station/timestamp for EVERY
/// row, including ones `MinMeta`'s shared `(direction, MIN)` key can no
/// longer disambiguate once two different stations' uplinks share a MIN
/// (see [`MsgMeta::station`]'s doc comment). Uplinks only, for now — no
/// downlink display bug was found, and every downlink already has its
/// own unique MIN (we allocate them ourselves), so no collision is
/// possible on that side to begin with.
pub(crate) type HistoryMeta = std::collections::HashMap<usize, MsgMeta>;

/// One sent or received telex/PDC-request-reply line. CPDLC messages
/// (MIN/MRN-threaded) live in `HoppieHandle::thread` instead — this is
/// only for the un-threaded plain-telex traffic PDC uses, which has no
/// GOLD element table entry of its own (see `hoppie-protocol::pdc`'s
/// docs).
pub(crate) struct TelexEntry {
    direction: &'static str,
    text: String,
    at: chrono::DateTime<chrono::Utc>,
    /// Sender for a received telex, addressee for one we sent — read off
    /// the wire, not off the composer's recipient field (see
    /// [`MsgMeta::station`] for why that distinction cost a clearance).
    station: String,
    /// True when this arrived on the CPDLC channel but carried no
    /// parseable `/data2/` header — vSMR sends STANDBY, "UNABLE CALL ON
    /// FREQ" and its logon refusal that way. It has no MIN/MRN so it
    /// can't join the threaded history, but it must still surface in the
    /// CPDLC log rather than the PDC tab, which is a different
    /// conversation entirely.
    from_cpdlc_channel: bool,
    /// QS round 3 (07.09.2026, #pdc-cpdlc-session-end): true only for the
    /// stale-uplink-from-an-abandoned-station entries `poller.rs` routes
    /// here instead of into the MIN/MRN thread (see
    /// `MinCollisionResolution::SupersedeIncoming` and the abandoned-
    /// station check next to it). `false` for every ordinary telex/
    /// undecodable-packet entry. Threaded straight through to
    /// `ThreadEntryDto::superseded` so the UI greys these out exactly
    /// like a superseded CPDLC entry — without it, a discarded stale
    /// clearance ("CLIMB TO...") displayed with no marking at all reads
    /// as a normal, currently-actionable instruction.
    superseded: bool,
}

/// Lives in `AppState::hoppie` while the poller is running, `None`
/// while stopped. Same start/stop-via-`Drop` shape as
/// `remote::RemoteServerHandle`.
pub struct HoppieHandle {
    stop_tx: watch::Sender<bool>,
    /// Same shared client the poller uses — commands issued after
    /// connect (e.g. sending a PDC request) reuse it rather than
    /// building a fresh one, per the "build once" principle in
    /// [`HoppieHttp`]'s docs.
    http: Arc<HoppieHttp>,
    /// Station identity, its lifecycle (pending/accepted/ended), and the
    /// pure MIN/MRN automaton (`session.thread`) — ONE struct behind ONE
    /// lock, replacing four independently-updated fields
    /// (`thread`/`to_station`/`ended_sessions`/`next_data_authority`)
    /// that QS rounds 3-5 (07.09.2026, #pdc-session-model) each found a
    /// real P1 in, all traceable to the same root cause: no single lock
    /// made an update to all four atomic. See `session.rs`'s module doc
    /// comment for the specific findings this closes.
    session: Arc<StdMutex<HoppieSession>>,
    telex_log: Arc<StdMutex<Vec<TelexEntry>>>,
    /// (direction, MIN) -> when we sent/received it. The pure
    /// `CpdlcThread` is deliberately wall-clock-free (keeps it a pure,
    /// fast-testable state machine); this wiring-layer map is the only
    /// place a CPDLC message's timestamp lives.
    ///
    /// Keyed by direction as well as MIN because the two numbering
    /// spaces are INDEPENDENT: ATC assigns uplink MINs, we assign
    /// downlink MINs, and both commonly start near 1. A shared map let
    /// an inbound message overwrite the timestamp of our own — which
    /// reordered the log and could mask or fabricate a logon timeout.
    min_meta: Arc<StdMutex<MinMeta>>,
    /// Per-occurrence display metadata for received uplinks — see
    /// [`HistoryMeta`]'s doc comment for why `min_meta` alone can't
    /// correctly label a superseded row once two stations' MINs collide.
    history_meta: Arc<StdMutex<HistoryMeta>>,
    last_error: Arc<StdMutex<Option<String>>>,
    last_verify: Option<VerifyOutcome>,
    /// Resolved at connect time — reused by every send command so they
    /// don't need to re-resolve settings/active-flight state.
    from_callsign: String,
    /// v1.9.5 (#hoppie-pdc-fast-poll): nudges the poller after a send so
    /// it re-evaluates its cadence at once instead of finishing a baseline
    /// sleep of up to 75 s first — see `poller::spawn`.
    poll_wake: Arc<tokio::sync::Notify>,
}

impl Drop for HoppieHandle {
    fn drop(&mut self) {
        let _ = self.stop_tx.send(true);
    }
}

/// Returned by [`hoppie_connect`]/[`hoppie_disconnect`]/[`hoppie_status`].
#[derive(Debug, Clone, Serialize)]
pub struct HoppieStatus {
    pub connected: bool,
    pub logged_on: bool,
    pub pending_response_count: usize,
    /// Open UPLINKS only — what the pilot still owes ATC an answer for.
    /// The tab badge and the attention banner use THIS, never
    /// `pending_response_count`, which also counts our own outstanding
    /// requests (see `CpdlcThread::pending_uplink_count`).
    pub pending_uplink_count: usize,
    pub last_error: Option<String>,
    pub logon_verified: Option<VerifyOutcome>,
    /// The station every message in the thread is to/from — shown as
    /// a per-message label in the UI. `None` while disconnected.
    pub station_id: Option<String>,
    /// A `REQUEST LOGON` is out and its answer hasn't arrived yet — the
    /// DCDU's interim "LOGON SENT" state. Comes from the thread state
    /// machine rather than being guessed in the UI: inferring it from
    /// "we have sent some CPDLC message" was wrong the moment anything
    /// else had been sent, and left the header claiming a logon was in
    /// flight right after the pilot logged OFF.
    pub logon_pending: bool,
    /// A `REQUEST LOGON` has been outstanding longer than
    /// [`LOGON_TIMEOUT_SECS`]. Plenty of stations never answer one — a
    /// delivery desk, or any controller client without CPDLC logon — and
    /// without this the UI would sit on "logon sent" indefinitely.
    pub logon_timed_out: bool,
}

/// How long to wait for an answer to `REQUEST LOGON` before telling the
/// pilot it isn't coming. Three baseline poll cycles (60s each) — long
/// enough that a slow round trip isn't mistaken for silence.
const LOGON_TIMEOUT_SECS: i64 = 180;

fn build_status(handle: &Option<HoppieHandle>) -> HoppieStatus {
    match handle {
        Some(h) => {
            let session = h.session.lock().expect("hoppie session mutex");
            let logon_pending = session.is_logon_pending();
            let logon_timed_out = session
                .pending_logon_min()
                .and_then(|min| {
                    h.min_meta
                        .lock()
                        .expect("hoppie min_meta mutex")
                        .get(&(false, min))
                        .map(|meta| meta.at)
                })
                .is_some_and(|sent| (chrono::Utc::now() - sent).num_seconds() > LOGON_TIMEOUT_SECS);
            HoppieStatus {
                connected: true,
                logged_on: session.is_logged_on(),
                pending_response_count: session.thread.pending_response_count(),
                pending_uplink_count: session.thread.pending_uplink_count(),
                last_error: h
                    .last_error
                    .lock()
                    .expect("hoppie last_error mutex")
                    .clone(),
                logon_verified: h.last_verify.clone(),
                station_id: Some(session.addressee()),
                logon_pending,
                logon_timed_out,
            }
        }
        None => HoppieStatus {
            connected: false,
            logged_on: false,
            pending_response_count: 0,
            pending_uplink_count: 0,
            last_error: None,
            logon_verified: None,
            station_id: None,
            logon_pending: false,
            logon_timed_out: false,
        },
    }
}

// ----------------------------------------------------------------------
// Tauri commands
// ----------------------------------------------------------------------

#[tauri::command]
pub fn hoppie_get_settings(app: AppHandle) -> HoppieSettings {
    settings::read_settings(&app)
}

// Nicht auf dem Hauptfaden: fragt nach dem laufenden Flug. Die Reihenfolge
// zweier Speicherungen hält `rufzeichen_sperre`.
#[tauri::command(async)]
pub fn hoppie_set_settings(app: AppHandle, mut settings: HoppieSettings) -> HoppieSettings {
    let _sperre = rufzeichen_sperre();
    let alt = normalisiertes_rufzeichen(settings::read_settings(&app).callsign_override.as_deref());
    let mut neu = normalisiertes_rufzeichen(settings.callsign_override.as_deref());
    let verworfen = settings::read_bindung(&app).filter(|b| b.verworfen).map(|b| b.rufzeichen);
    if echo_eines_verworfenen(alt.as_deref(), neu.as_deref(), verworfen.as_deref(), settings.rufzeichen_eingegeben) {
        settings.callsign_override = None;
        neu = None;
    }
    let eingegeben = std::mem::take(&mut settings.rufzeichen_eingegeben);
    settings::write_settings(&app, &settings);
    // Neues oder geaendertes eigenes Rufzeichen an den laufenden Flug binden
    // (ohne Flug: an den naechsten); geloescht → Bindung weg. Unveraendert
    // (z. B. nur der Ton umgeschaltet) bleibt die Bindung, wie sie ist.
    // Bewusst eingegeben bindet immer neu — auch derselbe Wert, der noch an
    // einem frueheren Flug haengt.
    if alt != neu || eingegeben {
        let bindung = neu.map(|rufzeichen| settings::RufzeichenBindung {
            rufzeichen,
            pirep_id: aktive_pirep_id(&app),
            verworfen: false,
        });
        settings::write_bindung(&app, bindung.as_ref());
    }
    settings
}

/// Rein (testbar): Schickt eine veraltete Ansicht das gerade verworfene
/// Rufzeichen zurueck, ohne dass der Pilot es eingegeben hat? Dann nicht
/// uebernehmen — sonst waere der Eintrag vom Vorflug nach dem naechsten
/// Speichern (Ton, Ein/Aus, Tablet) wieder da.
pub(crate) fn echo_eines_verworfenen(
    gespeichert: Option<&str>,
    ankommend: Option<&str>,
    verworfen: Option<&str>,
    eingegeben: bool,
) -> bool {
    !eingegeben && gespeichert.is_none() && ankommend.is_some() && ankommend == verworfen
}

/// Eine Sperre fuer alles, was Rufzeichen-Eintrag und Bindung liest und
/// zurueckschreibt (Speichern aus der Oberflaeche, Binden, Verwerfen) —
/// sonst ueberschreibt ein Verwerfen einen gleichzeitig gespeicherten Stand.
fn rufzeichen_sperre() -> std::sync::MutexGuard<'static, ()> {
    static SPERRE: StdMutex<()> = StdMutex::new(());
    SPERRE.lock().unwrap_or_else(|e| e.into_inner())
}

#[tauri::command(async)]
pub fn hoppie_set_logon_code(code: String) -> Result<(), UiError> {
    let trimmed = code.trim();
    if trimmed.is_empty() {
        return Err(UiError::new(
            "hoppie_logon_code_empty",
            "Logon-Code darf nicht leer sein.",
        ));
    }
    secrets::store_api_key(HOPPIE_LOGON_CODE_ACCOUNT, trimmed)
        .map_err(|e| UiError::new("hoppie_secrets", e.to_string()))
}

#[tauri::command(async)]
pub fn hoppie_has_logon_code() -> Result<bool, UiError> {
    Ok(secrets::load_api_key(HOPPIE_LOGON_CODE_ACCOUNT)
        .map_err(|e| UiError::new("hoppie_secrets", e.to_string()))?
        .is_some())
}

/// Der hinterlegte Code im Klartext fuer Einstellungen › Cockpit (Thomas
/// 31.10.2026: nachsehen, ob er stimmt). Bewusst nicht in der LAN-Bruecke.
#[tauri::command(async)]
pub fn hoppie_get_logon_code() -> Result<Option<String>, UiError> {
    secrets::load_api_key(HOPPIE_LOGON_CODE_ACCOUNT)
        .map_err(|e| UiError::new("hoppie_secrets", e.to_string()))
}

#[tauri::command(async)]
pub fn hoppie_clear_logon_code() -> Result<(), UiError> {
    secrets::delete_api_key(HOPPIE_LOGON_CODE_ACCOUNT)
        .map_err(|e| UiError::new("hoppie_secrets", e.to_string()))
}

/// Whether a station is currently logged on to the Hoppie network.
#[derive(Debug, Clone, Serialize)]
pub struct StationStatus {
    pub station: String,
    /// `true` only when the network listed the station as online. A
    /// `false` means "not listed" — which is also what a network error
    /// looks like, hence `reason`.
    pub online: bool,
    /// Set when the check itself failed, as opposed to the station
    /// simply not being there. The UI must not claim "offline" when it
    /// actually means "couldn't ask".
    pub reason: Option<String>,
}

/// Ask the network whether `station` is online, so the pilot isn't left
/// sending a clearance request into a void.
///
/// The protocol has no delivery or read receipt: `ok` on a send only
/// means the message reached the addressee's mailbox, and `peek` shows
/// our own mailbox, not theirs. Whether a controller is even connected
/// is the one thing we CAN establish — via `ping`, which the docs
/// describe as side-effect-free (it does not register us as online or
/// lock the callsign), so it is safe to call before every send.
#[tauri::command]
pub async fn hoppie_ping_station(
    state: tauri::State<'_, AppState>,
    station: String,
) -> Result<StationStatus, UiError> {
    let station = station.trim().to_uppercase();
    if station.is_empty() {
        return Err(UiError::new(
            "hoppie_no_station",
            "Keine Station angegeben.",
        ));
    }
    // Take what we need and DROP the lock before the round trip. Holding
    // it across a request that can run into the 15s timeout would stall
    // every other command on the same mutex — including the status poll
    // and a pilot pressing WILCO on a live clearance.
    let (http, from_callsign) = {
        let guard = state.hoppie.lock().await;
        let handle = guard.as_ref().ok_or_else(|| {
            UiError::new(
                "hoppie_not_connected",
                "Nicht mit Hoppie ACARS verbunden — zuerst verbinden.",
            )
        })?;
        (Arc::clone(&handle.http), handle.from_callsign.clone())
    };
    let logon = resolve_logon_code()?;
    Ok(ping_station(&http, logon, from_callsign, station).await)
}

/// One `ping` round trip asking whether `station` is registered — shared
/// by [`hoppie_ping_station`] (the badge) and the pre-logon check in
/// [`hoppie_send_logon_request`]. Never fails: a failed CHECK comes back
/// as `online: false` with `reason` set, which callers must not read as
/// "offline".
async fn ping_station(
    http: &HoppieHttp,
    logon: String,
    from_callsign: String,
    station: String,
) -> StationStatus {
    let req = hoppie_protocol::wire::HoppieRequest {
        logon,
        from: from_callsign,
        // A ping is addressed to the SERVER, not to the station being
        // asked about. The docs: the `to` field is "ignored for certain
        // messages that are essentially sent to the server ... but you
        // still need to provide something. Such as SERVER." Putting the
        // station here risks the server rejecting an unknown callsign,
        // which would surface as "couldn't check" for every typo.
        to: settings::DEFAULT_STATION_ID.to_string(),
        kind: hoppie_protocol::wire::PacketKind::Ping,
        // The payload names who we're asking about; the reply lists
        // whichever of them are online.
        packet: Some(station.clone()),
    };
    match http.send(&req).await {
        Ok(hoppie_protocol::wire::HoppieResponseLine::OkWithPayload(body)) => {
            let online = hoppie_protocol::wire::parse_ping_stations(&body)
                .iter()
                .any(|s| s.eq_ignore_ascii_case(&station));
            StationStatus {
                station,
                online,
                reason: None,
            }
        }
        // A bare `ok` carries no station list — nobody matched.
        Ok(hoppie_protocol::wire::HoppieResponseLine::Ok) => StationStatus {
            station,
            online: false,
            reason: None,
        },
        Ok(hoppie_protocol::wire::HoppieResponseLine::Error(reason)) => StationStatus {
            station,
            online: false,
            reason: Some(reason),
        },
        Err(e) => StationStatus {
            station,
            online: false,
            reason: Some(e.message),
        },
    }
}

/// Identity of the connection (which session object) and of its state
/// (`persist_generation` moves on every logon, acceptance, cancellation
/// and session end) — see `hoppie_send_logon_request`'s pre-check.
///
/// The session `Arc` itself is HELD (external QS, Codex 28.09.2026, P2):
/// comparing a bare address could be fooled by a reconnect whose new
/// session reuses the freed allocation.
type SessionFingerprint = (Arc<StdMutex<HoppieSession>>, u64);

fn session_fingerprint(handle: &HoppieHandle) -> SessionFingerprint {
    let generation = handle.session.lock().expect("hoppie session mutex").persist_generation();
    (Arc::clone(&handle.session), generation)
}

/// Refuse to act on a logon decision taken before the pre-check ping
/// when the connection or its session changed during that ping.
fn unchanged_during_precheck(
    before: &SessionFingerprint,
    after: &SessionFingerprint,
) -> Result<(), UiError> {
    if Arc::ptr_eq(&before.0, &after.0) && before.1 == after.1 {
        return Ok(());
    }
    Err(UiError::new(
        "hoppie_state_changed",
        "Während der Prüfung hat sich die Verbindung geändert (z. B. eine Übergabe) — \
         Logon nicht gesendet. Bitte den aktuellen Stand ansehen und erneut senden.",
    ))
}

/// v1.9.5 (#hoppie-logon-precheck): whether a `REQUEST LOGON` to the
/// pinged station should go out at all. Fenix (`FenixSystem.exe`) and
/// FlyByWire (`AcarsConnector.isStationAvailable`) both ping first and
/// refuse to send to a station that is not registered — the request
/// would sit in a mailbox nobody reads while the pilot waits out the
/// 180 s timeout, and a stale logon would greet the controller who
/// connects later.
///
/// Only a DEFINITE "not registered" blocks. A check that itself failed
/// (`reason` set: timeout, server error) lets the logon go out — the
/// network being flaky is no reason to withhold the request.
fn logon_precheck(status: &StationStatus) -> Result<(), UiError> {
    if status.online || status.reason.is_some() {
        return Ok(());
    }
    Err(UiError::new(
        "hoppie_station_offline",
        format!(
            "{} ist gerade nicht bei Hoppie angemeldet — Logon nicht gesendet. \
             Die CPDLC-Kennung der Station steht meist im ATIS (z. B. „CPDLC LOGON EDGG“). \
             Nochmal „Anmelden“ drücken schickt ihn trotzdem.",
            status.station
        ),
    ))
}

/// Start the poller. Idempotent — returns the current status without
/// double-starting if already connected (the `AppState` mutex is held
/// across the whole start, so concurrent callers serialize, same as
/// `remote::start_server`). Verifies the stored logon code BEFORE
/// starting the poll loop — see the module docs.
#[tauri::command]
pub async fn hoppie_connect(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<HoppieStatus, UiError> {
    let mut guard = state.hoppie.lock().await;
    if guard.is_some() {
        return Ok(build_status(&guard));
    }

    let settings = settings::read_settings(&app);
    if !settings.enabled {
        return Err(UiError::new(
            "hoppie_disabled",
            "Hoppie ACARS ist in den Einstellungen deaktiviert.",
        ));
    }
    let logon = match secrets::load_api_key(HOPPIE_LOGON_CODE_ACCOUNT)
        .map_err(|e| UiError::new("hoppie_secrets", e.to_string()))?
    {
        Some(code) => code,
        None => {
            return Err(UiError::new(
                "hoppie_no_logon_code",
                "Kein Hoppie-Logon-Code hinterlegt.",
            ))
        }
    };
    // Explicit override wins; otherwise fall back to the active flight's
    // callsign (same direct-mutex-read pattern every other subsystem
    // uses for `ActiveFlight` — no pub/sub, see `flight_context`).
    let from = match resolve_callsign(&app) {
        Some(cs) => cs,
        None => {
            return Err(UiError::new(
                "hoppie_no_callsign",
                "Kein Callsign hinterlegt und kein aktiver Flug — bitte in den Hoppie-Einstellungen setzen.",
            ))
        }
    };

    let http = Arc::new(HoppieHttp::new()?);
    let verify = verify_logon(&http, &logon, &from).await;
    if !verify.valid {
        return Err(UiError::new(
            "hoppie_invalid_logon",
            verify
                .reason
                .clone()
                .unwrap_or_else(|| "Logon-Code ungültig.".to_string()),
        ));
    }

    // Clean up ONLY a session we actually left open. `open_session` is
    // written when a logon is accepted and cleared on logoff, so a
    // marker here means the previous run died without logging off
    // (crash, kill, power loss) and the facility still holds us.
    //
    // Firing this unconditionally was wrong and controller-visible: an
    // unsolicited LOGOFF matches none of vSMR's filters and lands as an
    // unread message, so every app restart made the tag of a controller
    // we had never spoken to blink (SMRPlugin.cpp:162/:176 fall through
    // to :182). On a fresh install it would even go to the "SERVER"
    // placeholder.
    // QS round 4 (07.09.2026): captured so it can seed the new session's
    // quarantine below — a fresh session otherwise loses track of
    // whatever station this run crashed/was killed/lost power under, and
    // its already-queued late traffic would arrive to a session that's
    // never heard of it.
    let mut initial_ended_session: Option<String> = None;
    // QS round 8 (07.09.2026, #pdc-session-model, external QS Finding 3):
    // `stale.callsign` — the crashed run's ACTUAL callsign, not this
    // run's freshly-resolved `from` — is what makes the LOGOFF address
    // the same participant Hoppie's server has registered as holding the
    // session. A pilot who changed a callsign override, or switched to a
    // different active flight, between the crash and now would otherwise
    // have this LOGOFF silently address the wrong aircraft, leaving the
    // real stale session open server-side while we lost all track of it.
    if let Some(stale) = settings::open_session(&app) {
        let stale_logoff = hoppie_protocol::wire::HoppieRequest {
            logon: logon.clone(),
            from: stale.callsign.clone(),
            to: stale.station.clone(),
            // The previous session's MIN sequence died with it and this
            // expects no reply, so the number carries no meaning. Kept
            // clear of the new session's range (which starts at 1) so a
            // MIN-tracking controller client doesn't see a duplicate.
            packet: Some("/data2/9999//N/LOGOFF".to_string()),
            kind: hoppie_protocol::wire::PacketKind::Cpdlc,
        };
        // QS round 8 (external QS Finding 4): a protocol-level rejection
        // (`Ok(Error(..))` — e.g. the logon code Hoppie itself just
        // rejected `stale_logoff` under) used to log as if it were a
        // success, AND the marker was cleared unconditionally regardless
        // of whether the send actually reached Hoppie at all. On a
        // genuine transport failure (no network at this exact instant),
        // that discarded the ONE piece of state that would have let the
        // NEXT connect retry — the stale session then stayed open at
        // Hoppie indefinitely with nothing left to ever clean it up.
        // Only a confirmed-successful send now clears the marker; any
        // other outcome leaves it in place to retry.
        let failure = match http.send(&stale_logoff).await {
            Err(e) => Some(e.message),
            Ok(hoppie_protocol::wire::HoppieResponseLine::Error(reason)) => Some(reason),
            Ok(_) => None,
        };
        match &failure {
            None => {
                tracing::info!(
                    station = %stale.station,
                    callsign = %stale.callsign,
                    "hoppie: closed session left open by the previous run"
                );
                settings::clear_open_session(&app);
            }
            Some(reason) => {
                tracing::warn!(
                    error = %reason,
                    station = %stale.station,
                    callsign = %stale.callsign,
                    "hoppie: stale-session LOGOFF failed — leaving the marker in place to retry on the next connect"
                );
            }
        }
        // Quarantine the station locally either way — WE are not
        // continuing that session regardless of whether the network
        // send itself succeeded.
        initial_ended_session = Some(stale.station);
    }

    let mut new_session = HoppieSession::new(settings.station_id.clone());
    if let Some(stale) = &initial_ended_session {
        new_session.seed_ended(stale);
    }
    let session = Arc::new(StdMutex::new(new_session));
    let telex_log = Arc::new(StdMutex::new(Vec::new()));
    let min_meta = Arc::new(StdMutex::new(std::collections::HashMap::new()));
    let history_meta = Arc::new(StdMutex::new(std::collections::HashMap::new()));
    let last_error = Arc::new(StdMutex::new(None));
    let from_for_log = from.clone();
    let (stop_tx, stop_rx) = watch::channel(false);
    let poll_wake = Arc::new(tokio::sync::Notify::new());
    poller::spawn(
        app.clone(),
        Arc::clone(&http),
        Arc::clone(&session),
        Arc::clone(&telex_log),
        Arc::clone(&min_meta),
        Arc::clone(&history_meta),
        Arc::clone(&last_error),
        from.clone(),
        logon,
        settings.notify_os,
        stop_rx,
        Arc::clone(&poll_wake),
    );

    *guard = Some(HoppieHandle {
        stop_tx,
        http,
        session,
        telex_log,
        min_meta,
        history_meta,
        last_error,
        last_verify: Some(verify),
        from_callsign: from.clone(),
        poll_wake,
    });
    log_activity_handle_t(
        &app,
        ActivityLevel::Info, akt("activity.hoppie.rx_started", &[("cs", &from_for_log)]),
        format!("Hoppie: Empfang gestartet als {from_for_log}"),
        None,
    );
    Ok(build_status(&guard))
}

/// Send `LOGOFF` if a CPDLC session is open, so the facility stops
/// showing us as connected and stops queueing messages for us.
/// Best-effort: a failure must never block disconnecting.
///
/// QS round 9 (07.09.2026, #pdc-session-model, external QS follow-up):
/// no longer reports back whether it's "safe to forget the marker" —
/// `send_cpdlc_element` itself now clears it, gated on a confirmed
/// network success AND a generation re-check immediately before the
/// write (see that function's and `HoppieSession::persist_generation`'s
/// doc comments). Doing it there, in the ONE function every downlink
/// funnels through, closes it for every caller uniformly (including, in
/// principle, the generic composer command if it were ever pointed at
/// `DM_LOGOFF`) — duplicating the same gated-clear logic at each of this
/// function's own 3 call sites was exactly the shape of bug (a fix
/// applied at one call site, missed at another) this investigation kept
/// finding.
async fn logoff_if_logged_on(app: &AppHandle, handle: &HoppieHandle) {
    {
        let session = handle.session.lock().expect("hoppie session mutex");
        // Nothing to end AND nothing outstanding — stay quiet rather than
        // send an unsolicited LOGOFF a controller would see as an unread
        // message from an aircraft they never spoke to.
        if !session.is_logged_on() && !session.is_logon_pending() {
            return;
        }
    }
    let Ok(logon) = resolve_logon_code() else {
        return;
    };
    let Some(spec) = hoppie_protocol::elements::find("DM_LOGOFF") else {
        return;
    };
    if let Err(e) = send_cpdlc_element(&app, handle, logon, spec, Vec::new(), None, None).await {
        tracing::warn!(error = %e.message, "hoppie: LOGOFF failed");
    } else {
        tracing::info!("hoppie: LOGOFF sent");
    }
}

/// Thin wrapper kept for its name's sake at call sites (disconnect,
/// shutdown, station switch) — the persisted open-session marker is
/// "forgotten" as a side effect of [`logoff_if_logged_on`] itself now
/// (see that function's doc comment), not as a separate step here.
async fn logoff_and_forget(app: &AppHandle, handle: &HoppieHandle) {
    logoff_if_logged_on(app, handle).await;
}

/// Stop the poller (no-op if not running). Ends the CPDLC session first
/// — leaving it open means the controller still sees the aircraft as
/// connected and the network keeps queueing messages, which then all
/// arrive at once on the next start. Dropping the handle fires the stop
/// signal.
#[tauri::command]
pub async fn hoppie_disconnect(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<HoppieStatus, UiError> {
    let mut guard = state.hoppie.lock().await;
    let was_running = guard.is_some();
    if let Some(handle) = guard.as_ref() {
        logoff_and_forget(&app, handle).await;
    }
    *guard = None;
    // Logged so a "it stayed connected" report can be checked against
    // what actually happened, instead of guessed at.
    if was_running {
        log_activity_handle_t(&app, ActivityLevel::Info, akt("activity.hoppie.rx_stopped", &[]), "Hoppie: Empfang gestoppt", None);
    }
    Ok(build_status(&guard))
}

/// Shutdown hook: end the CPDLC session before the process goes away.
/// Called from the shutdown thread in `beenden.rs`, alongside the MQTT
/// publisher teardown.
pub async fn shutdown(app: &AppHandle, state: &AppState) {
    let mut guard = state.hoppie.lock().await;
    if guard.is_some() {
        tracing::info!("hoppie: shutting down, ending any CPDLC session");
    }
    if let Some(handle) = guard.as_ref() {
        logoff_and_forget(app, handle).await;
    }
    *guard = None;
}

#[tauri::command]
pub async fn hoppie_status(state: tauri::State<'_, AppState>) -> Result<HoppieStatus, UiError> {
    let guard = state.hoppie.lock().await;
    Ok(build_status(&guard))
}

/// Best-effort prefill context for the PDC request form, read directly
/// off `AppState::active_flight` (same direct-mutex-read pattern every
/// other subsystem uses — no pub/sub "flight changed" mechanism exists
/// or is warranted here). Without an active flight: the OFP last loaded in
/// the booking preview, if any (see `vorschau_kontext`); otherwise all
/// fields `None` and the frontend disables the form.
#[derive(Debug, Clone, Default, Serialize)]
pub struct FlightContext {
    pub callsign: Option<String>,
    pub aircraft_type: Option<String>,
    pub dep_icao: Option<String>,
    pub dest_icao: Option<String>,
}

fn flight_context(app: &AppHandle) -> FlightContext {
    use tauri::Manager;
    let state = app.state::<AppState>();
    let guard = state.active_flight.lock().expect("active flight mutex");
    match guard.as_ref() {
        Some(flight) => {
            vorschau_verwerfen();
            FlightContext {
            // The OFP's ATC callsign first: PaxStudio/SimBrief may plan a callsign other
            // than airline + flight number (personal DLH4TK, real-world EWG9KC), and that
            // is what the pilot files and flies under. Airline + flight number only when
            // the OFP has none (or no OFP is loaded).
            callsign: Some(crate::flight_atc_callsign(
                flight
                    .stats
                    .lock()
                    .expect("flight stats lock")
                    .planned_atc_callsign
                    .as_deref(),
                &flight.airline_icao,
                &flight.flight_number,
            )),
            aircraft_type: Some(flight.aircraft_icao.clone()),
            dep_icao: Some(flight.dpt_airport.clone()),
            dest_icao: Some(flight.arr_airport.clone()),
            }
        }
        // 3.0 (Feldbefund Thomas, Beta 2.1, 31.10.2026): Flug gebucht, OFP in
        // der Vorschau geladen, aber noch nicht gestartet — PDC zeigte kein
        // Callsign. Bis zum Start gilt der zuletzt in der Vorschau geladene
        // passende OFP.
        None => vorschau_kontext(VORSCHAU.lock().unwrap_or_else(|e| e.into_inner()).as_ref(), chrono::Utc::now()),
    }
}

/// Der zuletzt in der Buchungsvorschau (`bid_simbrief_preview`) geladene,
/// zur Buchung passende OFP. Gilt nur bis zum Flugstart (dann ist der echte
/// Flug die Quelle und die Vorschau wird verworfen), sonst haengt er in den
/// naechsten Flug hinein.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct VorschauFlug {
    pub(crate) callsign: String,
    pub(crate) dep: String,
    pub(crate) arr: String,
    pub(crate) muster: String,
    /// SELCAL aus dem OFP (`<aircraft><selcal>`), fuer die VATSIM-Vorbelegung.
    pub(crate) selcal: Option<String>,
    pub(crate) abgerufen: chrono::DateTime<chrono::Utc>,
}

static VORSCHAU: StdMutex<Option<VorschauFlug>> = StdMutex::new(None);

/// So lange gilt eine Vorschau ohne Flugstart.
const VORSCHAU_GILT_STUNDEN: i64 = 12;

pub(crate) fn vorschau_merken(callsign: String, dep: &str, arr: &str, muster: &str, selcal: Option<String>) {
    *VORSCHAU.lock().unwrap_or_else(|e| e.into_inner()) = Some(VorschauFlug {
        callsign,
        dep: dep.to_string(),
        arr: arr.to_string(),
        muster: muster.to_string(),
        selcal,
        abgerufen: chrono::Utc::now(),
    });
}

/// Laeuft ein Flug, gilt er und nicht die Vorschau. `save_active_flight`
/// ruft das bei jeder Sicherung des laufenden Flugs — so ist die Vorschau
/// nach JEDEM Flug weg, auch wenn PDC waehrend des Flugs nie offen war.
pub(crate) fn vorschau_verwerfen() {
    *VORSCHAU.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Die gueltige Vorschau jetzt (leer wenn keine oder zu alt). Die VATSIM-Seite
/// fuellt damit vor dem Flugstart Rufzeichen, Typ, Abflug und Ziel.
pub(crate) fn vorschau_jetzt() -> FlightContext {
    vorschau_kontext(VORSCHAU.lock().unwrap_or_else(|e| e.into_inner()).as_ref(), chrono::Utc::now())
}

/// SELCAL aus der gueltigen Vorschau (gleiche Frist wie `vorschau_jetzt`).
pub(crate) fn vorschau_selcal() -> Option<String> {
    vorschau_selcal_aus(VORSCHAU.lock().unwrap_or_else(|e| e.into_inner()).as_ref(), chrono::Utc::now())
}

pub(crate) fn vorschau_selcal_aus(vorschau: Option<&VorschauFlug>, jetzt: chrono::DateTime<chrono::Utc>) -> Option<String> {
    vorschau
        .filter(|v| jetzt - v.abgerufen < chrono::Duration::hours(VORSCHAU_GILT_STUNDEN))
        .and_then(|v| v.selcal.clone())
}

/// Rein (testbar): Kontext aus der Vorschau, leer wenn keine oder zu alt.
pub(crate) fn vorschau_kontext(
    vorschau: Option<&VorschauFlug>,
    jetzt: chrono::DateTime<chrono::Utc>,
) -> FlightContext {
    let feld = |s: &str| Some(s.trim().to_uppercase()).filter(|s| !s.is_empty());
    match vorschau {
        Some(v) if jetzt - v.abgerufen < chrono::Duration::hours(VORSCHAU_GILT_STUNDEN) => FlightContext {
            callsign: feld(&v.callsign),
            aircraft_type: feld(&v.muster),
            dep_icao: feld(&v.dep),
            dest_icao: feld(&v.arr),
        },
        _ => FlightContext::default(),
    }
}

#[tauri::command(async)]
pub fn hoppie_get_flight_context(app: AppHandle) -> FlightContext {
    // Die PDC-Ansicht fragt das im Takt ab: so wird ein Eintrag vom Vorflug
    // auch verworfen, wenn weder Hoppie noch VDGS gerade nach dem
    // Rufzeichen fragen, und die Ansicht zeigt danach den Stand des Flugs.
    let _ = resolve_callsign(&app);
    flight_context(&app)
}

/// PIREP des laufenden Flugs, `None` ohne Flug (oder solange noch keiner
/// vergeben ist).
fn aktive_pirep_id(app: &AppHandle) -> Option<String> {
    use tauri::Manager;
    let state = app.state::<AppState>();
    let guard = state.active_flight.lock().expect("active flight mutex");
    guard
        .as_ref()
        .map(|f| f.pirep_id.trim().to_string())
        .filter(|id| !id.is_empty())
}

fn normalisiertes_rufzeichen(raw: Option<&str>) -> Option<String> {
    raw.map(|c| c.trim().to_uppercase()).filter(|c| !c.is_empty())
}

/// Was mit dem selbst eingetragenen Rufzeichen geschieht.
#[derive(Debug, PartialEq)]
pub(crate) enum EigenesRufzeichen {
    /// Kein Eintrag — es gilt das Rufzeichen des Flugs.
    Keins,
    Gilt(String),
    /// Ohne Flug eingetragen, jetzt laeuft einer: an ihn binden, dann gilt es.
    BindenUndGilt { rufzeichen: String, pirep_id: String },
    /// Gehoert zu einem anderen Flug (oder ist ein Alteintrag ohne Bindung
    /// aus der Zeit, als es fuer immer galt): loeschen, das des Flugs gilt.
    Verwerfen,
}

/// Rein (testbar): Gilt der eigene Eintrag fuer diesen Flug?
pub(crate) fn eigenes_rufzeichen(
    eintrag: Option<&str>,
    bindung: Option<&settings::RufzeichenBindung>,
    aktiver_flug: Option<&str>,
) -> EigenesRufzeichen {
    let Some(rufzeichen) = normalisiertes_rufzeichen(eintrag) else {
        return EigenesRufzeichen::Keins;
    };
    let bindung = bindung.filter(|b| !b.verworfen && b.rufzeichen == rufzeichen);
    // Ohne Flug ueberlebt nur ein Eintrag, der fuer den naechsten Flug
    // gemacht wurde (Vorabeingabe, „Code testen“). Einer von einem frueheren
    // Flug oder ein Alteintrag ohne Bindung faellt sofort weg — sonst stand
    // BTI4TK zwischen den Fluegen weiter oben (Thomas' Screenshot).
    let Some(flug) = aktiver_flug else {
        return match bindung {
            Some(b) if b.pirep_id.is_none() => EigenesRufzeichen::Gilt(rufzeichen),
            _ => EigenesRufzeichen::Verwerfen,
        };
    };
    match bindung {
        Some(b) if b.pirep_id.as_deref() == Some(flug) => EigenesRufzeichen::Gilt(rufzeichen),
        Some(b) if b.pirep_id.is_none() => EigenesRufzeichen::BindenUndGilt {
            rufzeichen,
            pirep_id: flug.to_string(),
        },
        _ => EigenesRufzeichen::Verwerfen,
    }
}

/// The callsign every request goes out under: an explicit override
/// wins, otherwise the active flight's. Shared by connect and the
/// settings panel's verify button so they can never disagree — the
/// button used to receive the callsign FROM the UI, which passed an
/// empty string whenever no override was set and made "Test code" fail
/// with "no callsign" while a perfectly good one sat in the flight plan.
///
/// 3.0: Der eigene Eintrag gilt nur fuer den Flug, in dem er gemacht wurde
/// (siehe [`eigenes_rufzeichen`]). Auch VDGS fragt hierueber — deshalb sitzt
/// die Regel hier und nicht in der Oberflaeche.
pub(crate) fn resolve_callsign(app: &AppHandle) -> Option<String> {
    let flug = aktive_pirep_id(app);
    let des_flugs = || {
        flight_context(app)
            .callsign
            .map(|c| c.trim().to_uppercase())
            .filter(|c| !c.is_empty())
    };
    let entscheiden = || {
        let einstellungen = settings::read_settings(app);
        let bindung = settings::read_bindung(app);
        let e = eigenes_rufzeichen(einstellungen.callsign_override.as_deref(), bindung.as_ref(), flug.as_deref());
        (einstellungen, e)
    };
    // Erst ohne Sperre (der Normalfall schreibt nichts); muss geschrieben
    // werden, unter der Sperre frisch lesen und neu entscheiden.
    let (mut einstellungen, mut entscheidung) = entscheiden();
    let _sperre = matches!(
        entscheidung,
        EigenesRufzeichen::BindenUndGilt { .. } | EigenesRufzeichen::Verwerfen
    )
    .then(|| {
        let s = rufzeichen_sperre();
        (einstellungen, entscheidung) = entscheiden();
        s
    });
    match entscheidung {
        EigenesRufzeichen::Keins => des_flugs(),
        EigenesRufzeichen::Gilt(rufzeichen) => Some(rufzeichen),
        EigenesRufzeichen::BindenUndGilt { rufzeichen, pirep_id } => {
            settings::write_bindung(
                app,
                Some(&settings::RufzeichenBindung {
                    rufzeichen: rufzeichen.clone(),
                    pirep_id: Some(pirep_id),
                    verworfen: false,
                }),
            );
            Some(rufzeichen)
        }
        EigenesRufzeichen::Verwerfen => {
            let alt = normalisiertes_rufzeichen(einstellungen.callsign_override.take().as_deref()).unwrap_or_default();
            settings::write_settings(app, &einstellungen);
            settings::write_bindung(
                app,
                Some(&settings::RufzeichenBindung {
                    rufzeichen: alt.clone(),
                    pirep_id: None,
                    verworfen: true,
                }),
            );
            let neu = des_flugs();
            log_activity_handle_t(
                app,
                ActivityLevel::Info, akt("activity.hoppie.callsign_old", &[("alt", &alt.trim().to_uppercase()), ("neu", &neu.as_deref().unwrap_or("-"))]),
                format!(
                    "Hoppie: eigenes Rufzeichen {} gehörte zu einem früheren Flug — es gilt jetzt {}",
                    alt.trim().to_uppercase(),
                    neu.as_deref().unwrap_or("-")
                ),
                None,
            );
            neu
        }
    }
}

/// Load the stored logon code.
fn resolve_logon_code() -> Result<String, UiError> {
    match secrets::load_api_key(HOPPIE_LOGON_CODE_ACCOUNT)
        .map_err(|e| UiError::new("hoppie_secrets", e.to_string()))?
    {
        Some(code) => Ok(code),
        None => Err(UiError::new(
            "hoppie_no_logon_code",
            "Kein Hoppie-Logon-Code hinterlegt.",
        )),
    }
}

/// Where a downlink goes: to the sender of the message it answers when
/// it answers one, otherwise to the station the connection is pointed at.
///
/// Pure and separate because this single decision is what a cancelled
/// LROP clearance came down to on 19.08.2026 — an acknowledgement can be
/// perfectly formed, perfectly timed and still worthless if it is
/// addressed to the wrong desk, and nothing in the app could be used to
/// check afterwards where it had gone.
/// The MRN to put on the wire for a reply to uplink `mrn` (a thread MIN,
/// possibly wiring-internal): the uplink's recorded wire MIN, else `mrn`.
pub(crate) fn resolve_wire_mrn(meta: &MinMeta, mrn: Option<u32>) -> Option<u32> {
    mrn.map(|m| meta.get(&(true, m)).and_then(|x| x.wire_min).unwrap_or(m))
}

pub(crate) fn resolve_reply_station(meta: &MinMeta, mrn: Option<u32>, fallback: &str) -> String {
    mrn.and_then(|m| meta.get(&(true, m)))
        .map(|m| m.station.trim())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| fallback.to_string())
}

/// Resolve + send a downlink CPDLC element: allocate a MIN via the
/// thread state machine, encode it to the wire format, send it, stamp
/// its timestamp. Shared by every CPDLC-send command below so the
/// MIN-allocation / wire-send / timestamp sequence lives in exactly
/// one place.
/// `app` is only here so the sent message reaches the flight log — every
/// downlink funnels through this one function, so recording it here can't
/// be forgotten when a new sender is added.
async fn send_cpdlc_element(
    app: &AppHandle,
    handle: &HoppieHandle,
    logon: String,
    spec: &'static hoppie_protocol::elements::ElementSpec,
    values: Vec<String>,
    mrn: Option<u32>,
    // `Some(station)` ONLY for an explicitly-targeted `DM_REQUEST_LOGON`
    // (see `hoppie_send_logon_request`) — every other send resolves its
    // recipient the normal way (reply-to-sender via MRN, else the live
    // session's station). A logon request has no MRN to resolve from and
    // must go to the NAMED station even before any session exists for it.
    explicit_to: Option<String>,
) -> Result<u32, UiError> {
    // `Some(generation)` only for a successfully-sent `DM_LOGOFF` — the
    // `HoppieSession::persist_generation` at the moment `end_current` ran,
    // captured for the caller to re-validate immediately before clearing
    // the persisted open-session marker (see that field's doc comment and
    // QS round 9's follow-up to external QS Finding 5).
    let mut logoff_generation: Option<u64> = None;
    let resolved = hoppie_protocol::elements::resolve(spec, &values)
        .map_err(|e| UiError::new("hoppie_element_resolve", e.to_string()))?;
    let filled_text = resolved.filled_text.clone();
    // v1.6.12 (#pdc-station): an answer goes back to whoever SENT the
    // message being answered, not to whatever station the connection is
    // currently pointed at. Those are usually the same — but not when a
    // clearance arrives from a facility we never logged on to (a
    // delivery desk answering a PDC is exactly that case). The MRN is
    // what makes this decidable — it names the uplink, and the uplink's
    // sender is recorded per message.
    //
    // QS round 4 (07.09.2026): `to` and the actual thread mutation used
    // to be resolved under TWO SEPARATE, sequentially acquired locks —
    // `min_meta` released before `thread` was even taken, and the
    // station-name fallback read from a THIRD lock before either. A
    // concurrent poller-task update landing in one of those gaps (a
    // handover repointing the session, or station B reusing this exact
    // MIN) could resolve `to` from state that was already stale by the
    // time `record_sent` ran. QS round 5 (07.09.2026, #pdc-session-model)
    // Finding 5: even after round 4's fix, the station-name fallback
    // itself was STILL read outside the lock. `session` is now locked
    // ONCE and held for the fallback read, the `min_meta` read, AND the
    // `record_sent` call — nothing can interleave a mutation into any of
    // that. Same lock ORDER (`session` before `min_meta`) the receive-side
    // poller.rs code holds (see `process_poll_payload`'s doc comment
    // there for why that matters for deadlock-freedom too).
    let (to, message, min, wire_mrn) = {
        let mut session = handle.session.lock().expect("hoppie session mutex");
        // v0.19.x FIX: a handover supersedes any uplink the pilot hadn't
        // answered yet (see `HoppieSession::end_current`). Without this
        // check a late WILCO/UNABLE would still go out — addressed to
        // whatever station is current by send time — silently misdirecting
        // a reply the old controller will never see and the new one can't
        // make sense of (its MRN references a MIN from a numbering space
        // that isn't theirs). Block it here, in the one function every
        // downlink funnels through, rather than relying solely on the UI
        // disabling the button.
        if let Some(m) = mrn {
            if session.thread.is_superseded_uplink(m) {
                return Err(UiError::new(
                    "hoppie_superseded_uplink",
                    "Diese Anweisung ist nicht mehr gültig — die Stelle hat vor deiner Antwort übergeben.",
                ));
            }
        }
        let (to, wire_mrn) = {
            let meta = handle.min_meta.lock().expect("hoppie min_meta mutex");
            let to = match &explicit_to {
                Some(t) => t.clone(),
                None => resolve_reply_station(&meta, mrn, &session.addressee()),
            };
            (to, resolve_wire_mrn(&meta, mrn))
        };
        let parsed = hoppie_protocol::elements::ParsedElement::Recognized(resolved);
        // A logon goes through `record_logon_request`, which ends the old
        // session BEFORE recording the new request — see its doc comment
        // (external review 28.09.2026, P1).
        let message = if spec.id == "DM_REQUEST_LOGON" {
            session.record_logon_request(&to, spec.response, mrn, filled_text, parsed)
        } else {
            session.thread.record_sent(spec.response, mrn, filled_text, parsed).0
        };
        let min = message.min;
        // v1.7.21 (#pdc-session-model) — closes QS round 5's Finding 3:
        // the session-level bookkeeping (quarantine the old station /
        // start tracking the new pending one) now happens HERE, in the
        // exact same lock hold as the thread mutation that just ran —
        // not after a network round trip that might fail, leave, or
        // never return. See `session.rs`'s `end_current`/`begin_logon`
        // doc comments.
        if spec.id == "DM_LOGOFF" {
            logoff_generation = Some(session.end_current());
        }
        (to, message, min, wire_mrn)
    };
    handle
        .min_meta
        .lock()
        .expect("hoppie min_meta mutex")
        .insert(
            (false, min),
            MsgMeta {
                at: chrono::Utc::now(),
                station: to.clone(),
                wire_min: None,
            },
        );

    // The thread may hold the answered uplink under a wiring-internal MIN
    // (MIN collision between two live stations) — the wire needs the MIN
    // the station itself sent.
    let packet = {
        let mut on_wire = message.clone();
        on_wire.mrn = wire_mrn;
        hoppie_protocol::cpdlc::encode(&on_wire)
    };
    let wire_req = hoppie_protocol::wire::HoppieRequest {
        logon,
        from: handle.from_callsign.clone(),
        to,
        kind: hoppie_protocol::wire::PacketKind::Cpdlc,
        packet: Some(packet),
    };
    // v1.6.12 (#pdc-station): the thread was mutated BEFORE the send, so
    // a send that never left the machine still closed the uplink it was
    // answering — the card then read "WILCO gesendet 08:44:28z" and the
    // reply row (which is where the error message is rendered) vanished
    // with the next 15s refresh. A failed acknowledgement looked exactly
    // like a delivered one, which is the one thing a datalink log must
    // never do. Undo the record on every failure path so the instruction
    // stays open and visibly unanswered.
    // An unparseable response body counts as a failure here too. It
    // COULD mean the message went through and Hoppie answered oddly — but
    // between "the pilot re-sends a WILCO ATC already has" (harmless, the
    // controller side matches on substrings and tolerates a repeat) and
    // "the pilot believes a clearance is acknowledged when it isn't"
    // (what cost the LROP clearance), the choice is not close.
    let outcome = handle.http.send(&wire_req).await;
    let rejected = match &outcome {
        Ok(hoppie_protocol::wire::HoppieResponseLine::Error(reason)) => Some(reason.clone()),
        _ => None,
    };
    if outcome.is_err() || rejected.is_some() {
        {
            let mut session = handle.session.lock().expect("hoppie session mutex");
            session.thread.rollback_sent(min);
            // A REQUEST LOGON that never sent was never a real attempt —
            // mirrors `CpdlcThread::rollback_sent` undoing its own
            // `logon_request_min` for the identical reason, keeping the
            // two in lockstep. `DM_LOGOFF` is the deliberate opposite:
            // matching `rollback_sent`'s own "logged_on after a LOGOFF is
            // NOT undone" choice, the quarantine from `end_current` above
            // stands even if the packet never left — claiming a session
            // we may not have is the worse error either way.
            if spec.id == "DM_REQUEST_LOGON" {
                // MIN-correlated (QS round 6, #pdc-session-model) — a
                // newer, still-live attempt (from a concurrent manual
                // logon request or automatic handover on the poller
                // task) that superseded this one while this HTTP send
                // was in flight must not be cancelled by this failure.
                session.cancel_pending(min);
            }
        }
        handle
            .min_meta
            .lock()
            .expect("hoppie min_meta mutex")
            .remove(&(false, min));
        // QS 19.08.2026: the whole reason the LROP question could not be
        // answered afterwards is that no line anywhere recorded WHERE a
        // reply went or WHETHER it left. The app keeps seven days of
        // rotating log files — from now on this is in them.
        tracing::warn!(
            to = %wire_req.to,
            min,
            mrn = ?wire_mrn,
            element = %spec.id,
            reason = %rejected.clone().unwrap_or_else(|| "Netzwerkfehler".to_string()),
            "hoppie: CPDLC-Downlink NICHT gesendet — Buchung zurückgenommen"
        );
    } else {
        tracing::info!(
            to = %wire_req.to,
            min,
            mrn = ?wire_mrn,
            element = %spec.id,
            "hoppie: CPDLC-Downlink gesendet"
        );
    }
    outcome?;
    if let Some(reason) = rejected {
        return Err(UiError::new("hoppie_cpdlc_rejected", reason));
    }
    // Only after the network accepted it — a rejected send never reached
    // ATC and would read as a message the controller ignored.
    crate::record_datalink(
        app,
        "downlink",
        "cpdlc",
        Some(wire_req.to.clone()),
        Some(min),
        wire_mrn,
        Some(spec.response.code().to_string()),
        message.element_text.clone(),
    );
    // QS round 9 (07.09.2026, #pdc-session-model, external QS follow-up
    // to Findings 4/5): clearing the persisted open-session marker for a
    // confirmed-successful LOGOFF happens HERE — the ONE function every
    // downlink funnels through, regardless of which command sent it (the
    // dedicated `hoppie_send_logoff`, `logoff_and_forget`'s automatic
    // paths, or, in principle, the generic composer command
    // `hoppie_send_cpdlc_element` if it were ever pointed at
    // `DM_LOGOFF` — it accepts any downlink element id, and nothing
    // stops it from being this one) — rather than duplicated per caller,
    // which is exactly the shape of bug (a fix applied at one call site,
    // missed at another) that kept recurring across this investigation.
    // Gated on the generation captured when `end_current` ran, re-checked
    // NOW, immediately before the write: a concurrent event on another
    // thread since then (a fresh logon, a different logoff) makes this
    // clear stale, and that newer event's own persistence call is
    // authoritative instead — see `HoppieSession::persist_generation`'s
    // doc comment for the full reasoning ("no `.await` in between" does
    // NOT establish mutual exclusion on this app's multi-threaded
    // runtime).
    //
    // QS round 10 (07.09.2026, #pdc-session-model, external QS Finding
    // 3): the lock guard is held THROUGH the write — reading the
    // generation via a temporary guard that dropped BEFORE
    // `clear_open_session` (the first version) reopened the exact race
    // this check exists to close, since the file write itself then ran
    // fully unlocked again. Nothing else touching `handle.session` can
    // interleave its own check-and-write while this one is in progress.
    if let Some(generation) = logoff_generation {
        let session_guard = handle.session.lock().expect("hoppie session mutex");
        if session_guard.persist_generation() == generation {
            settings::clear_open_session(app);
        } else {
            tracing::debug!("hoppie: skipped clearing an already-superseded open-session marker");
        }
    }
    // The answer (to a logon, a request) can now come — let the poller
    // switch to its fast cadence right away.
    handle.poll_wake.notify_one();
    Ok(min)
}

/// Send the (Hoppie-specific, no GOLD equivalent — see the module's
/// logon-code-validation docs) `REQUEST LOGON` downlink that starts the
/// CPDLC handshake. [`HoppieStatus::logged_on`] flips once the uplink
/// `LOGON ACCEPTED`/`UNABLE` reply arrives (next poll).
///
/// A CPDLC logon always names the ATC facility it targets, so `station`
/// re-points the connection before the request goes out and every later
/// message follows it — that's how a pilot hands over from one centre
/// to the next without reconnecting. It's also persisted, so the next
/// session starts on the same facility.
#[tauri::command]
pub async fn hoppie_send_logon_request(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    station: Option<String>,
    // v1.9.5: `true` = send even though the pre-check said "not
    // registered". The panel sets it on the pilot's SECOND click after that
    // warning — Hoppie's ping reply format is undocumented, and a wrong
    // reading must never lock a pilot out of logging on.
    force: Option<bool>,
) -> Result<HoppieStatus, UiError> {
    // An explicitly blank station is a typing error — say so at once
    // instead of pinging some other station first (external review P3).
    if station.as_deref().is_some_and(|s| s.trim().is_empty()) {
        return Err(UiError::new(
            "hoppie_no_station",
            "Keine ATC-Station angegeben — z. B. EDDF oder EDGG.",
        ));
    }
    // v1.9.5 (#hoppie-logon-precheck): ask whether the target is even
    // registered BEFORE anything else — in particular before logging off
    // the station we are on, so a typo can no longer cost the pilot a
    // working session. The lock is NOT held across the ping (up to 15 s):
    // it would stall every other command, including a WILCO.
    //
    // External QS (Codex, 28.09.2026) P1: because the lock is released,
    // the world can move meanwhile — the poller hands over, another
    // client logs on, the connection is dropped and re-made. The state
    // is fingerprinted before the ping and compared after re-locking; a
    // changed state aborts instead of acting on a situation the pilot
    // never saw (e.g. logging off the station a handover just reached).
    let fingerprint_before = {
        let (http, from_callsign, target, fingerprint) = {
            let guard = state.hoppie.lock().await;
            let handle = guard.as_ref().ok_or_else(|| {
                UiError::new(
                    "hoppie_not_connected",
                    "Nicht mit Hoppie ACARS verbunden — zuerst verbinden.",
                )
            })?;
            let target = match station.as_deref().map(|r| r.trim().to_uppercase()) {
                Some(t) if !t.is_empty() => t,
                _ => handle.session.lock().expect("hoppie session mutex").addressee(),
            };
            (
                Arc::clone(&handle.http),
                handle.from_callsign.clone(),
                target,
                session_fingerprint(handle),
            )
        };
        if force != Some(true) && !target.is_empty() && target != settings::DEFAULT_STATION_ID {
            let logon = resolve_logon_code()?;
            let status = ping_station(&http, logon, from_callsign, target).await;
            if let Some(reason) = &status.reason {
                tracing::warn!(station = %status.station, reason = %reason, "hoppie: pre-logon check failed — sending the logon anyway");
            }
            logon_precheck(&status)?;
        }
        fingerprint
    };

    let guard = state.hoppie.lock().await;
    let handle = guard.as_ref().ok_or_else(|| {
        UiError::new(
            "hoppie_not_connected",
            "Nicht mit Hoppie ACARS verbunden — zuerst verbinden.",
        )
    })?;
    unchanged_during_precheck(&fingerprint_before, &session_fingerprint(handle))?;

    let explicit_to = if let Some(raw) = station {
        let trimmed = raw.trim().to_uppercase();
        if trimmed.is_empty() {
            return Err(UiError::new(
                "hoppie_no_station",
                "Keine ATC-Station angegeben — z. B. EDDF oder EDGG.",
            ));
        }
        // Manually switching facilities is a handover the network didn't
        // announce. Log off the old one FIRST if this is actually a
        // switch (not a re-request to a station we're already
        // pending/logged on to), otherwise it keeps the aircraft on its
        // list and keeps queueing messages for us while the new centre
        // also thinks it's responsible. (An automatic HANDOVER is
        // different — there the old centre initiated it and has already
        // let go; see poller.rs.)
        //
        // v1.7.21 (#pdc-session-model): the old, separate
        // `ended_sessions.insert(previous)` call here is gone —
        // `logoff_and_forget` -> `send_cpdlc_element`'s `DM_LOGOFF`
        // branch now quarantines whatever station was actually
        // live/pending, atomically with ending it (see that function's
        // doc comment). This is MORE correct than the old unconditional
        // insert, not just simpler: a `previous` that was never actually
        // attempted (just the pilot's configured default, untouched this
        // connection) no longer gets wrongly quarantined either.
        let previous = handle
            .session
            .lock()
            .expect("hoppie session mutex")
            .live_station();
        if previous.as_deref() != Some(trimmed.as_str()) {
            logoff_and_forget(&app, handle).await;
        }
        let mut settings = settings::read_settings(&app);
        settings.station_id = trimmed.clone();
        settings::write_settings(&app, &settings);
        Some(trimmed)
    } else {
        None
    };

    let logon = resolve_logon_code()?;
    let spec = hoppie_protocol::elements::find("DM_REQUEST_LOGON").expect("built-in element");
    send_cpdlc_element(&app, handle, logon, spec, Vec::new(), None, explicit_to).await?;
    Ok(build_status(&guard))
}

/// Tokens that make a controller's client read an inbound telex as a
/// NEW clearance request instead of what it is. vSMR tests this branch
/// before the acknowledgement branch (SMRPlugin.cpp:162 vs :176), so a
/// reply containing any of them re-flashes the controller's request
/// queue. Enforced here, in the command, rather than in one UI
/// component — every send path has to inherit it.
const REQUEST_TOKENS: &[&str] = &["CLR", "REQ", "PDC", "PREDEP"];

/// Hoppie's encoding rules say uppercase only, and vSMR matches
/// acknowledgements case-SENSITIVELY (`std::string::find("WILCO")`), so a
/// lowercase reply is simply invisible to the controller.
fn normalize_outbound(text: &str) -> Result<String, UiError> {
    let upper = text.trim().to_uppercase();
    if upper.is_empty() {
        return Err(UiError::new("hoppie_empty_text", "Nachricht ist leer."));
    }
    Ok(upper)
}

/// Reject an acknowledgement that would be misread as a fresh request.
fn reject_request_tokens(text: &str) -> Result<(), UiError> {
    let hits: Vec<&str> = REQUEST_TOKENS
        .iter()
        .copied()
        .filter(|tok| text.contains(tok))
        .collect();
    if hits.is_empty() {
        return Ok(());
    }
    Err(UiError::new(
        "hoppie_request_token",
        format!(
            "Enthält {} — ATC würde das als neue Freigabeanfrage lesen.",
            hits.join(", ")
        ),
    ))
}

/// End the CPDLC session with the current facility on the pilot's
/// command, without dropping the ACARS link. This is the counterpart to
/// [`hoppie_send_logon_request`]: after logging off, no facility is
/// responsible for the aircraft until the pilot logs on to the next one.
#[tauri::command]
pub async fn hoppie_send_logoff(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<HoppieStatus, UiError> {
    let guard = state.hoppie.lock().await;
    let handle = guard.as_ref().ok_or_else(|| {
        UiError::new(
            "hoppie_not_connected",
            "Nicht mit Hoppie ACARS verbunden — zuerst verbinden.",
        )
    })?;
    // Also allowed while a logon is merely OUTSTANDING: a station that
    // never answers would otherwise trap the pilot — the button was
    // gated on `logged_on`, so the only way out was dropping the whole
    // ACARS link.
    {
        let session = handle.session.lock().expect("hoppie session mutex");
        if !session.is_logged_on() && !session.is_logon_pending() {
            return Err(UiError::new(
                "hoppie_not_logged_on",
                "Bei keiner Station angemeldet.",
            ));
        }
    }
    let logon = resolve_logon_code()?;
    let spec = hoppie_protocol::elements::find("DM_LOGOFF").expect("built-in element");
    send_cpdlc_element(&app, handle, logon, spec, Vec::new(), None, None).await?;
    // v1.7.20 (#pdc-cpdlc-session-end): this command used to stop here
    // without clearing the persisted open-session marker at all, so the
    // NEXT connect fired a redundant synthetic LOGOFF at a station the
    // pilot had already cleanly left. Field-confirmed 06.09.2026:
    // `hoppie_session.json` still named LRBB after a clean manual logoff
    // and a normal app shutdown.
    //
    // v1.7.21 (#pdc-session-model): the manual `next_data_authority`
    // clear and `ended_sessions` insert that used to live here are gone —
    // `send_cpdlc_element`'s `DM_LOGOFF` branch already did both,
    // atomically, in the same lock hold as the thread mutation itself
    // (closes QS round 5's Finding 3, the unprotected I/O window between
    // the two).
    //
    // QS round 9 (external QS follow-up): the marker-clearing call that
    // used to live here too is gone as well — `send_cpdlc_element` now
    // clears it itself, gated on confirmed network success AND a
    // generation re-check immediately before the write. Doing it there
    // instead of duplicating it at every caller (this command,
    // `logoff_and_forget`'s three call sites, and in principle the
    // generic composer command) is what actually closes the marker/
    // session race, not just moves it — an UNGATED clear call here,
    // right after `send_cpdlc_element` already succeeded, could itself
    // race a concurrent event that ran in the meantime.
    Ok(build_status(&guard))
}

/// Send a plain telex — the acknowledgment path for traffic that has no
/// MIN/MRN threading, i.e. PDC replies. CPDLC's structured WILCO/ROGER
/// elements don't apply to telex, so a readback goes back the same way
/// it arrived.
#[tauri::command]
pub async fn hoppie_send_telex(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    text: String,
    recipient: Option<String>,
) -> Result<(), UiError> {
    let trimmed = normalize_outbound(&text)?;
    reject_request_tokens(&trimmed)?;
    let guard = state.hoppie.lock().await;
    let handle = guard.as_ref().ok_or_else(|| {
        UiError::new(
            "hoppie_not_connected",
            "Nicht mit Hoppie ACARS verbunden — zuerst verbinden.",
        )
    })?;
    let logon = resolve_logon_code()?;
    let to = match recipient {
        Some(r) if !r.trim().is_empty() => r.trim().to_uppercase(),
        _ => handle
            .session
            .lock()
            .expect("hoppie session mutex")
            .addressee(),
    };
    let wire_req = hoppie_protocol::wire::HoppieRequest {
        logon,
        from: handle.from_callsign.clone(),
        to,
        kind: hoppie_protocol::wire::PacketKind::Telex,
        packet: Some(trimmed.to_string()),
    };
    if let hoppie_protocol::wire::HoppieResponseLine::Error(reason) =
        handle.http.send(&wire_req).await?
    {
        tracing::warn!(to = %wire_req.to, reason = %reason, "hoppie: Telex abgelehnt");
        return Err(UiError::new("hoppie_telex_rejected", reason));
    }
    tracing::info!(to = %wire_req.to, text = %trimmed, "hoppie: Telex gesendet");
    crate::record_datalink(
        &app,
        "downlink",
        "telex",
        Some(wire_req.to.clone()),
        None,
        None,
        None,
        trimmed.to_string(),
    );
    handle
        .telex_log
        .lock()
        .expect("hoppie telex_log mutex")
        .push(TelexEntry {
            direction: "sent",
            text: trimmed.to_string(),
            at: chrono::Utc::now(),
            station: wire_req.to.clone(),
            from_cpdlc_channel: false,
            superseded: false,
        });
    Ok(())
}

/// Send arbitrary free text as a CPDLC downlink (GOLD element `DM67`,
/// "\[freetext\]", response `N`) — the escape hatch for anything the
/// structured composer doesn't cover, or a quick reply that doesn't
/// warrant picking a specific element.
#[tauri::command]
pub async fn hoppie_send_free_text(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    text: String,
    mrn: Option<u32>,
) -> Result<u32, UiError> {
    let trimmed = normalize_outbound(&text)?;
    // Guard only when this free text ANSWERS an uplink: an unsolicited
    // free-text message may legitimately say "REQUEST VECTORS", but a
    // reply containing a request token is read by the controller's
    // client as a brand-new clearance request.
    if mrn.is_some() {
        reject_request_tokens(&trimmed)?;
    }
    // A sanity bound, not a transport limit — we POST, so the old URL
    // ceiling no longer applies. EasyCPDLC caps its multiline box at
    // 255; matching that keeps us within what controller clients and
    // their displays actually handle.
    const MAX_FREE_TEXT: usize = 255;
    if trimmed.len() > MAX_FREE_TEXT {
        return Err(UiError::new(
            "hoppie_text_too_long",
            format!(
                "Nachricht ist {} Zeichen lang — höchstens {MAX_FREE_TEXT} sind zulässig.",
                trimmed.len()
            ),
        ));
    }
    let guard = state.hoppie.lock().await;
    let handle = guard.as_ref().ok_or_else(|| {
        UiError::new(
            "hoppie_not_connected",
            "Nicht mit Hoppie ACARS verbunden — zuerst verbinden.",
        )
    })?;
    let logon = resolve_logon_code()?;
    let spec = hoppie_protocol::elements::find("DM67").expect("GOLD free-text element");
    send_cpdlc_element(&app, handle, logon, spec, vec![trimmed], mrn, None).await
}

/// Send a structured downlink element by GOLD id (e.g. `"UM74"`
/// wouldn't apply here since only downlink `DM*`/Hoppie-specific ids
/// are sendable by a pilot — an uplink id is rejected). `values` fill
/// the element's placeholders in order; `mrn` threads a reply to a
/// specific received uplink (e.g. the WILCO/UNABLE response buttons).
#[tauri::command]
pub async fn hoppie_send_cpdlc_element(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    element_id: String,
    values: Vec<String>,
    mrn: Option<u32>,
) -> Result<u32, UiError> {
    let spec = hoppie_protocol::elements::find(&element_id).ok_or_else(|| {
        UiError::new(
            "hoppie_unknown_element",
            format!("Unbekanntes CPDLC-Element: {element_id}"),
        )
    })?;
    if spec.direction != hoppie_protocol::elements::Direction::Downlink {
        return Err(UiError::new(
            "hoppie_not_downlink_element",
            format!("{element_id} ist kein Downlink-Element (kann nicht gesendet werden)."),
        ));
    }
    let guard = state.hoppie.lock().await;
    let handle = guard.as_ref().ok_or_else(|| {
        UiError::new(
            "hoppie_not_connected",
            "Nicht mit Hoppie ACARS verbunden — zuerst verbinden.",
        )
    })?;
    let logon = resolve_logon_code()?;
    // Normalize in the COMMAND, not just the composer: any other caller
    // (a future quick action, the LAN bridge) would otherwise be able to
    // put lowercase on the wire, where the controller can't match it.
    // Only normalization here — NOT the request-token guard. These are
    // placeholder values, and the elements themselves are legitimately
    // named "REQUEST DIRECT TO ..."; refusing those would break the
    // composer's whole purpose. The guard exists for ACKNOWLEDGEMENTS,
    // which must not read as a fresh request.
    let values = values
        .iter()
        .map(|v| normalize_outbound(v))
        .collect::<Result<Vec<_>, _>>()?;
    send_cpdlc_element(&app, handle, logon, spec, values, mrn, None).await
}

/// One row of the GOLD downlink catalog, for the composer's element
/// picker. Uplink elements are never listed — a pilot only ever
/// *sends* downlink elements.
#[derive(Debug, Clone, Serialize)]
pub struct ElementSpecDto {
    pub id: String,
    pub template: String,
    pub placeholders: Vec<String>,
    pub response: String,
}

#[tauri::command]
pub fn hoppie_list_elements() -> Vec<ElementSpecDto> {
    hoppie_protocol::elements::dm_table()
        .map(|s| ElementSpecDto {
            id: s.id.to_string(),
            template: s.template.to_string(),
            placeholders: s.placeholders.iter().map(|p| format!("{p:?}")).collect(),
            response: s.response.code().to_string(),
        })
        .collect()
}

/// PDC request form fields, per the EasyCPDLC-verified format (see
/// `hoppie-protocol::pdc`'s docs).
#[derive(Debug, Clone, serde::Deserialize)]
pub struct PdcRequestArgs {
    pub recipient: String,
    pub aircraft_type: String,
    pub dep_icao: String,
    pub dest_icao: String,
    pub stand: String,
    pub atis_letter: String,
    /// v1.9.5 (#hoppie-pdc-freetext): optional remark; absent from older
    /// callers (the LAN bridge, tests), hence the default.
    #[serde(default)]
    pub free_text: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PdcSendResult {
    pub sent_text: String,
    pub sent_at: String,
}

/// Send a PDC request as a plain Hoppie `telex` (no dedicated PDC wire
/// type exists — see `hoppie-protocol::pdc`'s docs). Requires an active
/// connection ([`hoppie_connect`] already verified the logon code and
/// resolved a callsign, both reused here).
#[tauri::command]
pub async fn hoppie_send_pdc_request(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    request: PdcRequestArgs,
) -> Result<PdcSendResult, UiError> {
    let guard = state.hoppie.lock().await;
    let handle = guard.as_ref().ok_or_else(|| {
        UiError::new(
            "hoppie_not_connected",
            "Nicht mit Hoppie ACARS verbunden — zuerst in den Einstellungen verbinden.",
        )
    })?;

    let logon = match secrets::load_api_key(HOPPIE_LOGON_CODE_ACCOUNT)
        .map_err(|e| UiError::new("hoppie_secrets", e.to_string()))?
    {
        Some(code) => code,
        None => {
            return Err(UiError::new(
                "hoppie_no_logon_code",
                "Kein Hoppie-Logon-Code hinterlegt.",
            ))
        }
    };

    // The callsign is NOT a form field. It comes from the one place it
    // can come from: the ACARS callsign this connection was opened with.
    // A second, separately-typed callsign meant PDC went out under a
    // different identity than CPDLC, and a controller looking the
    // aircraft up by the other one simply never found it.
    let pdc_request = hoppie_protocol::pdc::PdcRequest {
        recipient: request.recipient.trim().to_uppercase(),
        callsign: handle.from_callsign.clone(),
        aircraft_type: request.aircraft_type.trim().to_uppercase(),
        dep_icao: request.dep_icao.trim().to_uppercase(),
        dest_icao: request.dest_icao.trim().to_uppercase(),
        stand: request.stand.trim().to_uppercase(),
        atis_letter: request.atis_letter.trim().to_uppercase(),
        free_text: hoppie_protocol::pdc::sanitize_free_text(&request.free_text),
    };
    let text = hoppie_protocol::pdc::format_pdc_request(&pdc_request);
    // v1.7.28 (#pdc-clearance-without-logon): the answer comes back on the
    // CPDLC channel without any logon — mark the invitation BEFORE sending
    // (see `HoppieSession::note_pdc_request` for why not after).
    let requested_at = chrono::Utc::now();
    let replaced_invitation = handle
        .session
        .lock()
        .expect("hoppie session mutex")
        .note_pdc_request(&pdc_request.recipient, requested_at);

    let wire_req = hoppie_protocol::wire::HoppieRequest {
        logon,
        from: handle.from_callsign.clone(),
        to: pdc_request.recipient.clone(),
        kind: hoppie_protocol::wire::PacketKind::Telex,
        packet: Some(text.clone()),
    };
    let sent = handle.http.send(&wire_req).await;
    // v1.9.5 (#hoppie-pdc-fast-poll): wake the poller whatever the outcome
    // — after a transport error the request may still have reached Hoppie
    // (EDDM 15.09.), and its clearance is then expected just the same.
    handle.poll_wake.notify_one();
    if let hoppie_protocol::wire::HoppieResponseLine::Error(reason) = sent? {
        tracing::warn!(to = %wire_req.to, reason = %reason, "hoppie: PDC-Anfrage abgelehnt");
        handle
            .session
            .lock()
            .expect("hoppie session mutex")
            .forget_pdc_request(&pdc_request.recipient, requested_at, replaced_invitation);
        return Err(UiError::new("hoppie_pdc_rejected", reason));
    }
    tracing::info!(to = %wire_req.to, "hoppie: PDC-Anfrage gesendet");

    crate::record_datalink(
        &app,
        "downlink",
        "pdc",
        Some(pdc_request.recipient.clone()),
        None,
        None,
        None,
        text.clone(),
    );

    let now = chrono::Utc::now();
    handle
        .telex_log
        .lock()
        .expect("hoppie telex_log mutex")
        .push(TelexEntry {
            direction: "sent",
            text: text.clone(),
            at: now,
            station: pdc_request.recipient.clone(),
            from_cpdlc_channel: false,
            superseded: false,
        });

    Ok(PdcSendResult {
        sent_text: text,
        sent_at: now.to_rfc3339(),
    })
}

/// One entry in the message history the CPDLC tab renders — a merge of
/// plain telex/PDC traffic (`kind: "telex"`) and MIN/MRN-threaded CPDLC
/// messages (`kind: "cpdlc"`), sorted chronologically. The `min`/`mrn`/
/// `response`/`element_id`/`closed`/`superseded` fields are only ever
/// populated for `"cpdlc"` entries — the frontend uses `response` to
/// decide which (if any) reply buttons to show, `closed` to grey out an
/// entry that already got one, and `superseded` to grey out (and refuse
/// reply buttons for) an uplink orphaned by a handover before the pilot
/// answered it — see `CpdlcThread::mark_logged_off`.
#[derive(Debug, Clone, Serialize)]
pub struct ThreadEntryDto {
    pub kind: &'static str,
    pub direction: &'static str,
    pub text: String,
    pub at: String,
    pub min: Option<u32>,
    pub mrn: Option<u32>,
    pub response: Option<String>,
    pub element_id: Option<String>,
    pub closed: Option<bool>,
    /// Already deferred with STANDBY — the UI hides the STANDBY key so
    /// the same instruction can't be pushed back repeatedly.
    pub deferred: Option<bool>,
    /// This uplink was still open when a handover happened — the
    /// controller who sent it is no longer talking to the aircraft.
    /// The UI must grey it out and hide/disable its reply buttons; the
    /// backend also refuses to send a reply for it (see
    /// `send_cpdlc_element`) as defense-in-depth.
    pub superseded: Option<bool>,
    /// The station on the wire: who sent an uplink, who we addressed a
    /// downlink to. v1.6.12 (#pdc-station) — the UI used to label every
    /// entry with the station currently configured in the composer,
    /// which is a different question and, after a handover or a PDC
    /// answered by another desk, a different answer.
    pub station: Option<String>,
}

#[tauri::command]
pub async fn hoppie_get_thread(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<ThreadEntryDto>, UiError> {
    let guard = state.hoppie.lock().await;
    let Some(handle) = guard.as_ref() else {
        return Ok(Vec::new());
    };

    Ok(thread_entries(
        &handle.telex_log,
        &handle.session,
        &handle.min_meta,
        &handle.history_meta,
    ))
}

/// The message list exactly as the CPDLC tab receives it — telex and
/// CPDLC merged, sorted by time. v1.9.5 (#hoppie-replay): a function of
/// its own so the replay tests assert what the pilot actually sees.
pub(crate) fn thread_entries(
    telex_log: &StdMutex<Vec<TelexEntry>>,
    session: &StdMutex<HoppieSession>,
    min_meta: &StdMutex<MinMeta>,
    history_meta: &StdMutex<HistoryMeta>,
) -> Vec<ThreadEntryDto> {
    let mut entries = Vec::new();
    {
        let log = telex_log.lock().expect("hoppie telex_log mutex");
        entries.extend(log.iter().map(|e| ThreadEntryDto {
            kind: if e.from_cpdlc_channel {
                "cpdlc"
            } else {
                "telex"
            },
            direction: e.direction,
            text: e.text.clone(),
            at: e.at.to_rfc3339(),
            min: None,
            mrn: None,
            response: None,
            element_id: None,
            closed: None,
            deferred: None,
            // QS round 3 (07.09.2026, #pdc-cpdlc-session-end): was
            // hardcoded `None` — `TelexEntry` only just grew a real
            // `superseded` flag, used exclusively by the stale-uplink-
            // from-an-abandoned-station entries `poller.rs` routes here
            // (see `TelexEntry::superseded`'s doc comment). Every other
            // telex/undecodable-packet entry still reports `false`.
            superseded: Some(e.superseded),
            station: Some(e.station.clone()),
        }));
    }
    {
        let session = session.lock().expect("hoppie session mutex");
        let thread = &session.thread;
        let meta_by_min = min_meta.lock().expect("hoppie min_meta mutex");
        let history_meta = history_meta.lock().expect("hoppie history_meta mutex");
        entries.extend(thread.history().iter().enumerate().map(|(idx, e)| {
            let (element_id, text) = match &e.message.parsed {
                hoppie_protocol::elements::ParsedElement::Recognized(r) => {
                    (Some(r.spec_id.to_string()), e.message.element_text.clone())
                }
                hoppie_protocol::elements::ParsedElement::Raw(t) => (None, t.clone()),
            };
            let is_uplink = e.direction == hoppie_protocol::elements::Direction::Uplink;
            // v1.7.20 (#pdc-cpdlc-session-end) QS round 2: an uplink's
            // display metadata comes from `history_meta` (keyed by THIS
            // entry's own position, never shared) rather than the MIN-
            // keyed `meta_by_min` — see `HistoryMeta`'s doc comment for
            // why a superseded row could otherwise show a DIFFERENT
            // station/time than its own once two stations' uplinks
            // collide on the same MIN. Downlinks keep the old lookup —
            // we allocate our own MINs, so no collision is possible
            // there, and `history_meta` is only ever populated for
            // uplinks (see the call site in poller.rs).
            let meta = if is_uplink {
                history_meta.get(&idx)
            } else {
                meta_by_min.get(&(is_uplink, e.min))
            };
            let at = meta
                .map(|m| m.at)
                .unwrap_or_else(chrono::Utc::now)
                .to_rfc3339();
            let station = meta.map(|m| m.station.clone());
            ThreadEntryDto {
                kind: "cpdlc",
                direction: match e.direction {
                    hoppie_protocol::elements::Direction::Uplink => "received",
                    hoppie_protocol::elements::Direction::Downlink => "sent",
                },
                text,
                at,
                min: Some(e.min),
                mrn: e.mrn,
                response: Some(e.message.response.code().to_string()),
                element_id,
                closed: Some(e.closed),
                deferred: Some(e.deferred),
                superseded: Some(e.superseded),
                station,
            }
        }));
    }
    entries.sort_by(|a, b| a.at.cmp(&b.at));
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta_with(entries: &[((bool, u32), &str)]) -> MinMeta {
        entries
            .iter()
            .map(|(key, station)| {
                (
                    *key,
                    MsgMeta {
                        at: chrono::Utc::now(),
                        station: (*station).to_string(),
                        wire_min: None,
                    },
                )
            })
            .collect()
    }

    // QS 19.08.2026 — the addressing decision, in the four shapes it
    // actually occurs in.
    #[test]
    fn a_reply_goes_to_the_station_that_sent_the_message_it_answers() {
        // The LROP case: clearance from LDZO, connection still pointed at
        // whatever the last logon (or the "SERVER" default) left behind.
        let meta = meta_with(&[((true, 4), "LDZO")]);
        assert_eq!(resolve_reply_station(&meta, Some(4), "SERVER"), "LDZO");
    }

    #[test]
    fn a_reply_to_a_remapped_uplink_carries_the_wire_min_as_mrn() {
        let mut meta = meta_with(&[((true, 5), "EDMM")]);
        meta.insert(
            (true, crate::hoppie::session::INTERNAL_UPLINK_MIN_BASE),
            MsgMeta {
                at: chrono::Utc::now(),
                station: "EDDM".into(),
                wire_min: Some(5),
            },
        );
        let internal = crate::hoppie::session::INTERNAL_UPLINK_MIN_BASE;
        assert_eq!(resolve_wire_mrn(&meta, Some(internal)), Some(5));
        assert_eq!(resolve_reply_station(&meta, Some(internal), "EDMM"), "EDDM");
        assert_eq!(resolve_wire_mrn(&meta, Some(5)), Some(5));
        assert_eq!(resolve_reply_station(&meta, Some(5), "SERVER"), "EDMM");
        assert_eq!(resolve_wire_mrn(&meta, None), None);
    }

    #[test]
    fn an_unsolicited_downlink_goes_to_the_connected_station() {
        let meta = meta_with(&[((true, 4), "LDZO")]);
        assert_eq!(resolve_reply_station(&meta, None, "EDGG"), "EDGG");
    }

    #[test]
    fn a_reply_to_an_unknown_min_falls_back_rather_than_going_nowhere() {
        let meta = meta_with(&[((true, 4), "LDZO")]);
        assert_eq!(resolve_reply_station(&meta, Some(9), "EDGG"), "EDGG");
    }

    #[test]
    fn our_own_downlink_min_is_never_mistaken_for_an_uplink_sender() {
        // The two MIN spaces are independent and both start near 1 — a
        // reply with MRN 4 must not resolve to the station of OUR MIN 4.
        let meta = meta_with(&[((false, 4), "SERVER")]);
        assert_eq!(resolve_reply_station(&meta, Some(4), "EDGG"), "EDGG");
    }

    #[test]
    fn a_blank_recorded_station_is_not_used_as_an_address() {
        let meta = meta_with(&[((true, 4), "   ")]);
        assert_eq!(resolve_reply_station(&meta, Some(4), "EDGG"), "EDGG");
    }

    #[test]
    fn build_status_when_disconnected_is_all_falsy() {
        let status = build_status(&None);
        assert!(!status.connected);
        assert!(!status.logged_on);
        assert_eq!(status.pending_response_count, 0);
        assert!(status.last_error.is_none());
        assert!(status.logon_verified.is_none());
    }

    // --- v1.9.5 (#hoppie-logon-precheck) ---

    fn status(online: bool, reason: Option<&str>) -> StationStatus {
        StationStatus {
            station: "EDGG".to_string(),
            online,
            reason: reason.map(str::to_string),
        }
    }

    #[test]
    fn a_registered_station_may_be_logged_on_to() {
        assert!(logon_precheck(&status(true, None)).is_ok());
    }

    #[test]
    fn a_definitely_unregistered_station_blocks_the_logon_with_its_name() {
        let err = logon_precheck(&status(false, None)).unwrap_err();
        assert_eq!(err.code, "hoppie_station_offline");
        assert!(err.message.contains("EDGG"), "{}", err.message);
    }

    #[test]
    fn a_failed_check_never_blocks_the_logon() {
        // "Couldn't ask" is not "not there" — a timeout or a server error
        // must not withhold the request.
        assert!(logon_precheck(&status(false, Some("timeout"))).is_ok());
        assert!(logon_precheck(&status(false, Some("invalid logon code"))).is_ok());
    }

    #[test]
    fn a_state_change_during_the_precheck_aborts_the_logon() {
        let a = Arc::new(StdMutex::new(HoppieSession::new("SERVER".into())));
        let b = Arc::new(StdMutex::new(HoppieSession::new("SERVER".into())));
        assert!(unchanged_during_precheck(&(Arc::clone(&a), 3), &(Arc::clone(&a), 3)).is_ok());
        // Handover / acceptance / cancellation moved the generation.
        assert_eq!(
            unchanged_during_precheck(&(Arc::clone(&a), 3), &(Arc::clone(&a), 4)).unwrap_err().code,
            "hoppie_state_changed"
        );
        // Reconnected: a different session object, even with an equal generation.
        assert_eq!(
            unchanged_during_precheck(&(Arc::clone(&a), 3), &(b, 3)).unwrap_err().code,
            "hoppie_state_changed"
        );
    }

    #[test]
    fn a_handover_moves_the_fingerprint_the_precheck_compares() {
        // The generation `session_fingerprint` reads really moves when the
        // poller hands over (end_current + a new pending logon).
        let mut s = HoppieSession::new("SERVER".into());
        let spec = hoppie_protocol::elements::find("DM_REQUEST_LOGON").unwrap();
        let resolved = hoppie_protocol::elements::resolve(spec, &[]).unwrap();
        s.record_logon_request(
            "LRBB",
            spec.response,
            None,
            resolved.filled_text.clone(),
            hoppie_protocol::elements::ParsedElement::Recognized(resolved.clone()),
        );
        let before = s.persist_generation();
        s.end_current();
        s.record_logon_request(
            "LRWW",
            spec.response,
            None,
            resolved.filled_text.clone(),
            hoppie_protocol::elements::ParsedElement::Recognized(resolved),
        );
        assert_ne!(before, s.persist_generation());
    }
}

/// 3.0 (Feldbefund Thomas 31.10.2026): SimBrief plante THY509 mit „ATC
/// Callsign“ THY4TK, gespeichert war BTI4TK vom Vorflug — PDC und VDGS liefen
/// unter BTI4TK. Ein eigener Eintrag gilt jetzt nur fuer seinen Flug.
#[cfg(test)]
mod rufzeichen_je_flug_tests {
    use super::settings::RufzeichenBindung;
    use super::{echo_eines_verworfenen, eigenes_rufzeichen, EigenesRufzeichen};

    fn bindung(rufzeichen: &str, pirep: Option<&str>) -> RufzeichenBindung {
        RufzeichenBindung { rufzeichen: rufzeichen.into(), pirep_id: pirep.map(Into::into), verworfen: false }
    }

    #[test]
    fn veraltete_ansicht_belebt_verworfenes_nicht_wieder() {
        // Einstellungsseite seit dem Vorflug offen, Pilot schaltet den Ton um:
        // sie schickt BTI4TK mit, das der Kern gerade verworfen hat.
        assert!(echo_eines_verworfenen(None, Some("BTI4TK"), Some("BTI4TK"), false));
    }

    #[test]
    fn bewusst_neu_eingegeben_gilt_auch_wenn_es_verworfen_war() {
        // Wer im Netz jedes Mal dasselbe Rufzeichen fliegt, tippt es neu ein.
        assert!(!echo_eines_verworfenen(None, Some("BTI4TK"), Some("BTI4TK"), true));
        // Anderes Rufzeichen oder schon gespeichertes: kein Echo.
        assert!(!echo_eines_verworfenen(None, Some("GSG123"), Some("BTI4TK"), false));
        assert!(!echo_eines_verworfenen(Some("BTI4TK"), Some("BTI4TK"), Some("BTI4TK"), false));
        assert!(!echo_eines_verworfenen(None, None, Some("BTI4TK"), false));
    }

    #[test]
    fn merker_eines_verworfenen_bindet_nichts() {
        let b = RufzeichenBindung { rufzeichen: "BTI4TK".into(), pirep_id: None, verworfen: true };
        assert_eq!(eigenes_rufzeichen(Some("BTI4TK"), Some(&b), Some("pirepTHY509")), EigenesRufzeichen::Verwerfen);
    }

    #[test]
    fn alteintrag_ohne_bindung_faellt_beim_flug_weg() {
        // Genau Thomas' Fall: BTI4TK aus der Zeit, als ein Eintrag fuer immer galt.
        assert_eq!(eigenes_rufzeichen(Some("BTI4TK"), None, Some("pirepTHY509")), EigenesRufzeichen::Verwerfen);
    }

    #[test]
    fn eintrag_eines_anderen_flugs_faellt_weg() {
        let b = bindung("BTI4TK", Some("pirepAIRBUS"));
        assert_eq!(eigenes_rufzeichen(Some("BTI4TK"), Some(&b), Some("pirepTHY509")), EigenesRufzeichen::Verwerfen);
    }

    #[test]
    fn eintrag_dieses_flugs_gilt() {
        // Wer im Netz bewusst anders fliegt, behaelt es fuer diesen Flug.
        let b = bindung("GSG123", Some("pirepTHY509"));
        assert_eq!(
            eigenes_rufzeichen(Some(" gsg123 "), Some(&b), Some("pirepTHY509")),
            EigenesRufzeichen::Gilt("GSG123".into())
        );
    }

    #[test]
    fn vor_dem_flug_eingetragen_gilt_fuer_den_naechsten() {
        let b = bindung("GSG123", None);
        assert_eq!(
            eigenes_rufzeichen(Some("GSG123"), Some(&b), Some("pirepTHY509")),
            EigenesRufzeichen::BindenUndGilt { rufzeichen: "GSG123".into(), pirep_id: "pirepTHY509".into() }
        );
    }

    #[test]
    fn ohne_flug_faellt_ein_alteintrag_sofort_weg() {
        // GEWOLLTE Umkehr (31.10.2026, Advisor): Bis dahin galt ein Eintrag ohne
        // Flug immer — Thomas sah BTI4TK zwischen den Fluegen weiter oben.
        assert_eq!(eigenes_rufzeichen(Some("BTI4TK"), None, None), EigenesRufzeichen::Verwerfen);
        let vorflug = bindung("BTI4TK", Some("pirepAIRBUS"));
        assert_eq!(eigenes_rufzeichen(Some("BTI4TK"), Some(&vorflug), None), EigenesRufzeichen::Verwerfen);
    }

    #[test]
    fn ohne_flug_gilt_ein_eintrag_fuer_den_naechsten_flug() {
        // Vorabeingabe und „Code testen“ ohne Flug bleiben moeglich.
        let b = bindung("GSG123", None);
        assert_eq!(eigenes_rufzeichen(Some("GSG123"), Some(&b), None), EigenesRufzeichen::Gilt("GSG123".into()));
    }

    #[test]
    fn bindung_an_anderes_rufzeichen_zaehlt_nicht() {
        // Eintrag geaendert, ohne dass die Bindung nachzog: nicht blind uebernehmen.
        let b = bindung("GSG123", Some("pirepTHY509"));
        assert_eq!(eigenes_rufzeichen(Some("BTI4TK"), Some(&b), Some("pirepTHY509")), EigenesRufzeichen::Verwerfen);
    }

    #[test]
    fn vor_dem_flugstart_gilt_der_ofp_aus_der_vorschau() {
        // Thomas, Beta 2.1: THY509 gebucht, OFP in der Vorschau, noch nicht
        // gestartet — PDC zeigte nur den Platzhalter.
        let jetzt = chrono::Utc::now();
        let v = super::VorschauFlug {
            callsign: "THY4TK".into(),
            dep: "ltfm".into(),
            arr: "LRCL".into(),
            muster: "A319".into(),
            selcal: Some("AB-CD".into()),
            abgerufen: jetzt - chrono::Duration::minutes(5),
        };
        assert_eq!(super::vorschau_selcal_aus(Some(&v), jetzt).as_deref(), Some("AB-CD"));
        let k = super::vorschau_kontext(Some(&v), jetzt);
        assert_eq!(k.callsign.as_deref(), Some("THY4TK"));
        assert_eq!(k.dep_icao.as_deref(), Some("LTFM"));
        assert_eq!(k.dest_icao.as_deref(), Some("LRCL"));
        assert_eq!(k.aircraft_type.as_deref(), Some("A319"));
    }

    #[test]
    fn alte_oder_fehlende_vorschau_gilt_nicht() {
        let jetzt = chrono::Utc::now();
        let v = super::VorschauFlug {
            callsign: "THY4TK".into(),
            dep: "LTFM".into(),
            arr: "LRCL".into(),
            muster: "A319".into(),
            selcal: Some("AB-CD".into()),
            abgerufen: jetzt - chrono::Duration::hours(13),
        };
        assert_eq!(super::vorschau_kontext(Some(&v), jetzt).callsign, None);
        assert_eq!(super::vorschau_selcal_aus(Some(&v), jetzt), None);
        assert_eq!(super::vorschau_kontext(None, jetzt).callsign, None);
    }

    #[test]
    fn kein_eintrag_heisst_flug_rufzeichen() {
        assert_eq!(eigenes_rufzeichen(None, None, Some("p")), EigenesRufzeichen::Keins);
        assert_eq!(eigenes_rufzeichen(Some("  "), None, Some("p")), EigenesRufzeichen::Keins);
    }
}
