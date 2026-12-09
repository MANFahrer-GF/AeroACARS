//! Funk und Transponder im Simulator setzen (VATSIM-Seite, vPilot-Brücke).
//!
//! Nur der Befehl und seine Prüfung stehen hier, damit sie ohne Simulator
//! testbar sind. Geschrieben wird im MSFS-Adapter über SimConnect-
//! Client-Events (`MSFS_EREIGNISSE`). X-Plane braucht das nicht: vPilot
//! verbindet nur MSFS/P3D, X-Plane-Piloten fliegen mit xPilot.

use serde::{Deserialize, Serialize};

/// Ein Eingriff in Funk oder Transponder. Frequenzen in kHz (123725 =
/// 123.725 MHz), wie das vPilot-Plugin sie meldet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "art", rename_all = "snake_case")]
pub enum FunkEingriff {
    /// Aktive Frequenz eines COM setzen.
    Aktiv { com: u8, khz: u32 },
    /// Standby-Frequenz eines COM setzen.
    Standby { com: u8, khz: u32 },
    /// Aktiv und Standby tauschen.
    Tauschen { com: u8 },
    /// Auf diesem COM senden (das andere sendet dann nicht mehr).
    Senden { com: u8 },
    /// Diesen COM mithören oder nicht.
    Hoeren { com: u8, an: bool },
    /// Transponder-Code (vier Ziffern 0–7, dezimal geschrieben: 7000).
    Squawk { code: u16 },
}

/// Warum ein Eingriff abgelehnt wird; der Code geht als Fehlercode an die
/// Oberfläche (`vatsim.fehler.<code>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FunkFehler {
    UngueltigerCom,
    UngueltigeFrequenz,
    UngueltigerSquawk,
}

impl FunkFehler {
    pub fn code(self) -> &'static str {
        match self {
            FunkFehler::UngueltigerCom => "ungueltiger_com",
            FunkFehler::UngueltigeFrequenz => "ungueltige_frequenz",
            FunkFehler::UngueltigerSquawk => "ungueltiger_squawk",
        }
    }
}

/// SimConnect-Client-Events in fester Reihenfolge; der Index ist zugleich
/// der Abstand zur Event-ID-Basis im Adapter.
pub const MSFS_EREIGNISSE: [&str; 11] = [
    "COM_RADIO_SET_HZ",
    "COM_STBY_RADIO_SET_HZ",
    "COM2_RADIO_SET_HZ",
    "COM2_STBY_RADIO_SET_HZ",
    "COM1_RADIO_SWAP",
    "COM2_RADIO_SWAP",
    "COM1_TRANSMIT_SELECT",
    "COM2_TRANSMIT_SELECT",
    "COM1_RECEIVE_SELECT",
    "COM2_RECEIVE_SELECT",
    "XPNDR_SET",
];

/// Gültige Flugfunk-Frequenz (Kanalname) in kHz: 118.000–136.990, im
/// 25-kHz- oder 8,33-kHz-Raster. Im 8,33-Raster heißen die Kanäle eines
/// 25-kHz-Blocks .x00/.x05/.x10/.x15 (und .x25 …); Namen auf 20, 45, 70
/// und 95 gibt es nicht.
pub fn frequenz_gueltig(khz: u32) -> bool {
    (118_000..=136_990).contains(&khz) && khz % 5 == 0 && khz % 25 != 20
}

/// Squawk aus vier Oktalziffern (0000–7777).
pub fn squawk_gueltig(code: u16) -> bool {
    code <= 7777 && [code / 1000, code / 100 % 10, code / 10 % 10, code % 10].iter().all(|d| *d <= 7)
}

/// Dezimal geschriebener Squawk (7000) als BCD16 (0x7000) für `XPNDR_SET`.
pub fn squawk_bcd16(code: u16) -> u32 {
    let d = [code / 1000, code / 100 % 10, code / 10 % 10, code % 10];
    ((d[0] as u32) << 12) | ((d[1] as u32) << 8) | ((d[2] as u32) << 4) | d[3] as u32
}

fn com_index(com: u8) -> Result<usize, FunkFehler> {
    match com {
        1 => Ok(0),
        2 => Ok(1),
        _ => Err(FunkFehler::UngueltigerCom),
    }
}

impl FunkEingriff {
    /// Prüfen und in (Index in `MSFS_EREIGNISSE`, Datenwert) übersetzen.
    pub fn msfs(self) -> Result<(usize, u32), FunkFehler> {
        let frequenz = |khz: u32| {
            if frequenz_gueltig(khz) {
                Ok(khz * 1000)
            } else {
                Err(FunkFehler::UngueltigeFrequenz)
            }
        };
        Ok(match self {
            FunkEingriff::Aktiv { com, khz } => (com_index(com)? * 2, frequenz(khz)?),
            FunkEingriff::Standby { com, khz } => (com_index(com)? * 2 + 1, frequenz(khz)?),
            FunkEingriff::Tauschen { com } => (4 + com_index(com)?, 0),
            FunkEingriff::Senden { com } => (6 + com_index(com)?, 1),
            FunkEingriff::Hoeren { com, an } => (8 + com_index(com)?, an as u32),
            FunkEingriff::Squawk { code } => {
                if !squawk_gueltig(code) {
                    return Err(FunkFehler::UngueltigerSquawk);
                }
                (10, squawk_bcd16(code))
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frequenzen_im_raster() {
        for ok in [118_000, 121_500, 123_725, 136_975, 132_005, 132_010, 132_015, 132_030] {
            assert!(frequenz_gueltig(ok), "{ok}");
        }
        for falsch in [117_975, 137_000, 123_720, 123_745, 123_770, 123_795, 123_723, 0] {
            assert!(!frequenz_gueltig(falsch), "{falsch}");
        }
    }

    #[test]
    fn squawk_nur_oktal() {
        assert!(squawk_gueltig(7000));
        assert!(squawk_gueltig(0));
        assert!(squawk_gueltig(7777));
        assert!(!squawk_gueltig(7800));
        assert!(!squawk_gueltig(1238));
        assert!(!squawk_gueltig(8000));
        assert_eq!(squawk_bcd16(7000), 0x7000);
        assert_eq!(squawk_bcd16(2532), 0x2532);
        assert_eq!(squawk_bcd16(17), 0x0017);
    }

    #[test]
    fn eingriffe_auf_msfs_ereignisse() {
        let e = |x: FunkEingriff| x.msfs().map(|(i, d)| (MSFS_EREIGNISSE[i], d));
        assert_eq!(e(FunkEingriff::Aktiv { com: 1, khz: 123_725 }), Ok(("COM_RADIO_SET_HZ", 123_725_000)));
        assert_eq!(e(FunkEingriff::Standby { com: 1, khz: 121_500 }), Ok(("COM_STBY_RADIO_SET_HZ", 121_500_000)));
        assert_eq!(e(FunkEingriff::Aktiv { com: 2, khz: 118_000 }), Ok(("COM2_RADIO_SET_HZ", 118_000_000)));
        assert_eq!(e(FunkEingriff::Standby { com: 2, khz: 136_975 }), Ok(("COM2_STBY_RADIO_SET_HZ", 136_975_000)));
        assert_eq!(e(FunkEingriff::Tauschen { com: 2 }), Ok(("COM2_RADIO_SWAP", 0)));
        assert_eq!(e(FunkEingriff::Senden { com: 1 }), Ok(("COM1_TRANSMIT_SELECT", 1)));
        assert_eq!(e(FunkEingriff::Hoeren { com: 2, an: false }), Ok(("COM2_RECEIVE_SELECT", 0)));
        assert_eq!(e(FunkEingriff::Hoeren { com: 1, an: true }), Ok(("COM1_RECEIVE_SELECT", 1)));
        assert_eq!(e(FunkEingriff::Squawk { code: 2000 }), Ok(("XPNDR_SET", 0x2000)));
        // Gegenproben
        assert_eq!(FunkEingriff::Aktiv { com: 3, khz: 123_725 }.msfs(), Err(FunkFehler::UngueltigerCom));
        assert_eq!(FunkEingriff::Standby { com: 1, khz: 123_720 }.msfs(), Err(FunkFehler::UngueltigeFrequenz));
        assert_eq!(FunkEingriff::Squawk { code: 7800 }.msfs(), Err(FunkFehler::UngueltigerSquawk));
    }

    #[test]
    fn json_wie_die_oberflaeche_es_schickt() {
        let e: FunkEingriff = serde_json::from_str(r#"{"art":"standby","com":1,"khz":124725}"#).unwrap();
        assert_eq!(e, FunkEingriff::Standby { com: 1, khz: 124_725 });
        let e: FunkEingriff = serde_json::from_str(r#"{"art":"hoeren","com":2,"an":true}"#).unwrap();
        assert_eq!(e, FunkEingriff::Hoeren { com: 2, an: true });
        assert!(serde_json::from_str::<FunkEingriff>(r#"{"art":"ptt","com":1}"#).is_err());
    }
}
