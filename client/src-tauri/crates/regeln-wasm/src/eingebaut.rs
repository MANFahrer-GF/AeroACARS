//! Die Auswertung des Clients, unveraendert eingebunden (nur Abnahmemodul).
#![allow(dead_code, clippy::all)]

#[path = "../../sim-xplane/src/dataref.rs"]
pub mod dataref;
#[path = "../../sim-msfs/src/eingabe_events.rs"]
pub mod eingabe_events;
#[path = "../../sim-msfs/src/handle_frist.rs"]
pub mod handle_frist;
#[path = "../../sim-msfs/src/pmdg/mod.rs"]
pub mod pmdg;
#[path = "../../sim-xplane/src/profile.rs"]
pub mod profile;
#[path = "../../sim-msfs/src/adapter/telemetry.rs"]
pub mod telemetry;
