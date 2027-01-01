//! DC-10, KC-10 und MD-10 von Aero Dynamics (Infinity Simulations, MSFS 2024).
//!
//! Beleg: Verhaltensdateien (`*.behavior.xml`) und Handbuch des Pakets
//! `aerodynamics-dc10` 1.1.0. Stellungen stehen dort in den Tooltips, Einheiten
//! ergeben sich aus der Skala des Zeigers. Die Systeme laufen in eigenen
//! Modulen und nutzen laut Hersteller keine des Simulators. An echten Fluegen
//! noch nicht gesehen.
//!
//! Nicht zu haben: die Betriebsarten des Autopiloten (FMA). Sie zeichnet ein
//! Instrument, ohne sie in eine Variable zu schreiben.

use sim_core::apu_laeuft;
use sim_core::regelschicht::{Anzeige, AnzeigeArt, Eingabe, Quelle, Wert};

use crate::bau::*;

/// Steht auf 1, sobald das Cockpit geladen ist; gibt es in allen dreien.
const BEREIT: &str = "L:AD_LANDING_GEAR_POSITION_INIT_DONE";

/// Werte, die nur in Felder oder Texte eingehen.
const NUR_GELESEN: &[&str] = &[
    "AD_LANDING_GEAR_POSITION_INIT_DONE",
    "INF_FAMILY_MD10",
    "INF_FAMILY_KC10",
    "AD_P_AUTOP",
    "AD_C_AUTOP",
    "AD_AP_ATS1",
    "AD_AP_ATS2",
    "AD_AP_ALT",
    "AD_AP_HDG",
    "AD_AP_SPD",
    "AD_AP_VSI",
    "AD_AP_BANK",
    "AD_P_THRUST_MODE",
    "AD_TRC_PARAM",
    "AD_P_ENG_EPR_STACK",
    "AD_P_ENG1_N1_NEED",
    "AD_P_ENG2_N1_NEED",
    "AD_P_ENG3_N1_NEED",
    "DC_AUTO_BRAKES",
    "DC_AUTO_BRAKES_ARM",
    "INF_PMS_ON_ACTIVE",
    "AD_SPOILER_ARM",
    "AD_SEATBELT",
    "AD_SEATBELTS",
    "AD_SEATBELTS_ALRT",
    "AD_NOSMOKE",
    "AD_NO_SMOKE_ALRT",
    "AD_FE_APUSTART",
    "AERO_APU_N2",
    "AD_METERSEL",
    "AD_ANTI_ICE_ENG1",
    "AD_ANTI_ICE_ENG2",
    "AD_ANTI_ICE_ENG3",
    "AD_FE_WINGANTICE",
    "AD_FE_BAT",
    "AD_PARKING_BRAKE",
    "AD_SLAT_HANDLE_COMMANDED_POSITION",
    "AD_P_MASTWARNRESET1_E",
    "AD_P_MASTCAUTRESET1_E",
    "AD_O_CABINALT_E",
    "INF_XPDR_DIGITAL_ACTIVE",
    "INF_XPDR_ANALOG_ACTIVE",
    "AD_TRANS_NEW_MODE",
    "AD_TRANS_OLD_MODE",
    "AD_TRANS_OLD_ALTRPTS",
    "AD_IGNITION_SW",
    "AD_LDG_LT_L_POS",
    "AD_LDG_LT_R_POS",
    "AD_NOSE_LT_POS",
    "AD_EMER_LTS",
    "AD_YD_A_UPPER",
    "AD_YD_B_UPPER",
    "AD_YD_A_LOWER",
    "AD_YD_B_LOWER",
];

/// Variable (ohne `L:`), Cockpits (D = DC-10, K = KC-10, M = MD-10), Gruppe,
/// Einheit, Stellen (negativ: auf Zehner, Hunderter), Faktor, de, en, it. Die
/// Kennung der Anzeige ist die Variable klein geschrieben.
type Zahl = (&'static str, &'static str, &'static str, &'static str, i8, f64, &'static str, &'static str, &'static str);
/// Variable, Cockpits, Gruppe, de, en, it.
type Schalter = (&'static str, &'static str, &'static str, &'static str, &'static str, &'static str);

/// 1:1 angezeigte Zahlen.
const ZAHLEN: &[Zahl] = &[
    ("AD_P_ENG1_N2_NEED", "DK", "triebwerke", "%", 1, 1.0, "N2 Triebwerk 1", "N2 engine 1", "N2 motore 1"),
    ("AD_P_ENG1_EGT_NEED", "DK", "triebwerke", "°C", 0, 1.0, "Abgastemperatur 1", "EGT engine 1", "EGT motore 1"),
    ("AD_FE_OILPRESS1", "DK", "triebwerke", "psi", 0, 1.0, "Öldruck 1", "Oil pressure 1", "Pressione olio 1"),
    ("AD_FE_OILTEMP1", "DK", "triebwerke", "°C", 0, 1.0, "Öltemperatur 1", "Oil temperature 1", "Temperatura olio 1"),
    ("AD_FE_OILQTY1", "DK", "triebwerke", "qt", 0, 1.0, "Ölmenge 1", "Oil quantity 1", "Quantità olio 1"),
    ("AD_FE_ENGVIB1", "DK", "triebwerke", "", 1, 1.0, "Vibration 1", "Vibration 1", "Vibrazione 1"),
    ("AD_FE_HYDROPRES1", "DK", "systeme", "psi", -2, 1.0, "Hydraulikdruck 1", "Hydraulic pressure 1", "Pressione idraulica 1"),
    ("AD_FE_HYDROQTY1", "DK", "systeme", "gal", 1, 1.0, "Hydraulikmenge 1", "Hydraulic quantity 1", "Quantità idraulica 1"),
    ("AD_FE_GEN1ACLOAD", "DK", "systeme", "%", 0, 1.0, "Generatorlast 1", "Generator load 1", "Carico generatore 1"),
    ("AD_P_ENG2_N2_NEED", "DK", "triebwerke", "%", 1, 1.0, "N2 Triebwerk 2", "N2 engine 2", "N2 motore 2"),
    ("AD_P_ENG2_EGT_NEED", "DK", "triebwerke", "°C", 0, 1.0, "Abgastemperatur 2", "EGT engine 2", "EGT motore 2"),
    ("AD_FE_OILPRESS2", "DK", "triebwerke", "psi", 0, 1.0, "Öldruck 2", "Oil pressure 2", "Pressione olio 2"),
    ("AD_FE_OILTEMP2", "DK", "triebwerke", "°C", 0, 1.0, "Öltemperatur 2", "Oil temperature 2", "Temperatura olio 2"),
    ("AD_FE_OILQTY2", "DK", "triebwerke", "qt", 0, 1.0, "Ölmenge 2", "Oil quantity 2", "Quantità olio 2"),
    ("AD_FE_ENGVIB2", "DK", "triebwerke", "", 1, 1.0, "Vibration 2", "Vibration 2", "Vibrazione 2"),
    ("AD_FE_HYDROPRES2", "DK", "systeme", "psi", -2, 1.0, "Hydraulikdruck 2", "Hydraulic pressure 2", "Pressione idraulica 2"),
    ("AD_FE_HYDROQTY2", "DK", "systeme", "gal", 1, 1.0, "Hydraulikmenge 2", "Hydraulic quantity 2", "Quantità idraulica 2"),
    ("AD_FE_GEN2ACLOAD", "DK", "systeme", "%", 0, 1.0, "Generatorlast 2", "Generator load 2", "Carico generatore 2"),
    ("AD_P_ENG3_N2_NEED", "DK", "triebwerke", "%", 1, 1.0, "N2 Triebwerk 3", "N2 engine 3", "N2 motore 3"),
    ("AD_P_ENG3_EGT_NEED", "DK", "triebwerke", "°C", 0, 1.0, "Abgastemperatur 3", "EGT engine 3", "EGT motore 3"),
    ("AD_FE_OILPRESS3", "DK", "triebwerke", "psi", 0, 1.0, "Öldruck 3", "Oil pressure 3", "Pressione olio 3"),
    ("AD_FE_OILTEMP3", "DK", "triebwerke", "°C", 0, 1.0, "Öltemperatur 3", "Oil temperature 3", "Temperatura olio 3"),
    ("AD_FE_OILQTY3", "DK", "triebwerke", "qt", 0, 1.0, "Ölmenge 3", "Oil quantity 3", "Quantità olio 3"),
    ("AD_FE_ENGVIB3", "DK", "triebwerke", "", 1, 1.0, "Vibration 3", "Vibration 3", "Vibrazione 3"),
    ("AD_FE_HYDROPRES3", "DK", "systeme", "psi", -2, 1.0, "Hydraulikdruck 3", "Hydraulic pressure 3", "Pressione idraulica 3"),
    ("AD_FE_HYDROQTY3", "DK", "systeme", "gal", 1, 1.0, "Hydraulikmenge 3", "Hydraulic quantity 3", "Quantità idraulica 3"),
    ("AD_FE_GEN3ACLOAD", "DK", "systeme", "%", 0, 1.0, "Generatorlast 3", "Generator load 3", "Carico generatore 3"),
    ("AD_FE_APUTEMP", "DK", "systeme", "°C", 0, 1.0, "APU-Abgastemperatur", "APU EGT", "EGT APU"),
    ("AD_FE_CABINALT", "DK", "systeme", "ft", -2, 100.0, "Kabinenhöhe", "Cabin altitude", "Quota cabina"),
    ("AD_FE_CABINALTVSI", "DK", "systeme", "ft/min", -1, 1.0, "Kabinen-Steigrate", "Cabin rate", "Variazione quota cabina"),
    ("AD_FE_PRESS_ALTSET", "DK", "systeme", "ft", 0, 100.0, "Gewählte Kabinenhöhe", "Selected cabin altitude", "Quota cabina selezionata"),
    ("AD_FE_BRAKETEMP", "DK", "fahrwerk", "°C", 0, 1.0, "Bremstemperatur (Anzeige)", "Brake temperature (gauge)", "Temperatura freni (indicatore)"),
    ("AD_FLAP_HANDLE_COMMANDED_POSITION", "DKM", "steuerung", "°", 0, 1.0, "Klappenhebel", "Flap handle", "Leva flap"),
    ("AD_TO_FLAP_SETTING", "DKM", "steuerung", "°", 1, 1.0, "Startklappen (Wählrad)", "Takeoff flaps (dial)", "Flap decollo (selettore)"),
    ("AD_L_FLAP_POS", "DK", "steuerung", "°", 0, 1.0, "Klappen links", "Flaps left", "Flap sinistro"),
    ("AD_R_FLAP_POS", "DK", "steuerung", "°", 0, 1.0, "Klappen rechts", "Flaps right", "Flap destro"),
    ("AD_SPOILER_HANDLE_COMMANDED_POSITION", "DKM", "steuerung", "%", 0, 1.0, "Spoilerhebel", "Spoiler lever", "Leva spoiler"),
    ("AD_STAB_POS", "DKM", "steuerung", "°", 1, 1.0, "Höhenleitwerk", "Stabilizer", "Stabilizzatore"),
    ("AD_AIL_TRIM_DEGREES", "DKM", "steuerung", "", 1, 1.0, "Querrudertrimmung", "Aileron trim", "Trim alettoni"),
    ("AD_RUD_TRIM_DEGREES", "DKM", "steuerung", "", 1, 1.0, "Seitenrudertrimmung", "Rudder trim", "Trim timone"),
    ("AD_P_RADKNOB", "DK", "anflug", "ft", 0, 1.0, "Entscheidungshöhe (DH)", "Decision height (DH)", "Altezza di decisione (DH)"),
    ("AD_P_BUG1", "DK", "anflug", "kt", 0, 1.0, "Fahrtmarke 1", "Airspeed bug 1", "Riferimento velocità 1"),
    ("AD_P_BUG2", "DK", "anflug", "kt", 0, 1.0, "Fahrtmarke 2", "Airspeed bug 2", "Riferimento velocità 2"),
    ("AD_P_BUG3", "DK", "anflug", "kt", 0, 1.0, "Fahrtmarke 3", "Airspeed bug 3", "Riferimento velocità 3"),
    ("AD_P_BUG4", "DK", "anflug", "kt", 0, 1.0, "Fahrtmarke 4", "Airspeed bug 4", "Riferimento velocità 4"),
    ("AD_P_BUG5", "DK", "anflug", "kt", 0, 1.0, "Fahrtmarke 5", "Airspeed bug 5", "Riferimento velocità 5"),
];

/// 1:1 angezeigte Schalter und Lampen: ungleich 0 ist an.
const SCHALTER: &[Schalter] = &[
    ("AD_P_AP1_E", "DK", "autopilot", "Autopilot 1: Warnlampe rot", "Autopilot 1 red warning light", "Autopilota 1: spia rossa"),
    ("AD_P_ATS1_E", "DK", "autopilot", "Autothrottle 1: Warnlampe rot", "Autothrottle 1 red warning light", "Autothrottle 1: spia rossa"),
    ("AD_P_AP2_E", "DK", "autopilot", "Autopilot 2: Warnlampe rot", "Autopilot 2 red warning light", "Autopilota 2: spia rossa"),
    ("AD_P_ATS2_E", "DK", "autopilot", "Autothrottle 2: Warnlampe rot", "Autothrottle 2 red warning light", "Autothrottle 2: spia rossa"),
    ("AD_P_FLIGHTDIR", "DK", "autopilot", "Flight Director Kapitän", "Captain flight director", "Flight director comandante"),
    ("AD_C_FLIGHTDIR", "DK", "autopilot", "Flight Director Copilot", "First officer flight director", "Flight director copilota"),
    ("AD_P_TURB_AP", "DK", "autopilot", "Turbulenzmodus", "Turbulence mode", "Modo turbolenza"),
    ("AD_P_APOUTTRIM1_E", "DK", "autopilot", "Autopilot nicht ausgetrimmt", "Autopilot out of trim", "Autopilota fuori trim"),
    ("AD_P_ALTLT_E", "DK", "autopilot", "Höhenwarnlicht", "Altitude alert light", "Spia avviso quota"),
    ("AD_DUALLANDSELECTED_E", "D", "anflug", "DUAL LAND gewählt", "DUAL LAND selected", "DUAL LAND selezionato"),
    ("AD_P_GPWS1_E", "DK", "anflug", "GPWS-Warnung", "GPWS warning", "Avviso GPWS"),
    ("AD_P_BELOWGS1_E", "DK", "anflug", "Unter dem Gleitweg", "Below glideslope", "Sotto il sentiero"),
    ("AD_P_WINDSH1_E", "DK", "anflug", "Windscherung", "Windshear", "Windshear"),
    ("AD_GND_POWER_STEEPAPPR", "DK", "anflug", "Steilanflug", "Steep approach", "Avvicinamento ripido"),
    ("AD_P_SLATTO_E", "DK", "steuerung", "Vorflügel in Startstellung", "Slats takeoff", "Slat decollo"),
    ("AD_P_SLATLAND_E", "DK", "steuerung", "Vorflügel in Landestellung", "Slats land", "Slat atterraggio"),
    ("AD_P_SLATDISAGREE_E", "DK", "steuerung", "Vorflügel folgen dem Hebel nicht", "Slats disagree", "Slat in disaccordo"),
    ("AD_FLAPDISAGREE", "DK", "steuerung", "Klappen ungleich", "Flaps disagree", "Flap in disaccordo"),
    ("AERO_SPOILER_AUTO_DEPLOY", "DKM", "steuerung", "Spoiler automatisch ausgefahren", "Spoilers auto deployed", "Spoiler estesi automaticamente"),
    ("AD_O_AUTOSPOILNO_E", "DK", "steuerung", "Spoilerautomatik gestört", "Auto spoiler inoperative", "Spoiler automatici inoperativi"),
    ("AD_ANTI_SKID_ARM", "DKM", "fahrwerk", "Anti-Skid scharf", "Anti-skid armed", "Antiskid armato"),
    ("AD_O_PARKBRAKEON_E", "DK", "fahrwerk", "Lampe Parkbremse", "Parking brake light", "Spia freno di stazionamento"),
    ("AD_APUPWRAVAIL_E", "DK", "systeme", "APU-Strom verfügbar", "APU power available", "Alimentazione APU disponibile"),
    ("AD_EXTPWRUSE_E", "DK", "systeme", "Bodenstrom in Benutzung", "External power in use", "Alimentazione esterna in uso"),
    ("AD_ADG_HANDLE", "DKM", "systeme", "Notturbine (ADG) ausgefahren", "ADG deployed", "ADG estesa"),
    ("AD_WINGANTICEL_E", "DK", "systeme", "Flügelenteisung links (Lampe)", "Left wing anti-ice light", "Spia antighiaccio ala sinistra"),
    ("AD_WINGANTICER_E", "DK", "systeme", "Flügelenteisung rechts (Lampe)", "Right wing anti-ice light", "Spia antighiaccio ala destra"),
    ("AD_O_PITOTHEATINOP_E", "DK", "systeme", "Sondenheizung aus oder gestört", "Pitot heat inoperative", "Riscaldamento pitot inoperativo"),
    ("AD_O_APUFIRE_E", "DK", "systeme", "Feuer APU", "APU fire", "Incendio APU"),
    ("AD_FWDCGOFIRE_E", "D", "systeme", "Feuer Frachtraum vorn", "Forward cargo fire", "Incendio stiva anteriore"),
    ("AD_AFTCGOFIRE_E", "D", "systeme", "Feuer Frachtraum hinten", "Aft cargo fire", "Incendio stiva posteriore"),
    ("AD_O_ENG1FIREHANDLE_E", "DKM", "triebwerke", "Feuer Triebwerk 1", "Engine 1 fire", "Incendio motore 1"),
    ("AD_O_ENG1OILPRESS_E", "DK", "triebwerke", "Öldruck niedrig 1", "Low oil pressure 1", "Bassa pressione olio 1"),
    ("AD_REVUL1_E", "DK", "triebwerke", "Umkehrschub entriegelt 1", "Reverser unlocked 1", "Inversore sbloccato 1"),
    ("AD_REVTHR1_E", "DK", "triebwerke", "Umkehrschub ausgefahren 1", "Reverse thrust 1", "Spinta inversa 1"),
    ("AD_START1_E", "DK", "triebwerke", "Anlasser 1", "Starter 1", "Avviatore 1"),
    ("AD_GEN1OFF_E", "DK", "systeme", "Generator 1 aus", "Generator 1 off", "Generatore 1 spento"),
    ("AD_ACBUS1OFF_E", "DK", "systeme", "AC-Schiene 1 stromlos", "AC bus 1 off", "Barra AC 1 senza corrente"),
    ("AD_PACK1OFF_E", "DK", "systeme", "Klimaanlage 1 aus", "Pack 1 off", "Pack 1 spento"),
    ("AD_O_ENG2FIREHANDLE_E", "DKM", "triebwerke", "Feuer Triebwerk 2", "Engine 2 fire", "Incendio motore 2"),
    ("AD_O_ENG2OILPRESS_E", "DK", "triebwerke", "Öldruck niedrig 2", "Low oil pressure 2", "Bassa pressione olio 2"),
    ("AD_REVUL2_E", "DK", "triebwerke", "Umkehrschub entriegelt 2", "Reverser unlocked 2", "Inversore sbloccato 2"),
    ("AD_REVTHR2_E", "DK", "triebwerke", "Umkehrschub ausgefahren 2", "Reverse thrust 2", "Spinta inversa 2"),
    ("AD_START2_E", "DK", "triebwerke", "Anlasser 2", "Starter 2", "Avviatore 2"),
    ("AD_GEN2OFF_E", "DK", "systeme", "Generator 2 aus", "Generator 2 off", "Generatore 2 spento"),
    ("AD_ACBUS2OFF_E", "DK", "systeme", "AC-Schiene 2 stromlos", "AC bus 2 off", "Barra AC 2 senza corrente"),
    ("AD_PACK2OFF_E", "D", "systeme", "Klimaanlage 2 aus", "Pack 2 off", "Pack 2 spento"),
    ("AD_O_ENG3FIREHANDLE_E", "DKM", "triebwerke", "Feuer Triebwerk 3", "Engine 3 fire", "Incendio motore 3"),
    ("AD_O_ENG3OILPRESS_E", "DK", "triebwerke", "Öldruck niedrig 3", "Low oil pressure 3", "Bassa pressione olio 3"),
    ("AD_REVUL3_E", "DK", "triebwerke", "Umkehrschub entriegelt 3", "Reverser unlocked 3", "Inversore sbloccato 3"),
    ("AD_REVTHR3_E", "DK", "triebwerke", "Umkehrschub ausgefahren 3", "Reverse thrust 3", "Spinta inversa 3"),
    ("AD_START3_E", "DK", "triebwerke", "Anlasser 3", "Starter 3", "Avviatore 3"),
    ("AD_GEN3OFF_E", "DK", "systeme", "Generator 3 aus", "Generator 3 off", "Generatore 3 spento"),
    ("AD_ACBUS3OFF_E", "DK", "systeme", "AC-Schiene 3 stromlos", "AC bus 3 off", "Barra AC 3 senza corrente"),
    ("AD_PACK3OFF_E", "DK", "systeme", "Klimaanlage 3 aus", "Pack 3 off", "Pack 3 spento"),
];

/// Lampen „Tuer offen“ auf der Tafel des Flugingenieurs.
const TUEREN: &[(&str, &str)] = &[
    ("AD_FELFWDDR_E", "L FWD"),
    ("AD_FELMIDDR_E", "L MID"),
    ("AD_FELOVRWGDR_E", "L OVWG"),
    ("AD_FELAFTDR_E", "L AFT"),
    ("AD_FERFWDDR_E", "R FWD"),
    ("AD_FERMIDDR_E", "R MID"),
    ("AD_FEROVRWGDR_E", "R OVWG"),
    ("AD_FERAFTDR_E", "R AFT"),
    ("AD_FECGODRA_E", "CARGO A"),
    ("AD_FECGODRB_E", "CARGO B"),
];

/// Berechnete Anzeigen: Kennung, Art, Gruppe, Einheit, Stellen, de, en, it.
type Eigen = (&'static str, AnzeigeArt, &'static str, &'static str, u8, &'static str, &'static str, &'static str);
const EIGENE: &[Eigen] = &[
    ("dc10_ap", AnzeigeArt::Text, "autopilot", "", 0, "Autopilothebel (1 / 2)", "Autopilot levers (1 / 2)", "Leve autopilota (1 / 2)"),
    ("dc10_ats", AnzeigeArt::Text, "autopilot", "", 0, "Autothrottle-Hebel (1 / 2)", "Autothrottle levers (1 / 2)", "Leve autothrottle (1 / 2)"),
    ("dc10_bank", AnzeigeArt::Zahl, "autopilot", "°", 0, "Querlagegrenze", "Bank limit", "Limite di rollio"),
    ("dc10_schub", AnzeigeArt::Text, "triebwerke", "", 0, "Schubstufe", "Thrust rating", "Regime di spinta"),
    ("dc10_n1_1", AnzeigeArt::Zahl, "triebwerke", "%", 1, "N1 Triebwerk 1", "N1 engine 1", "N1 motore 1"),
    ("dc10_n1_2", AnzeigeArt::Zahl, "triebwerke", "%", 1, "N1 Triebwerk 2", "N1 engine 2", "N1 motore 2"),
    ("dc10_n1_3", AnzeigeArt::Zahl, "triebwerke", "%", 1, "N1 Triebwerk 3", "N1 engine 3", "N1 motore 3"),
    ("dc10_zuendung", AnzeigeArt::Text, "triebwerke", "", 0, "Zündung", "Ignition", "Accensione"),
    ("dc10_autobrake", AnzeigeArt::Text, "fahrwerk", "", 0, "Autobrake-Wähler", "Autobrake selector", "Selettore autobrake"),
    ("dc10_tueren", AnzeigeArt::Text, "systeme", "", 0, "Offene Türen", "Open doors", "Porte aperte"),
    ("dc10_landelichter", AnzeigeArt::Text, "systeme", "", 0, "Landescheinwerfer (L / R)", "Landing lights (L / R)", "Luci atterraggio (L / R)"),
    ("dc10_buglicht", AnzeigeArt::Text, "systeme", "", 0, "Buglicht", "Nose lights", "Luci anteriori"),
    ("dc10_notlicht", AnzeigeArt::Text, "systeme", "", 0, "Notbeleuchtung", "Emergency lights", "Luci di emergenza"),
    ("dc10_gierdaempfer", AnzeigeArt::Zahl, "steuerung", "", 0, "Gierdämpfer an (von 4)", "Yaw dampers on (of 4)", "Smorzatori d'imbardata attivi (su 4)"),
];

#[derive(Clone, Copy, PartialEq)]
enum Cockpit {
    Dc10,
    Kc10,
    Md10,
}

impl Cockpit {
    fn buchstabe(self) -> char {
        match self {
            Cockpit::Dc10 => 'D',
            Cockpit::Kc10 => 'K',
            Cockpit::Md10 => 'M',
        }
    }
}

fn lv(kurz: &str) -> String {
    format!("L:{kurz}")
}

fn kennung(kurz: &str) -> String {
    format!("dc10_{}", kurz.to_lowercase())
}

fn quellen() -> Vec<Quelle> {
    let gezeigt = ZAHLEN.iter().map(|z| z.0).chain(SCHALTER.iter().map(|s| s.0));
    let tueren = TUEREN.iter().map(|t| t.0);
    NUR_GELESEN.iter().copied().chain(gezeigt).chain(tueren).map(|n| lvar(&lv(n))).collect()
}

fn anzeigen() -> Vec<Anzeige> {
    let zahl = |z: &Zahl| anzeige(&kennung(z.0), AnzeigeArt::Zahl, z.2, z.3, z.4.max(0) as u8, z.6, z.7, z.8);
    let schalter = |s: &Schalter| anzeige(&kennung(s.0), AnzeigeArt::Schalter, s.2, "", 0, s.3, s.4, s.5);
    let eigen = |e: &Eigen| anzeige(e.0, e.1, e.2, e.3, e.4, e.5, e.6, e.7);
    ZAHLEN.iter().map(zahl).chain(SCHALTER.iter().map(schalter)).chain(EIGENE.iter().map(eigen)).collect()
}

/// Jeder Takt steht im Flug-Log: nur so genau wie das Instrument.
fn runden(v: f64, stellen: i8) -> f64 {
    let m = 10f64.powi(i32::from(stellen));
    (v * m).round() / m
}

fn stufe(t: &mut Takt, kurz: &str) -> Option<i64> {
    t.z(&lv(kurz)).map(|v| v.round() as i64)
}

fn an(t: &mut Takt, kurz: &str) -> Option<bool> {
    t.an(&lv(kurz))
}

fn wahl(n: Option<i64>, namen: &[&'static str]) -> Option<&'static str> {
    n.and_then(|n| usize::try_from(n).ok()).and_then(|n| namen.get(n).copied())
}

fn zeige_text(t: &mut Takt, id: &str, text: Option<String>) {
    t.zeige(id, text.map(Wert::Text));
}

fn paar(a: Option<&str>, b: Option<&str>) -> Option<String> {
    Some(format!("{} / {}", a?, b?))
}

fn cockpit(t: &mut Takt) -> Cockpit {
    let titel = |teil: &str| titel_hat(&t.ein.flugzeug, &[teil]);
    let (md, kc) = (titel("md-10"), titel("kc-10"));
    if md || an(t, "INF_FAMILY_MD10") == Some(true) {
        Cockpit::Md10
    } else if kc || an(t, "INF_FAMILY_KC10") == Some(true) {
        Cockpit::Kc10
    } else {
        Cockpit::Dc10
    }
}

/// Autopilot und Vorwahl. Die Lampen AP/ATS am Instrumentenbrett sind Warnlampen
/// (Handbuch: „not engage buttons“); ob der Autopilot fliegt, sagen die Hebel.
fn autopilot(t: &mut Takt, c: Cockpit) {
    let felder = ["autopilot_master", "autopilot_heading", "autopilot_nav", "autopilot_approach", "autopilot_altitude"];
    for feld in felder {
        t.setze(feld, None::<bool>);
    }
    for feld in ["fcu_selected_altitude_ft", "fcu_selected_heading_deg", "fcu_selected_speed_kt", "fcu_selected_vs_fpm"] {
        t.setze(feld, None::<i64>);
    }
    t.setze("autothrottle_on", None::<bool>);
    if c == Cockpit::Md10 {
        return;
    }
    let hebel = ["AD_P_AUTOP", "AD_C_AUTOP"].map(|n| stufe(t, n));
    if hebel.iter().all(Option::is_some) {
        // CWS haelt nur die Lage, gesteuert wird von Hand.
        t.setze("autopilot_master", Some(hebel.contains(&Some(2))));
    }
    let name = hebel.map(|h| wahl(h, &["OFF", "CWS", "CMD"]));
    zeige_text(t, "dc10_ap", paar(name[0], name[1]));

    let ats = ["AD_AP_ATS1", "AD_AP_ATS2"].map(|n| an(t, n));
    if let [Some(a), Some(b)] = ats {
        t.setze("autothrottle_on", Some(a || b));
    }
    let name = ats.map(|a| a.map(|a| if a { "ON" } else { "OFF" }));
    zeige_text(t, "dc10_ats", paar(name[0], name[1]));

    for (feld, quelle) in [
        ("fcu_selected_altitude_ft", "AD_AP_ALT"),
        ("fcu_selected_heading_deg", "AD_AP_HDG"),
        ("fcu_selected_speed_kt", "AD_AP_SPD"),
        ("fcu_selected_vs_fpm", "AD_AP_VSI"),
    ] {
        let wert = stufe(t, quelle);
        t.setze(feld, wert);
    }
    let bank = t.z("L:AD_AP_BANK").map(|b| Wert::Zahl(runden((b + 1.0) * 5.0, 0)));
    t.zeige("dc10_bank", bank);
}

fn triebwerke(t: &mut Takt, c: Cockpit) {
    if c == Cockpit::Md10 {
        return;
    }
    let zweite = an(t, "AD_TRC_PARAM") == Some(true);
    let schub = match stufe(t, "AD_P_THRUST_MODE") {
        Some(1) => Some("T/O"),
        Some(2) => Some(if zweite { "ALTN T/O" } else { "T/O FLEX" }),
        Some(3) => Some("G/A"),
        Some(4) => Some("MCT"),
        Some(5) => Some("CLIMB"),
        Some(6) => Some(if zweite { "ALTN CLIMB" } else { "CRUISE" }),
        _ => None,
    };
    zeige_text(t, "dc10_schub", schub.map(Into::into));
    // Die -40 kann auf dieselben Instrumente EPR legen.
    if an(t, "AD_P_ENG_EPR_STACK") == Some(false) {
        for i in 1..=3 {
            let n1 = t.z(&format!("L:AD_P_ENG{i}_N1_NEED")).map(|v| Wert::Zahl(runden(v, 1)));
            t.zeige(&format!("dc10_n1_{i}"), n1);
        }
    }
    let zuendung = wahl(stufe(t, "AD_IGNITION_SW"), &["CONT A", "START A", "OFF", "START B", "CONT B"]);
    zeige_text(t, "dc10_zuendung", zuendung.map(Into::into));
}

/// Klappenhebel in Grad auf dieselbe Skala wie `FLAPS HANDLE INDEX` / 5
/// (flight_model.cfg: 0, 0 mit Vorfluegeln, 15, 22, 35, 50).
fn klappen(t: &mut Takt) {
    let Some(grad) = t.z("L:AD_FLAP_HANDLE_COMMANDED_POSITION") else { return };
    let vorfluegel = t.z("L:AD_SLAT_HANDLE_COMMANDED_POSITION").unwrap_or(0.0) > 0.5;
    let raste = if grad < 0.5 {
        f64::from(u8::from(vorfluegel))
    } else {
        let stufen = [0.0, 15.0, 22.0, 35.0, 50.0];
        let i = (1..stufen.len()).find(|i| grad <= stufen[*i]).unwrap_or(4);
        let anteil = (grad.min(50.0) - stufen[i - 1]) / (stufen[i] - stufen[i - 1]);
        i as f64 + anteil
    };
    t.setze("flaps_position", Some(raste / 5.0));
    // Die Startklappen sind frei waehlbar (1 bis 25 Grad). Dafuer steht Stufe 2
    // („T/O“); eine Gradzahl bekommt nur, was sie wirklich hat.
    let index = if (0.5..28.5).contains(&grad) && (grad - 22.0).abs() > 0.5 { 2 } else { raste.round() as u64 };
    t.setze("flap_handle_index", Some(index));
    t.setze("flap_num_positions", Some(5u64));
}

fn bremsen(t: &mut Takt, c: Cockpit) {
    // Der Hebel gilt, sobald er einmal gezogen war; bis dahin der Simulator.
    let hebel = t.nach_einmal_an("L:AD_PARKING_BRAKE").map(|v| v != 0.0);
    t.setze_wenn("parking_brake", hebel);

    let scharf = an(t, "AD_SPOILER_ARM");
    t.setze("spoilers_armed", scharf);

    // Nur die DC-10 hat eine Autobrake, und mit PMS faellt ihr Panel weg.
    let hat = c == Cockpit::Dc10 && an(t, "INF_PMS_ON_ACTIVE") == Some(false);
    let waehler = if hat { stufe(t, "DC_AUTO_BRAKES") } else { None };
    let waehler = wahl(waehler, &["RTO", "OFF", "MIN", "MED", "MAX"]);
    let scharf = an(t, "DC_AUTO_BRAKES_ARM") == Some(true);
    t.setze("autobrake", waehler.map(|w| if scharf { w } else { "OFF" }));
    let text = waehler.map(|w| format!("{w} ({})", if scharf { "ARM" } else { "DISARM" }));
    zeige_text(t, "dc10_autobrake", text);
}

fn kabine(t: &mut Takt, c: Cockpit) {
    let (gurte, rauchen) = match c {
        // Die DC-10 hat nur AUS und AN, die anderen auch AUTO.
        Cockpit::Dc10 => (an(t, "AD_SEATBELT").map(|a| if a { 2 } else { 0 }), stufe(t, "AD_NOSMOKE")),
        Cockpit::Kc10 => (stufe(t, "AD_SEATBELTS"), stufe(t, "AD_NOSMOKE")),
        Cockpit::Md10 => (stufe(t, "AD_SEATBELTS_ALRT"), stufe(t, "AD_NO_SMOKE_ALRT")),
    };
    t.setze("seatbelts_sign", gurte.filter(|s| (0..=2).contains(s)));
    t.setze("no_smoking_sign", rauchen.filter(|s| (0..=2).contains(s)));
}

fn systeme(t: &mut Takt, c: Cockpit) {
    let drehzahl = t.z("L:AERO_APU_N2").map(|v| runden(v, 0) as f32);
    let schalter = if c == Cockpit::Md10 {
        drehzahl.map(|d| d > 5.0)
    } else {
        stufe(t, "AD_FE_APUSTART").map(|s| s >= 1)
    };
    t.setze("apu_switch", schalter);
    t.setze("apu_pct_rpm", drehzahl);
    t.setze("apu_running", apu_laeuft(schalter, drehzahl));

    let batterie = an(t, "AD_FE_BAT");
    t.setze("battery_master", batterie);
    let triebwerke = ["AD_ANTI_ICE_ENG1", "AD_ANTI_ICE_ENG2", "AD_ANTI_ICE_ENG3"].map(|n| an(t, n));
    let eis = triebwerke.iter().all(Option::is_some).then(|| triebwerke.contains(&Some(true)));
    t.setze("engine_anti_ice", eis);

    let alt = c != Cockpit::Md10;
    // Bei OFF heizt keine Sonde, in jeder anderen Stellung alle.
    let sonden = if alt { stufe(t, "AD_METERSEL").map(|s| s != 0) } else { None };
    t.setze("pitot_heat", sonden);
    let fluegel = if alt { stufe(t, "AD_FE_WINGANTICE").map(|s| s == 2) } else { None };
    t.setze("wing_anti_ice", fluegel);
    for (feld, quelle) in [
        ("master_warning", "AD_P_MASTWARNRESET1_E"),
        ("master_caution", "AD_P_MASTCAUTRESET1_E"),
        ("cabin_altitude_warning", "AD_O_CABINALT_E"),
    ] {
        let lampe = if alt { an(t, quelle) } else { None };
        t.setze(feld, lampe);
    }
}

fn transponder(t: &mut Takt, c: Cockpit) {
    let neu = an(t, "INF_XPDR_DIGITAL_ACTIVE") == Some(true);
    let alt = an(t, "INF_XPDR_ANALOG_ACTIVE") == Some(true);
    let stellung = if c != Cockpit::Dc10 {
        None
    } else if neu {
        wahl(stufe(t, "AD_TRANS_NEW_MODE"), &["STBY", "ALT-OFF", "ALT", "TA", "TA-RA"])
    } else if alt {
        // Der alte Transponder kennt STBY, A und B und einen Hoehenschalter.
        let hoehe = an(t, "AD_TRANS_OLD_ALTRPTS") == Some(true);
        stufe(t, "AD_TRANS_OLD_MODE").map(|m| if m == 0 { "STBY" } else if hoehe { "ALT" } else { "ALT-OFF" })
    } else {
        None
    };
    t.setze("xpdr_mode_label", stellung);
}

fn uebrige_anzeigen(t: &mut Takt, c: Cockpit) {
    for z in ZAHLEN.iter().filter(|z| z.1.contains(c.buchstabe())) {
        let w = t.z(&lv(z.0)).map(|v| Wert::Zahl(runden(v * z.5, z.4)));
        t.zeige(&kennung(z.0), w);
    }
    for s in SCHALTER.iter().filter(|s| s.1.contains(c.buchstabe())) {
        let w = an(t, s.0).map(Wert::Schalter);
        t.zeige(&kennung(s.0), w);
    }
    let lande = ["OFF", "EXTEND", "ON"];
    if c != Cockpit::Md10 {
        let licht = ["AD_LDG_LT_L_POS", "AD_LDG_LT_R_POS"].map(|n| wahl(stufe(t, n), &lande));
        zeige_text(t, "dc10_landelichter", paar(licht[0], licht[1]));
        let bug = wahl(stufe(t, "AD_NOSE_LT_POS"), &["OFF", "TAXI", "TAXI + LAND"]);
        zeige_text(t, "dc10_buglicht", bug.map(Into::into));
        let an_bord = ["AD_YD_A_UPPER", "AD_YD_B_UPPER", "AD_YD_A_LOWER", "AD_YD_B_LOWER"].map(|n| an(t, n));
        let gier = an_bord.iter().all(Option::is_some).then(|| an_bord.iter().filter(|a| **a == Some(true)).count());
        t.zeige("dc10_gierdaempfer", gier.map(|n| Wert::Zahl(n as f64)));
        let offen: Vec<Option<bool>> = TUEREN.iter().map(|d| an(t, d.0)).collect();
        if offen.iter().all(Option::is_some) {
            let namen = TUEREN.iter().zip(&offen).filter(|(_, o)| **o == Some(true)).map(|(d, _)| d.1);
            zeige_text(t, "dc10_tueren", Some(namen.collect::<Vec<_>>().join(", ")));
        }
    }
    let notlicht = wahl(stufe(t, "AD_EMER_LTS"), &["OFF", "ARM", "ON"]);
    zeige_text(t, "dc10_notlicht", notlicht.map(Into::into));
}

pub const DC10: Regel = Regel {
    name: "Aero Dynamics DC-10",
    passt: |e: &Eingabe| {
        let f = &e.flugzeug;
        let titel = titel_hat(f, &["aero dynamics", "dc-10"]) || titel_hat(f, &["aero dynamics", "md-10"]);
        ist_msfs(e) && (titel || pfad_hat(f, "aerodynamics-dc10") || pfad_hat(f, "dc10/presets/aero_dynamics"))
    },
    quellen,
    braucht: &[],
    anzeigen,
    rechnen: |t| {
        // ATC MODEL ist je Variante „DC30L“, „KC10A“, „MD10N“ …; ohne das
        // passt keine Buchung, und Grenzwerte und Klappenraster fehlen.
        t.setze("aircraft_icao", Some("DC10"));
        if t.an(BEREIT) != Some(true) {
            return;
        }
        let c = cockpit(t);
        autopilot(t, c);
        triebwerke(t, c);
        klappen(t);
        bremsen(t, c);
        kabine(t, c);
        systeme(t, c);
        transponder(t, c);
        uebrige_anzeigen(t, c);
    },
};
