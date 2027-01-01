//! Flugzeugregeln der Generation: Schalter, Anzeigen und Flugzeugprofile
//! ohne neuen Client (Schnittstelle: `sim_core::regelschicht`, Anleitung:
//! `docs/flugzeugregeln.md`).
//!
//! Eine Regel in [`regeln::ALLE`] eintragen, Modul bauen
//! (`sh scripts/bundle/modul-bauen.sh regeln`), Generation freigeben.
//!
//! `alloc(len)` gibt Speicher fuer die Eingabe, `regeln(ptr, len)` rechnet
//! einen Takt und liefert Zeiger (hohe 32 Bit) und Laenge (niedrige 32 Bit)
//! der Antwort. Eine Instanz lebt, solange dasselbe Flugzeug geladen ist.

use std::cell::RefCell;

use sim_core::regelschicht::{Ausgabe, Eingabe};

pub mod bau;
mod dash8;
mod dc10;
pub mod regeln;

#[cfg(feature = "abnahme")]
pub mod abnahme;
// Abnahmefall 3: dieselbe Auswertung, die im Client steckt, im Modul.
#[cfg(feature = "abnahme")]
#[path = "eingebaut.rs"]
mod eingebaut;
#[cfg(feature = "abnahme")]
use eingebaut::{dataref, eingabe_events, handle_frist, pmdg, profile, telemetry};

/// Fuer `tests/abnahme.rs`.
#[cfg(feature = "abnahme")]
pub mod pmdg_roh {
    pub use crate::pmdg::{ng3::Pmdg738RawData, x777::Pmdg777XRawData};
}

/// Je X-Plane-Profil ein Titel, der es trifft.
#[cfg(feature = "abnahme")]
pub fn xplane_testtitel() -> Vec<String> {
    profile::profile().iter().filter(|p| !p.title_match.is_empty()).map(|p| p.title_match.join(" ")).collect()
}

/// Die Regeln dieses Moduls.
#[cfg(not(feature = "abnahme"))]
use regeln::ALLE;
#[cfg(feature = "abnahme")]
use abnahme::ALLE;

thread_local! {
    static STAND: RefCell<bau::Stand> = RefCell::default();
    static AUSGABE: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Ein Takt als Text rein und raus (auch fuer Tests ohne WASM).
pub fn takt_json(eingabe: &str) -> String {
    let aus = match serde_json::from_str::<Eingabe>(eingabe) {
        Ok(e) => {
            #[cfg(target_arch = "wasm32")]
            sim_core::uhr::stellen(e.jetzt_ms);
            STAND.with_borrow_mut(|s| bau::takt(ALLE, s, &e))
        }
        // Der Client prueft beim Laden mit einer gueltigen Eingabe; hier
        // bleibt nur „keine Regel“.
        Err(_) => Ausgabe::default(),
    };
    serde_json::to_string(&aus).unwrap_or_else(|_| "{}".into())
}

/// Speicher fuer die Eingabe anfordern (der Host schreibt hinein).
#[no_mangle]
pub extern "C" fn alloc(len: u32) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(len as usize);
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

/// Einen Takt rechnen. Die Antwort gilt bis zum naechsten Aufruf.
///
/// # Safety
/// `ptr` muss von `alloc(len)` stammen und `len` beschriebene Bytes haben;
/// der Speicher geht in den Besitz des Moduls ueber.
#[no_mangle]
pub unsafe extern "C" fn regeln(ptr: *mut u8, len: u32) -> u64 {
    let roh = unsafe { Vec::from_raw_parts(ptr, len as usize, len as usize) };
    let aus = takt_json(&String::from_utf8_lossy(&roh));
    AUSGABE.with_borrow_mut(|a| {
        a.clear();
        a.extend_from_slice(aus.as_bytes());
        ((a.as_ptr() as u64) << 32) | a.len() as u64
    })
}
