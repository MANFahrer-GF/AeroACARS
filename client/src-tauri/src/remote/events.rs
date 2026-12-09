//! WebSocket push channel for the LAN remote-control server.
//!
//! A connected tablet opens `GET /ws?token=…`. After auth (token query +
//! private-peer + Origin checks + the WS connection-cap permit, all done
//! in [`crate::remote::router`] BEFORE the upgrade) we run one task per
//! socket that fans the broadcast bus to the client as
//! `{"event":<name>,"payload":<json>}` frames:
//!
//! - **the three Tauri push events** — `integrity-flag`,
//!   `pirep_auto_filed`, `pirep_cancelled_remotely` — and
//! - **the `flight_status` tick** — produced by the ONE shared 1 Hz timer
//!   ([`crate::remote::spawn_flight_status_ticker`]), not by this task.
//!
//! All of these arrive on the same process-wide `broadcast` channel
//! ([`crate::remote::RemoteEventBus`]); this task just subscribes and
//! forwards, so `flight_status` is computed once per second *total* rather
//! than once per second *per connection* (the previous amplifier).

use axum::extract::ws::{Message, WebSocket};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::OwnedSemaphorePermit;

use crate::remote::{RemoteContext, RemoteEvent};

/// Drive one authenticated WebSocket connection until it closes.
///
/// `_permit` is the WS-connection-cap slot acquired in the router before
/// the upgrade; holding it for the life of this task is what bounds
/// concurrent sessions — it is released when the task ends (disconnect).
///
/// Runs two concurrent concerns in a single `select!` loop:
/// - forward broadcast events (the 3 emit events + the shared
///   `flight_status` tick),
/// - drain inbound frames (we ignore payloads but must read so the
///   close/ping handshake works; a `Close` or read error ends the loop).
pub async fn handle_socket(
    ctx: RemoteContext,
    mut socket: WebSocket,
    _permit: OwnedSemaphorePermit,
) {
    let mut events = ctx.events.subscribe();
    let mut telemetrie = ctx.events.subscribe_telemetrie();
    // Telemetrie-Frames nur an Verbindungen, deren Oberflaeche den Monitor
    // offen hat — sie meldet das per Abo-Nachricht (Codex-Befund 3: vorher
    // bekam jedes verbundene Tablet 10 Frames/s, sobald irgendeins zusah).
    let mut telemetrie_abonniert = false;

    // Send an immediate status frame so a freshly-connected tablet renders
    // the live panel without waiting for the next shared tick.
    let initial = crate::remote::current_flight_status_value(&ctx.app);
    let initial_json = initial.to_string();
    if send_event(
        &mut socket,
        crate::remote::FLIGHT_STATUS_EVENT,
        &initial_json,
    )
    .await
    .is_err()
    {
        return;
    }

    loop {
        tokio::select! {
            // --- inbound: detect close / drain pings ---
            inbound = socket.recv() => {
                match inbound {
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(Message::Text(text))) => {
                        if let Some(an) = telemetrie_abo_aus(&text) {
                            telemetrie_abonniert = an;
                            // Bestaetigen: die Oberflaeche holt ihren Verlauf
                            // erst danach, sonst fehlten die Frames bis hier.
                            let body = if an { r#"{"an":true}"# } else { r#"{"an":false}"# };
                            if send_event(&mut socket, TELEMETRIE_ABO_OK, body).await.is_err() {
                                break;
                            }
                        }
                    }
                    Some(Ok(_)) => { /* ignore other client payloads */ }
                    Some(Err(_)) => break,
                }
            }

            // --- v1.8.1: Telemetrie-Strom, eigener Kanal ---
            // `biased` ist nicht gesetzt: die Zweige werden gleich behandelt,
            // ein voller Telemetrie-Kanal haelt die Ereignisse nicht auf.
            frame = telemetrie.recv() => {
                match frame {
                    Ok(RemoteEvent { event, payload }) => {
                        if !telemetrie_abonniert {
                            continue;
                        }
                        let body = payload.to_string();
                        if send_event(&mut socket, &event, &body).await.is_err() {
                            break;
                        }
                    }
                    // Zu langsam: alte Frames ueberspringen.
                    Err(RecvError::Lagged(_)) => continue,
                    Err(RecvError::Closed) => break,
                }
            }

            // --- broadcast: the 3 push events + the shared flight_status tick ---
            evt = events.recv() => {
                match evt {
                    Ok(RemoteEvent { event, payload }) => {
                        // v0.20.x QS fix: a revoked pairing must close THIS
                        // socket right away — we only ever check the bearer
                        // token once, at the initial upgrade, so nothing
                        // else would notice the token changed. Best-effort
                        // notify the client (ignore send failure) then
                        // close unconditionally.
                        // Sim-Tablet: „Geräte trennen" gilt nur der LAN-Brücke.
                        if ereignis_auslassen(ctx.sim_tablet, &event) {
                            continue;
                        }
                        let is_revoked = should_close_on_broadcast_event(&event);
                        let body = payload.to_string();
                        let sent = send_event(&mut socket, &event, &body).await;
                        if is_revoked || sent.is_err() {
                            break;
                        }
                    }
                    // A slow client lagged past the buffer — skip the
                    // dropped events and keep going rather than dropping
                    // the whole connection.
                    Err(RecvError::Lagged(_)) => continue,
                    Err(RecvError::Closed) => {
                        // The bus is gone (app shutting down) — close.
                        break;
                    }
                }
            }
        }
    }
}

/// v1.8.2: Bestaetigung eines Telemetrie-Abos an die Oberflaeche.
pub const TELEMETRIE_ABO_OK: &str = "telemetrie-abo";

/// v1.8.1: Abo-Nachricht der Oberflaeche fuer den Telemetrie-Strom,
/// `{"abo":"telemetrie-frame","an":true|false}`. Alles andere: `None`.
fn telemetrie_abo_aus(text: &str) -> Option<bool> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    if v.get("abo")?.as_str()? != "telemetrie-frame" {
        return None;
    }
    v.get("an")?.as_bool()
}

/// Whether receiving this broadcast event should close the socket right
/// away, instead of just forwarding it as a normal push frame. Pulled out
/// as a pure function so the decision is unit-testable without a live
/// `WebSocket` (which needs a real HTTP upgrade to construct).
fn should_close_on_broadcast_event(event: &str) -> bool {
    event == crate::remote::PAIRING_REVOKED_EVENT
}

/// Ereignisse, die ein Socket des Sim-Tablets gar nicht bekommt: das
/// Trennen der LAN-Brücke (rotiert nur deren Token, nicht den flüchtigen
/// des Sim-Tablets).
fn ereignis_auslassen(sim_tablet: bool, event: &str) -> bool {
    sim_tablet && event == crate::remote::PAIRING_REVOKED_EVENT
}

/// Send one `{"event":name,"payload":<raw json>}` frame. `payload_json`
/// is already-serialized JSON text, embedded verbatim so we don't
/// double-encode it.
async fn send_event(
    socket: &mut WebSocket,
    name: &str,
    payload_json: &str,
) -> Result<(), axum::Error> {
    // Build the envelope by hand to avoid re-parsing+re-serializing the
    // already-valid payload JSON.
    let escaped_name = escape_json_string(name);
    let frame = format!("{{\"event\":\"{escaped_name}\",\"payload\":{payload_json}}}");
    socket.send(Message::Text(frame.into())).await
}

/// Escape a string for embedding inside JSON double-quotes. Event names
/// are fixed ASCII identifiers, but escape defensively anyway.
fn escape_json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn telemetrie_abo_nachricht() {
        assert_eq!(
            super::telemetrie_abo_aus(r#"{"abo":"telemetrie-frame","an":true}"#),
            Some(true)
        );
        assert_eq!(
            super::telemetrie_abo_aus(r#"{"abo":"telemetrie-frame","an":false}"#),
            Some(false)
        );
        assert_eq!(
            super::telemetrie_abo_aus(r#"{"abo":"anderes","an":true}"#),
            None
        );
        assert_eq!(
            super::telemetrie_abo_aus(r#"{"abo":"telemetrie-frame"}"#),
            None
        );
        assert_eq!(super::telemetrie_abo_aus("kein json"), None);
    }

    use super::*;

    #[test]
    fn escapes_json_special_chars() {
        assert_eq!(escape_json_string("flight_status"), "flight_status");
        assert_eq!(escape_json_string("a\"b"), "a\\\"b");
        assert_eq!(escape_json_string("a\\b"), "a\\\\b");
        assert_eq!(escape_json_string("a\nb"), "a\\nb");
    }

    #[test]
    fn sim_tablet_bleibt_beim_lan_trennen_verbunden() {
        assert!(ereignis_auslassen(true, crate::remote::PAIRING_REVOKED_EVENT));
        assert!(!ereignis_auslassen(false, crate::remote::PAIRING_REVOKED_EVENT));
        assert!(!ereignis_auslassen(true, "flight_status"));
    }

    #[test]
    fn pairing_revoked_event_closes_the_socket() {
        assert!(should_close_on_broadcast_event(
            crate::remote::PAIRING_REVOKED_EVENT
        ));
    }

    #[test]
    fn ordinary_push_events_do_not_close_the_socket() {
        assert!(!should_close_on_broadcast_event("flight_status"));
        assert!(!should_close_on_broadcast_event("integrity-flag"));
        assert!(!should_close_on_broadcast_event("pirep_auto_filed"));
        assert!(!should_close_on_broadcast_event("pirep_cancelled_remotely"));
    }

    #[test]
    fn frame_envelope_is_valid_json() {
        // Mirror what send_event builds, then re-parse to prove validity.
        let name = escape_json_string("integrity-flag");
        let payload = r#"{"session_id":"abc","flag":true}"#;
        let frame = format!("{{\"event\":\"{name}\",\"payload\":{payload}}}");
        let v: serde_json::Value = serde_json::from_str(&frame).unwrap();
        assert_eq!(v["event"], "integrity-flag");
        assert_eq!(v["payload"]["session_id"], "abc");
        assert_eq!(v["payload"]["flag"], true);
    }
}
