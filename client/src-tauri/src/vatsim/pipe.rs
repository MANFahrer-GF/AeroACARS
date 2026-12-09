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

pub async fn schleife(app: AppHandle) {
    loop {
        let server = match ServerOptions::new().first_pipe_instance(true).reject_remote_clients(true).create(PIPE_NAME) {
            Ok(s) => s,
            Err(e) => {
                // Usually a second AeroACARS instance holds the pipe.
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
}
