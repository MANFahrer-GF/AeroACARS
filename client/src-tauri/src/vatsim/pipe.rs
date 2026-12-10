//! Named-pipe server for the vPilot plugin (Windows only).
//!
//! One plugin at a time. Pipe security: Windows' default DACL for a named
//! pipe (full access for the creating user, LocalSystem and administrators,
//! read for everyone) and `reject_remote_clients` (tokio default), so no
//! other machine can connect.

use std::time::Duration;

use tauri::{AppHandle, Manager};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::windows::named_pipe::ServerOptions;
use tokio::sync::mpsc;

use super::protokoll::MAX_ZEILE;
use super::{melden, VatsimHub};

pub const PIPE_NAME: &str = r"\\.\pipe\AeroACARS.vPilot.v1";

/// Creates the pipe instance for the next plugin connection.
///
/// `erste`: only the very first instance of this process demands
/// `first_pipe_instance`, so a second AeroACARS instance cannot take over the
/// pipe. After a disconnect the next instance is created without it: the old
/// instance may still exist for a moment (its write half was still held by the
/// aborted writer task, or the plugin had not closed its end yet), and
/// demanding the first instance then failed with "access denied" and a 30 s
/// wait, so a freshly started vPilot (plugin setup) found no pipe (Thomas
/// 10.12.2026).
fn anlegen(name: &str, erste: bool) -> std::io::Result<tokio::net::windows::named_pipe::NamedPipeServer> {
    ServerOptions::new().first_pipe_instance(erste).reject_remote_clients(true).create(name)
}

pub async fn schleife(app: AppHandle) {
    let mut erste = true;
    loop {
        let server = match anlegen(PIPE_NAME, erste) {
            Ok(s) => {
                erste = false;
                s
            }
            Err(e) => {
                // At start: another process holds the pipe (single-instance
                // normally prevents a second AeroACARS). Later: rare OS error.
                tracing::warn!(error = %e, "vatsim: Pipe nicht anlegbar, neuer Versuch in 30 s");
                tokio::time::sleep(Duration::from_secs(30)).await;
                continue;
            }
        };
        if let Err(e) = server.connect().await {
            tracing::warn!(error = %e, "vatsim: Pipe-Verbindung fehlgeschlagen");
            tokio::time::sleep(Duration::from_secs(2)).await;
            continue;
        }
        tracing::info!("vatsim: vPilot-Plugin verbunden");
        bedienen(&app, server).await;
        tracing::info!("vatsim: vPilot-Plugin getrennt");
        app.state::<VatsimHub>().getrennt();
        melden(&app);
    }
}

async fn bedienen(app: &AppHandle, pipe: tokio::net::windows::named_pipe::NamedPipeServer) {
    let (lesen, mut schreiben) = tokio::io::split(pipe);
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    app.state::<VatsimHub>().verbunden(tx);
    melden(app);

    let schreiber = tokio::spawn(async move {
        while let Some(mut zeile) = rx.recv().await {
            zeile.push('\n');
            if schreiben.write_all(zeile.as_bytes()).await.is_err() {
                break;
            }
        }
    });

    let mut leser = BufReader::new(lesen);
    let mut puffer = String::new();
    loop {
        puffer.clear();
        // At most MAX_ZEILE bytes per line: a line without newline that hits
        // the limit is broken or hostile → drop the link.
        match (&mut leser).take(MAX_ZEILE as u64 + 1).read_line(&mut puffer).await {
            Ok(0) => break,
            Ok(_) if !puffer.ends_with('\n') && puffer.len() > MAX_ZEILE => {
                tracing::warn!("vatsim: zu lange Zeile vom Plugin, Verbindung getrennt");
                break;
            }
            Ok(_) => {
                if app.state::<VatsimHub>().zeile(app, &puffer) {
                    melden(app);
                }
            }
            Err(e) => {
                tracing::debug!(error = %e, "vatsim: Lesefehler");
                break;
            }
        }
    }
    schreiber.abort();
    // Wait until the writer has dropped its half, so the old instance is gone
    // before the loop creates the next one.
    let _ = schreiber.await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::windows::named_pipe::ClientOptions;

    /// Feldfall 10.12.2026: Das Plugin hält die alte Instanz noch, während
    /// AeroACARS nach der Trennung die nächste anlegt. Das muss sofort gehen;
    /// die Gegenprobe zeigt, dass der Schutz „erste Instanz“ hier scheitert.
    #[tokio::test]
    async fn naechste_instanz_sofort_obwohl_der_alte_client_noch_haelt() {
        let name = format!(r"\\.\pipe\AeroACARS.vPilot.test.{}", std::process::id());
        let alt = anlegen(&name, true).expect("erste Instanz");
        let client = ClientOptions::new().open(&name).expect("Client verbindet");
        alt.connect().await.expect("verbunden");
        drop(alt);
        assert!(anlegen(&name, true).is_err(), "Gegenprobe: mit Schutz nicht anlegbar, solange der Client hält");
        let neu = anlegen(&name, false).expect("nächste Instanz sofort anlegbar");
        drop(client);
        // Ein frisch gestartetes Plugin verbindet sich mit der neuen Instanz.
        let client2 = ClientOptions::new().open(&name).expect("neues Plugin verbindet");
        neu.connect().await.expect("verbunden");
        drop(client2);
    }

    /// Der Schutz gegen eine zweite AeroACARS-Instanz bleibt beim Start.
    #[tokio::test]
    async fn zweite_instanz_bekommt_die_pipe_nicht() {
        let name = format!(r"\\.\pipe\AeroACARS.vPilot.test2.{}", std::process::id());
        let _erste = anlegen(&name, true).expect("erste Instanz");
        assert!(anlegen(&name, true).is_err());
    }
}
