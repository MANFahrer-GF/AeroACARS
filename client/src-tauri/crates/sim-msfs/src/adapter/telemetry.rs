//! Static SimVar list + byte-level parser for the data block
//! SimConnect sends back per `SIMCONNECT_RECV_SIMOBJECT_DATA`.
//!
//! Each entry in [`TELEMETRY_FIELDS`] is added in order to the data
//! definition; the parser reads the same order at fixed offsets. The
//! whole point of this module is that **a single rejected SimVar can
//! never shift another field's position** — every field knows its
//! width and we walk the buffer step by step. If a SimVar is rejected
//! by SimConnect, the data block is shorter than expected and `parse`
//! either returns the value or [`f64::NAN`] / `0` for the missing
//! tail; nothing prior shifts.

use chrono::Utc;
use sim_core::{AircraftProfile, CockpitRohwerte, EngineSignals, SimSnapshot, Simulator};

const KG_PER_LB: f64 = 0.453_592_37;

#[derive(Debug, Clone, Copy)]
pub enum FieldKind {
    /// 8-byte IEEE 754.
    Float64,
    /// 4-byte signed integer (SimConnect bool is INT32).
    Int32,
    /// 256-byte fixed buffer, NUL-terminated.
    String256,
}

impl FieldKind {
    pub fn size(self) -> usize {
        match self {
            FieldKind::Float64 => 8,
            FieldKind::Int32 => 4,
            FieldKind::String256 => 256,
        }
    }
}

/// Static description of one telemetry field.
#[derive(Debug, Clone, Copy)]
pub struct TelemetryField {
    pub name: &'static str,
    pub unit: &'static str,
    pub kind: FieldKind,
}

/// Order matters: this is exactly the order in which SimConnect will
/// pack the bytes for us.
pub const TELEMETRY_FIELDS: &[TelemetryField] = &[
    // ---- Identity ----
    F::str("TITLE", ""),
    F::str("ATC MODEL", ""),
    F::str("ATC ID", ""),
    // ---- Position ----
    F::f64("PLANE LATITUDE", "degrees"),
    F::f64("PLANE LONGITUDE", "degrees"),
    F::f64("PLANE ALTITUDE", "feet"),
    F::f64("PLANE ALT ABOVE GROUND", "feet"),
    // v0.7.17 (B-003): zusaetzliche Altitude-SimVars um den bekannten
    // MSFS-Altimetrie-Bug zu diagnostizieren — `PLANE ALTITUDE` ist
    // geometric MSL und divergiert in arktischer Kaelte oder bei
    // hohen ISA-Abweichungen 1-2k ft vom Cockpit-PFD-Reading. Mode-C-
    // Transponder + VATSIM nutzen pressure altitude.
    //   * INDICATED ALTITUDE: was das Cockpit-PFD zeigt (mit aktuellem
    //     Baro-Setting; in cruise mit STD = pressure altitude)
    //   * PRESSURE ALTITUDE: was Mode-C/VATSIM transmittet (immer STD)
    // Refs: swift-project/pilotclient #169, MSFS DevSupport-Threads.
    F::f64("INDICATED ALTITUDE", "feet"),
    F::f64("PRESSURE ALTITUDE", "feet"),
    // ---- Attitude / motion ----
    F::f64("PLANE HEADING DEGREES TRUE", "degrees"),
    F::f64("PLANE HEADING DEGREES MAGNETIC", "degrees"),
    F::f64("PLANE PITCH DEGREES", "degrees"),
    F::f64("PLANE BANK DEGREES", "degrees"),
    F::f64("VERTICAL SPEED", "feet per minute"),
    // Body-frame velocity. Used at touchdown to derive sideslip /
    // crab natively (atan2(VEL_BODY_X, VEL_BODY_Z) × 180/π) which is
    // what GEES does. Way more accurate than computing track from
    // successive lat/lon.
    F::f64("VELOCITY BODY X", "feet per second"),
    F::f64("VELOCITY BODY Z", "feet per second"),
    // ---- Speeds ----
    F::f64("GROUND VELOCITY", "knots"),
    F::f64("AIRSPEED INDICATED", "knots"),
    F::f64("AIRSPEED TRUE", "knots"),
    F::f64("G FORCE", "GForce"),
    // Koerperfeste Windkomponenten.
    //
    // VORZEICHEN-BEFUND 14.08.2026 (435 Landungen gegen METAR gemessen):
    // `AIRCRAFT WIND X` ist die Komponente des Vektors, in den der Wind
    // WEHT — positiv heisst also „weht nach rechts" und damit „kommt von
    // LINKS", nicht von rechts. Korrelation gegen den METAR-Seitenwind:
    // −0,917 in der bisherigen Lesart, der mittlere Fehler sinkt mit
    // gedrehtem Vorzeichen von 8,5 kt auf 0,75 kt. Die Betraege stimmten
    // immer, nur die Seite war vertauscht — im Flugbericht, in den Notizen
    // und im Cockpit-Display. Umgedreht wird beim Mapping unten.
    //
    // `AIRCRAFT WIND Z` traegt den Rueckenwind positiv; das passt zum
    // Snapshot-Vertrag und wurde in derselben Messung bestaetigt (+0,92).
    F::f64("AIRCRAFT WIND X", "knots"),
    F::f64("AIRCRAFT WIND Z", "knots"),
    // ---- Aircraft state ----
    F::bool("SIM ON GROUND"),
    F::bool("BRAKE PARKING POSITION"),
    F::bool("STALL WARNING"),
    F::bool("OVERSPEED WARNING"),
    // v0.19.x QS: "percent over 100" is SimConnect's distinct 0.0-1.0
    // fraction unit, NOT plain "Percent" (0-100) — matches the 0.0=up/
    // 1.0=down scale gear_position is documented and consumed at
    // (sim-core::SimSnapshot::gear_position; lib.rs's >= 0.99 / >= 0.5
    // gates). Confirmed correct, not a unit bug — noted explicitly
    // since a backlog item once suspected it was.
    F::f64("GEAR POSITION", "percent over 100"),
    F::f64("FLAPS HANDLE PERCENT", "percent over 100"),
    F::bool("GENERAL ENG COMBUSTION:1"),
    F::bool("GENERAL ENG COMBUSTION:2"),
    F::bool("GENERAL ENG COMBUSTION:3"),
    F::bool("GENERAL ENG COMBUSTION:4"),
    // v0.13.17: N1 je Triebwerk als Fallback-Signal fuer engines_running.
    // Hintergrund: manche Addons (iniBuilds/Aerosoft A340-600, MSFS 2024)
    // liefern `GENERAL ENG COMBUSTION:N` konstant 0 obwohl die Triebwerke
    // laufen — die Phase-FSM blieb dadurch den ganzen Flug in Pushback
    // haengen (kein Touchdown/Score, PIREP ohne Landedaten — Live-Befund
    // IRM1140/IBE778, 2026-06-03). N1 ist eine Standard-SimVar und bleibt
    // bei diesen Addons gueltig. Wirkt addon-agnostisch.
    //
    // Einheit (16.09.2026): "Percent" liefert laut MSFS-SDK 0-100
    // (Simulation Variable Units: "percent — Normally a value between 0
    // and 100"; 0-1 waere "percent over 100"), SimConnect rechnet in die
    // angeforderte Einheit um. Die fruehere Ablesung "laufend ~0.66" kam
    // aus dem App-Inspektor, der standardmaessig die Einheit "Number"
    // abfragt — daraus entstand die falsche Annahme einer 0-1-Skala.
    // Reihenfolge MUSS mit dem pull_f64!-Block in `from_block`
    // uebereinstimmen (Lockstep).
    //
    // Update 2026-06-10: Root Cause fuer die Aerosoft A346 (ToLiss-Port)
    // ist per WASM-Strings-Analyse BESTAETIGT — das Aircraft treibt die
    // `GENERAL ENG COMBUSTION EX1:N`-Variante statt der plain SimVar.
    // EX1 wird jetzt nativ mitgelesen (siehe Tabellen-Ende) und per
    // Engine mit der plain Combustion geODERt; der N1-Fallback bleibt
    // als letzte Stufe fuer Addons, die KEINE der beiden treiben.
    F::f64("TURB ENG N1:1", "Percent"),
    F::f64("TURB ENG N1:2", "Percent"),
    F::f64("TURB ENG N1:3", "Percent"),
    F::f64("TURB ENG N1:4", "Percent"),
    // ---- Fuel & weight (legacy; EX1 steht in `OPTIONALE_FELDER`) ----
    F::f64("FUEL TOTAL QUANTITY WEIGHT", "pounds"),
    F::f64("TOTAL WEIGHT", "pounds"),
    F::f64("EMPTY WEIGHT", "pounds"),
    // ---- Environment ----
    F::f64("AMBIENT WIND DIRECTION", "degrees"),
    F::f64("AMBIENT WIND VELOCITY", "knots"),
    F::f64("KOHLSMAN SETTING MB", "millibars"),
    F::f64("AMBIENT TEMPERATURE", "celsius"),
    // Total Air Temperature — what an aircraft thermometer measures
    // (TAT > OAT in flight due to compression heating).
    F::f64("TOTAL AIR TEMPERATURE", "celsius"),
    // Mach number — current aircraft Mach. 0..1 transonic, >1 supersonic.
    F::f64("AIRSPEED MACH", "mach"),
    // ---- Avionics (Phase 5 / SU2-safe standard SimVars) ----
    // All wired by Asobo's simulation core regardless of aircraft;
    // Fenix is the documented exception — it bypasses the standard
    // COM/NAV SimVars and uses internal LVars. We surface the raw
    // values here and the snapshot mapping suppresses them for
    // Fenix to avoid the "1024 MHz" QNH-bleed garbage we saw with
    // the old crate.
    F::f64("TRANSPONDER CODE:1", "BCO16"),
    F::f64("COM ACTIVE FREQUENCY:1", "MHz"),
    F::f64("COM ACTIVE FREQUENCY:2", "MHz"),
    F::f64("NAV ACTIVE FREQUENCY:1", "MHz"),
    F::f64("NAV ACTIVE FREQUENCY:2", "MHz"),
    // ---- Exterior lights ----
    F::bool("LIGHT LANDING"),
    F::bool("LIGHT BEACON"),
    F::bool("LIGHT STROBE"),
    F::bool("LIGHT TAXI"),
    F::bool("LIGHT NAV"),
    F::bool("LIGHT LOGO"),
    // ---- Autopilot ----
    F::bool("AUTOPILOT MASTER"),
    F::bool("AUTOPILOT HEADING LOCK"),
    F::bool("AUTOPILOT ALTITUDE LOCK"),
    F::bool("AUTOPILOT NAV1 LOCK"),
    F::bool("AUTOPILOT APPROACH HOLD"),
    // ---- Powerplant (per-engine fuel flow, summed in mapping) ----
    F::f64("ENG FUEL FLOW PPH:1", "pounds per hour"),
    F::f64("ENG FUEL FLOW PPH:2", "pounds per hour"),
    F::f64("ENG FUEL FLOW PPH:3", "pounds per hour"),
    F::f64("ENG FUEL FLOW PPH:4", "pounds per hour"),
    // ---- Surfaces ----
    // 0..1, position of the spoiler / speed-brake handle.
    F::f64("SPOILERS HANDLE POSITION", "percent over 100"),
    // Auto-spoilers armed for landing (separate from physical handle).
    F::bool("SPOILERS ARMED"),
    // ---- Pushback ----
    // Enum: 0 = Straight, 1 = Left, 2 = Right, 3 = No Pushback.
    // MSFS itself drives this — we use it as the authoritative
    // "pushback finished" signal in the FSM, since the simple
    // "moving + engines on = TaxiOut" trigger fires while the tug
    // is still pushing the aircraft. Value 3 means the tug has
    // disconnected (or the pilot used Ctrl+P to stop), which is
    // when we should advance to TaxiOut.
    F::f64("PUSHBACK STATE", "Enum"),
    // ---- Systems ----
    // APU master switch (0 = off, 1 = on).
    F::bool("APU SWITCH"),
    // APU N (RPM) percentage 0..100. Useful to distinguish "starting"
    // from "running" — the switch is on long before the APU is up.
    F::f64("APU PCT RPM", "percent"),
    // Battery #1 master. Most aircraft only have one battery exposed.
    F::bool("ELECTRICAL MASTER BATTERY:1"),
    F::bool("AVIONICS MASTER SWITCH"),
    F::bool("PITOT HEAT"),
    // Engine anti-ice — sampled per engine, combined to "any-on" in
    // the snapshot mapping so the UI just shows one indicator.
    F::bool("ENG ANTI ICE:1"),
    F::bool("ENG ANTI ICE:2"),
    F::bool("ENG ANTI ICE:3"),
    F::bool("ENG ANTI ICE:4"),
    // Wing / structural deice (Airbus calls this WING ANTI ICE).
    F::bool("STRUCTURAL DEICE SWITCH"),
    // ---- FBW A32NX LVars ----
    // LVars don't get rejected by SimConnect — non-FBW aircraft just
    // read 0 from them, so adding them universally is safe. The
    // snapshot mapping only consults these when AircraftProfile
    // detects FBW. Reference:
    // https://github.com/flybywiresim/aircraft/blob/master/fbw-a32nx/docs/a320-simvars.md
    F::f64("L:A32NX_TRANSPONDER_CODE", "Number"),
    F::f64("L:A32NX_AUTOPILOT_ACTIVE", "Bool"),
    F::f64("L:A32NX_AUTOPILOT_HEADING_HOLD_MODE", "Bool"),
    F::f64("L:A32NX_AUTOPILOT_ALTITUDE_HOLD_MODE", "Bool"),
    F::f64("L:A32NX_AUTOPILOT_LOC_MODE_ACTIVE", "Bool"),
    F::f64("L:A32NX_AUTOPILOT_APPR_MODE_ACTIVE", "Bool"),
    // FBW total fuel quantity, kg — the documented "live" total.
    F::f64("L:A32NX_TOTAL_FUEL_QUANTITY", "Number"),
    // ---- Fenix A320 LVars ----
    // Names verified against the Axis-and-Ohs Fenix script bundle
    // shipped at docs/vendor/FENIX_A3XX_AxisAndOhs_Scripts.xml — each
    // LVar below appears in that file as either a read or a write
    // target, so the names are stable for Fenix Block 2.
    //
    // Naming convention (from Fenix's `Cockpit_Behavior.xml`):
    //   * `L:S_OH_*` — overhead switch *state* (instantaneous position)
    //   * `L:S_FCU_*` — FCU button *state* (push state)
    //   * `L:N_FCU_*` — FCU-Fenster, der angezeigte Wert (ALT/HDG/SPD/VS).
    //     `L:E_FCU_*` zaehlt nur die Raststellungen des Drehknopfs (Flug
    //     pEZAwWyvvOlq92rO 23.12.2026: „ALT“ 32, „VS“ -84 bei -2000 ft/min).
    //   * `L:I_MIP_*` — MIP indicator *lamp* (Autobrake LO/MED/MAX)
    //   * `L:S_MIP_*` — MIP switch *state*
    //
    // LVars never get rejected by SimConnect; a non-Fenix aircraft
    // just reads 0 from them, so the byte-level parser stays
    // healthy. The snapshot mapping consults each LVar only when
    // AircraftProfile::FenixA320 is detected.

    // Lights overhead (already wired before this batch).
    // Beacon switch: 0 = OFF, 1 = ON.
    F::f64("L:S_OH_EXT_LT_BEACON", "Number"),
    // Strobe selector: 0 = OFF, 1 = AUTO, 2 = ON.
    F::f64("L:S_OH_EXT_LT_STROBE", "Number"),
    // Combined nav + logo: 0 = OFF, 1 = NAV only, 2 = NAV + LOGO.
    F::f64("L:S_OH_EXT_LT_NAV_LOGO", "Number"),
    // Parking brake on Fenix MIP: 0 = released, 1 = set.
    F::f64("L:S_MIP_PARKING_BRAKE", "Number"),
    // Cabin signs: real A320 has 3-pos toggles (OFF/AUTO/ON);
    // Fenix exposes them under the SIGNS namespace, NOT under
    // INT_LT as my first guess assumed.
    F::f64("L:S_OH_SIGNS", "Number"),
    F::f64("L:S_OH_SIGNS_SMOKING", "Number"),
    // APU electrical pushbuttons.
    F::f64("L:S_OH_ELEC_APU_MASTER", "Number"),
    F::f64("L:S_OH_ELEC_APU_START", "Number"),
    // Anti-ice (engine + wing). The PROBE/WINDOW HEAT switch lives
    // outside the PNEUMATIC namespace by Fenix's convention.
    F::f64("L:S_OH_PNEUMATIC_ENG1_ANTI_ICE", "Number"),
    F::f64("L:S_OH_PNEUMATIC_ENG2_ANTI_ICE", "Number"),
    F::f64("L:S_OH_PNEUMATIC_WING_ANTI_ICE", "Number"),
    F::f64("L:S_OH_PROBE_HEAT", "Number"),
    // Electric panel.
    F::f64("L:S_OH_ELEC_BAT1", "Number"),
    F::f64("L:S_OH_ELEC_BAT2", "Number"),
    F::f64("L:S_OH_ELEC_EXT_PWR", "Number"),
    // FCU-Tasten. Messung 29.09.2026: das sind nur Tastendruecke, kein
    // Zustand — keine ging in einem Luft-Schritt mit. Der Zustand steht in
    // den Lampen `L:I_FCU_*` (weiter unten, vor dem Standard-Schwanz). Die
    // Tasten bleiben im Layout, damit keine Position verrutscht.
    F::f64("L:S_FCU_AP1", "Number"),
    F::f64("L:S_FCU_AP2", "Number"),
    F::f64("L:S_FCU_APPR", "Number"),
    F::f64("L:S_FCU_ATHR", "Number"),
    // FCU windows — what the pilot has selected on the
    // glareshield. Used to log "Selected ALT 36000" / "Selected
    // HDG 280" / etc. as the pilot tunes them.
    F::f64("L:N_FCU_ALTITUDE", "Number"),
    F::f64("L:N_FCU_HEADING", "Number"),
    F::f64("L:N_FCU_SPEED", "Number"),
    F::f64("L:N_FCU_VS", "Number"),
    // Autobrake setting indicators (lamp LVars on the MIP).
    F::f64("L:I_MIP_AUTOBRAKE_LO_L", "Number"),
    F::f64("L:I_MIP_AUTOBRAKE_MED_L", "Number"),
    F::f64("L:I_MIP_AUTOBRAKE_MAX_L", "Number"),
    // ---- Fenix A32x Beta LVars (v0.7.16) ----
    // Read from the verified `FNX32X_Interior.xml` shipped with
    // fnx-aircraft-320 / fnx-aircraft-319-321. All names cross-checked
    // against `<VAR_NAME>` entries in the live Fenix install. These
    // fields are always read into the parsed Telemetry block so the
    // payload layout stays stable; the mapping into SimSnapshot only
    // takes effect when `fenix_beta_enabled` is true (set via the
    // Tauri command `set_fenix_beta_enabled`, default off).
    //
    // Wing light: 0 = off, 1 = on. Boeing-typical "WING" inspection
    // light; Airbus pilots toggle it at night or when checking icing.
    F::f64("L:S_OH_EXT_LT_WING", "Number"),
    // Runway turnoff: 0 = off, 1 = on. Two separate lamps on the
    // nose gear strut; Fenix exposes them as one combined switch.
    F::f64("L:S_OH_EXT_LT_RWY_TURNOFF", "Number"),
    // Landing lights L/R: 3-position selector (RETRACT/OFF/ON), 2 = ON.
    // Messung 29.09.2026 (Pilot 25, FenixA320 CFM WF) las OFF 0, ON 2,
    // RETRACT 1 — die 0/1-Belegung ist damit nicht sicher; das Mapping
    // nutzt nur 2 = ON und ist davon nicht beruehrt.
    F::f64("L:S_OH_EXT_LT_LANDING_L", "Number"),
    F::f64("L:S_OH_EXT_LT_LANDING_R", "Number"),
    // Composite "BOTH" selector (line 680 in FNX32X_Interior.xml):
    // Fenix wires a single switch that drives L+R together. Beta QS
    // task is to verify it stays in sync with the individual L/R
    // switches — we read it for cross-check but the mapping uses
    // L/R as the source of truth.
    F::f64("L:S_OH_EXT_LT_LANDING_BOTH", "Number"),
    // Nose light: 0 = off, 1 = taxi, 2 = T.O. Combines nose taxi
    // and nose take-off into one 3-position switch.
    F::f64("L:S_OH_EXT_LT_NOSE", "Number"),
    // Flaps lever: enum 0..5 (UP, 1, 1+F, 2, 3, FULL). Beta-only:
    // the existing `FLAPS HANDLE PERCENT` SimVar works on Fenix; this
    // adds the lever *detent* as a cross-check value the activity log
    // can pin against (e.g. "Lever 1+F" vs the percentage).
    F::f64("L:S_FC_FLAPS", "Number"),
    // ---- FSReborn Phenom 300E LVars (v0.13.13) ----
    // Pilot-Befund Michael 2026-05-26: AeroACARS Auto-Start scheiterte mit
    // "Triebwerke sind an" obwohl FSR Phenom 300E Cold&Dark stand. Standard
    // SimVar GENERAL ENG COMBUSTION:N liefert beim FSReborn vor erstem
    // Engine-Start unzuverlaessige Werte. Loesung: FSR-eigene Engine-Knob-
    // LVars lesen, die den Pilot-Befehl direkt reflektieren.
    //
    // LVar-Werte (aus HubHop-Dump verifiziert):
    //   0 = STOP   (engine commanded off)
    //   1 = RUN    (engine commanded running)
    //   2 = START  (engine in start sequence)
    //
    // Andere Telemetrie-Felder (N1/N2/Fuel/Gear/Flaps) kommen sauber
    // ueber Standard-SimVars — kein Override noetig. Siehe HubHop-Audit
    // docs/dev/lvar-discovery-hubhop.md fuer den vollen LVar-Katalog.
    F::f64("L:FSR_300E_ENGINE1_KNOB_POS", "Number"),
    F::f64("L:FSR_300E_ENGINE2_KNOB_POS", "Number"),
    // ---- Aerosoft A340-600 (ToLiss port) — WASM-Analyse 2026-06-10 ----
    // Strings-Analyse der `MSFS_ToLiss_Plugin.wasm` (Aerosoft A346 Pro =
    // ToLiss-Port) hat bewiesen, dass das Aircraft NICHT die plain
    // SimVars treibt, sondern die Varianten:
    //   * `GENERAL ENG COMBUSTION EX1:1..4` statt `GENERAL ENG
    //     COMBUSTION:N` → Root Cause des toten engines_running hinter
    //     dem v0.13.17-N1-Fallback.
    //   * `TURB ENG CORRECTED FF:1..4` statt `ENG FUEL FLOW PPH:N`
    //     → Root Cause des toten Fuel-Flow hinter der v0.13.18-FOB-
    //     Ableitung.
    // Beide Varianten sind Standard-MSFS-SimVars (SDK-dokumentiert) und
    // lesen auf Addons, die sie nicht treiben, schlicht 0/false → das
    // Mapping kann sie addon-agnostisch ODER-/kaskadieren, kein
    // Profile-Gate noetig. EX1 ist bool, CORRECTED FF kommt wie PPH in
    // pounds per hour.
    F::bool("GENERAL ENG COMBUSTION EX1:1"),
    F::bool("GENERAL ENG COMBUSTION EX1:2"),
    F::bool("GENERAL ENG COMBUSTION EX1:3"),
    F::bool("GENERAL ENG COMBUSTION EX1:4"),
    F::f64("TURB ENG CORRECTED FF:1", "pounds per hour"),
    F::f64("TURB ENG CORRECTED FF:2", "pounds per hour"),
    F::f64("TURB ENG CORRECTED FF:3", "pounds per hour"),
    F::f64("TURB ENG CORRECTED FF:4", "pounds per hour"),
    // AP-State liefert die A346 laut WASM-Analyse AUSSCHLIESSLICH als
    // LVars (`AB_AP_*_LIGHT_ON` — die FCU-Annunciator-Lampen); die
    // Standard-`AUTOPILOT *`-SimVars bleiben tot. Wie bei den Fenix-
    // LVars oben: Nicht-A346-Aircraft lesen 0, das Snapshot-Mapping
    // konsultiert sie nur bei AircraftProfile::AerosoftA346.
    F::f64("L:AB_AP_AP1_LIGHT_ON", "Number"),
    F::f64("L:AB_AP_AP2_LIGHT_ON", "Number"),
    F::f64("L:AB_AP_ATHR_LIGHT_ON", "Number"),
    F::f64("L:AB_AP_APPR_LIGHT_ON", "Number"),
    F::f64("L:AB_AP_LOC_LIGHT_ON", "Number"),
    // ---- Aerosoft A340-600 full profile (v0.16.4, WASM-Analyse
    // 2026-06-10) ----
    // Komfort-/System-LVars analog zur Fenix-Abdeckung weiter oben.
    // Alle Namen woertlich gegen die Strings der MSFS_ToLiss_Plugin
    // .wasm verifiziert. LVars lesen auf Nicht-A346-Addons schlicht 0;
    // das Snapshot-Mapping konsultiert sie NUR bei
    // AircraftProfile::AerosoftA346. LOCKSTEP: Reihenfolge MUSS mit
    // den pull_f64!-Aufrufen am Ende von `from_block` uebereinstimmen.
    //
    // Cabin signs (Overhead-Schalter; Wertebereich vermutlich 0/1
    // oder 0/1/2 wie beim realen Airbus OFF/AUTO/ON — Mapping clamps
    // auf 0..=2, Live-Flug-Verifikation steht aus).
    F::f64("L:AB_OVH_SEATBELT", "Number"),
    F::f64("L:AB_OVH_NO_SMOKING", "Number"),
    // Anti-Ice: 4 Engine-Schalter (L1/L2/R1/R2 — die A346 hat 4
    // Triebwerke), Wing, Probe/Window-Heat.
    F::f64("L:AB_OVH_ANTIICE_ENGL1", "Number"),
    F::f64("L:AB_OVH_ANTIICE_ENGL2", "Number"),
    F::f64("L:AB_OVH_ANTIICE_ENGR1", "Number"),
    F::f64("L:AB_OVH_ANTIICE_ENGR2", "Number"),
    F::f64("L:AB_OVH_ANTIICE_WING", "Number"),
    F::f64("L:AB_OVH_ANTIICE_PROBEWINDOW", "Number"),
    // Batterie: das sind die "OFF"-ANNUNCIATOR-LAMPEN der BAT-Push-
    // buttons (sie stehen im WASM-Strings-Block der *_OFF/*_FAULT/
    // *_AVAIL-Lampen-Legends, NICHT im *_PB-Schalter-Block) →
    // INVERTIERTE Semantik: Lampe an (1) = Batterie AUS. Das Mapping
    // invertiert explizit, siehe `telemetry_to_snapshot`.
    F::f64("L:AB_VC_OVH_ELEC_BAT1_OFF", "Number"),
    F::f64("L:AB_VC_OVH_ELEC_BAT2_OFF", "Number"),
    // Autobrake-Modus-Enum (Annahme: 0=OFF, 1=LO, 2=MED, 3=MAX wie
    // die realen A340-Stufen; unbekannte Werte mappen auf None).
    F::f64("L:AB_AutoBrake_Mode", "Number"),
    // Gear-SELECTOR-LEVER: die Standard-SimVar `GEAR POSITION` klemmt
    // bei der A346 auf "down" (v0.13.17-Befund) — der Hebel ist die
    // einzige brauchbare Quelle. Richtung (0=up/1=down) ist plausibel
    // aber unverifiziert bis zum ersten Live-Flug.
    F::f64("L:AB_MPL_LANDING_GEAR_SELECTOR_LEVER", "Number"),
    // ---- iniBuilds A350 (v0.16.8) ----
    // Quelle: HubHop-Preset-DB (IniBuilds.A350 (2024).Autopilot.* Output-
    // Presets, 2026-06-11) — Daten-Audit: 10 A350-Flüge, AP nie an, weil
    // der Standard-SimVar (wie bei allen Study-Addons) tot ist. Die
    // FCU-LED-LVars sind echte Annunciator-States:
    //   INI_ap1_on / INI_ap2_on   = AP1/AP2-LED (engaged)
    //   INI_ATHR_LIGHT            = A/THR-LED
    //   INI_MCU_LAND_LIGHT        = APPR-LED, INI_MCU_LOC_LIGHT = LOC-LED
    F::f64("L:INI_ap1_on", "Number"),
    F::f64("L:INI_ap2_on", "Number"),
    F::f64("L:INI_ATHR_LIGHT", "Number"),
    F::f64("L:INI_MCU_LAND_LIGHT", "Number"),
    F::f64("L:INI_MCU_LOC_LIGHT", "Number"),
    // ================================================================
    // v0.16.10 (#Premium): Cockpit-Tiefendaten — 5 LVar-Gruppen.
    // LOCKSTEP: append-only am Tabellen-Ende, gleiche Reihenfolge in
    // Telemetry-Struct + pull_f64!-Block. Tote LVars lesen auf fremden
    // Aircraft 0.0 → JEDES Mapping ist profile-gegated (siehe
    // premium_lvars_do_not_affect_default_profile-Test).
    // ================================================================

    // ---- Gruppe A: Fenix A32x Premium (HubHop-Output) ----
    // Quelle: HubHop-Preset-DB (Fenix.A320 Output-Presets). Achtung:
    // HubHop listet "L:L:N_MISC_PERF_TO_V1" mit Doppel-Prefix-TYPO —
    // die echten LVars tragen EIN "L:".
    // FMS-PERF-Page: eingegebene V-Speeds + FLEX-Temp (0 = noch nicht
    // eingegeben → None im Mapping).
    F::f64("L:N_MISC_PERF_TO_V1", "Number"),
    F::f64("L:N_MISC_PERF_TO_VR", "Number"),
    F::f64("L:N_MISC_PERF_TO_V2", "Number"),
    F::f64("L:N_MISC_PERF_TO_FLEX", "Number"),
    // Master-Caution/-Warning: Capt-seitige Annunciator-Lampen.
    F::f64("L:I_MIP_MASTER_CAUTION_CAPT", "Number"),
    F::f64("L:I_MIP_MASTER_WARNING_CAPT", "Number"),
    // Speedbrake-Handle (analog 0..1). NUR subscribed, KEIN Override:
    // die Standard-SimVar `SPOILERS HANDLE POSITION` ist analog
    // (percent over 100) und beim Fenix nicht als defekt/binaer
    // dokumentiert — der LVar bleibt Override-Kandidat, falls ein
    // Live-Flug zeigt, dass der Standard dort nur 0/1 liefert.
    F::f64("L:A_FC_SPEEDBRAKE", "Number"),
    // FCU-managed-Dots (Lampen neben den FCU-Fenstern) + EFIS BARO STD.
    F::f64("L:I_FCU_SPEED_MANAGED", "Number"),
    F::f64("L:I_FCU_HEADING_MANAGED", "Number"),
    F::f64("L:I_FCU_ALTITUDE_MANAGED", "Number"),
    F::f64("L:S_FCU_EFIS1_BARO_STD", "Number"),
    // Engine-Fire-Lampen: subscribed, aber bewusst OHNE eigenes
    // Snapshot-Feld — ein Fire zieht ohnehin das Master Warning;
    // das Activity-Log lebt von master_warning.
    F::f64("L:I_ENG_FIRE_1", "Number"),
    F::f64("L:I_ENG_FIRE_2", "Number"),
    // ---- Gruppe B: FBW-A32NX-Familie (FBW-Doku) ----
    // Quelle: open-source FBW-Doku (fbw-a32nx/docs/a320-simvars.md).
    // Deckt FBW A32NX + FBW A380X + Headwind A339 ab (gleiche
    // A32NX_-LVar-Familie, ein Profil FbwA32nx). V-Speeds (06.10.2026
    // gegen das FBW-Repo geprueft): `A32NX_SPEEDS_VLS`/`_VAPP`
    // (docs/a320-simvars.md, geschrieben in A32NX_Speeds.ts bzw.
    // A32NX_FMCMainDisplay.ts), V2 als `AIRLINER_V2_SPEED`
    // (A32NX_FMCMainDisplay.ts). Die frueher gelesenen `A32NX_VSPEEDS_*`
    // gibt es nicht — „A32NX_VSPEEDS" ist dort nur ein Log-Text; in den
    // Flugprotokollen kam nie ein Wert an.
    F::f64("L:A32NX_AUTOPILOT_1_ACTIVE", "Number"),
    F::f64("L:A32NX_AUTOPILOT_2_ACTIVE", "Number"),
    // AUTOTHRUST_STATUS: 0=off, 1=armed, 2=active.
    F::f64("L:A32NX_AUTOTHRUST_STATUS", "Number"),
    F::f64("L:A32NX_AUTOTHRUST_MODE", "Number"),
    F::f64("L:A32NX_FMA_LATERAL_MODE", "Number"),
    F::f64("L:A32NX_FMA_VERTICAL_MODE", "Number"),
    // FWC-Flugphase (1..10, siehe fbw_fwc_phase_label).
    F::f64("L:A32NX_FWC_FLIGHT_PHASE", "Number"),
    F::f64("L:AIRLINER_V2_SPEED", "Number"),
    F::f64("L:A32NX_SPEEDS_VLS", "Number"),
    F::f64("L:A32NX_SPEEDS_VAPP", "Number"),
    // 0=DIS, 1=LO, 2=MED, 3=MAX.
    F::f64("L:A32NX_AUTOBRAKES_ARMED_MODE", "Number"),
    // Flaps-Lever-Detent: subscribed als Cross-Check; das generische
    // `FLAPS HANDLE PERCENT` funktioniert beim FBW → kein Override.
    F::f64("L:A32NX_FLAPS_HANDLE_INDEX", "Number"),
    F::f64("L:A32NX_SPOILERS_ARMED", "Number"),
    F::f64("L:A32NX_SPOILERS_GROUND_SPOILERS_ACTIVE", "Number"),
    F::f64("L:A32NX_FCU_SPD_MANAGED_DOT", "Number"),
    F::f64("L:A32NX_FCU_HDG_MANAGED_DOT", "Number"),
    F::f64("L:A32NX_FCU_ALT_MANAGED", "Number"),
    // ---- Gruppe C: iniBuilds A350/A340 Premium (WASM-strings) ----
    // Quelle: WASM-Strings-Dump der iniBuilds A350 — ALLE Namen
    // woertlich gegen den Dump verifiziert (2026-06-11). Dieselben
    // INI_-LVars treibt auch die iniBuilds A340 (Inventar: 36/38
    // woertlich bestaetigt) → Mapping unter is_a350 ODER is_a340.
    // FMA-Mode-Enums: Belegung UNBEKANNT — Mapping reicht Roh-Werte
    // als "#{n}" durch (Decode beim ersten Live-Flug).
    // 23.12.2026: ohne `_ACTIVE` — der Name mit Endung blieb in allen Fluegen 0.
    F::f64("L:INI_ROLL_MODE", "Number"),
    F::f64("L:INI_PITCH_MODE", "Number"),
    F::f64("L:INI_THROTTLE_MODE_ACTIVE", "Number"),
    F::f64("L:INI_V1", "Number"),
    F::f64("L:INI_VR", "Number"),
    F::f64("L:INI_V2", "Number"),
    F::f64("L:INI_VLS_SPEED", "Number"),
    F::f64("L:INI_VAPP_SPEED", "Number"),
    F::f64("L:INI_VREF_SPEED", "Number"),
    F::f64("L:INI_FLEX_TEMPERATURE", "Number"),
    // Thrust-Lever-Gate-Flags (TOGA > FLX/MCT > CL Prioritaet).
    F::f64("L:INI_LEVER_IN_TOGA", "Number"),
    F::f64("L:INI_LEVER_IN_FLEX_MCT", "Number"),
    F::f64("L:INI_LEVER_IN_CL", "Number"),
    // Flaps-Detent: subscribed als Cross-Check, generisch reicht.
    F::f64("L:INI_FLAPS_HANDLE_INDEX", "Number"),
    F::f64("L:INI_SPOILERS_GROUND_SPOILERS_ACTIVE", "Number"),
    // Autobrake-ENGAGED-Flag: subscribed, noch UNGEMAPPT — liefert
    // kein Stufen-Label; Decode/Nutzen beim ersten Live-Flug klaeren.
    F::f64("L:INI_AUTOBRAKE_ENGAGED", "Number"),
    F::f64("L:INI_MASTER_CAUTION_CAPT_TOP", "Number"),
    F::f64("L:INI_MASTER_WARNING_CAPT_TOP", "Number"),
    // Per-Engine-Fuel-Flow in kg: subscribed fuer kuenftige Nutzung
    // (die generische PPH/CORRECTED-FF-Kaskade funktioniert bereits).
    // FLOW3/4 sind A340-only (4 Triebwerke) — fehlen erwartungsgemaess
    // im A350-Dump, Namen folgen dem verifizierten FLOW1/2-Muster
    // (Inventar-A340-Bestaetigung; Live-Flug-Verifikation steht aus).
    F::f64("L:INI_FUEL_FLOW1_KG", "Number"),
    F::f64("L:INI_FUEL_FLOW2_KG", "Number"),
    F::f64("L:INI_FUEL_FLOW3_KG", "Number"),
    F::f64("L:INI_FUEL_FLOW4_KG", "Number"),
    // A340-Extra: Autobrake-Selector (HubHop: 3=MED, 4=MAX, 5=LO).
    F::f64("L:INI_AUTOBRAKE_LEVEL", "Number"),
    // ---- Gruppe D: Aerosoft A346 Premium-Extras (WASM-strings) ----
    // Quelle: Strings der MSFS_ToLiss_Plugin.wasm — alle Namen
    // woertlich verifiziert (Inventar 2026-06-11).
    // FMGC-Phase-Enum: Belegung unbekannt → "#{n}"-Mapping.
    F::f64("L:TLS_FLIGHT_PHASE", "Number"),
    // FCU-managed-Dots (SPD/HDG/VS — die A346-FCU hat kein eigenes
    // ALT-Dot; VS_MANAGED naehert managed_altitude an, s. Mapping).
    F::f64("L:TLS_FCU_SPD_MANAGED", "Number"),
    F::f64("L:TLS_FCU_HDG_MANAGED", "Number"),
    F::f64("L:TLS_FCU_VS_MANAGED", "Number"),
    F::f64("L:AB_MPL_Master_Warning_Light", "Number"),
    F::f64("L:AB_MPL_Master_Caution_Light", "Number"),
    // Speedbrake-Lever-Position: subscribed, KEIN Override — die
    // generische `SPOILERS HANDLE POSITION` bleibt die Quelle.
    F::f64("L:TLS_SPD_BRK_LEVER_POS", "Number"),
    F::f64("L:TLS_SPOILER_LEVER_ARMED", "Number"),
    // Reverser-Ratio je Triebwerk (0..1) → reverser_deployed wenn
    // irgendeine Ratio > 0.05.
    F::f64("L:TLS_ENG1_REVERSER_RATIO", "Number"),
    F::f64("L:TLS_ENG2_REVERSER_RATIO", "Number"),
    F::f64("L:TLS_ENG3_REVERSER_RATIO", "Number"),
    F::f64("L:TLS_ENG4_REVERSER_RATIO", "Number"),
    // ---- Gruppe E: TFDi MD-11 (TFDi-Doku + WASM-strings) ----
    // Quelle: offizielle TFDi-Doku + WASM-Dump — alle Namen woertlich
    // gegen den Dump verifiziert (2026-06-11).
    // AP_STATE dokumentiert: 0=Off, 1=AP1, 2=AP2, 3=both.
    F::f64("L:MD11_AP_STATE", "Number"),
    // ATS_STATE: Enum undokumentiert; >0 = ATS on.
    F::f64("L:MD11_ATS_STATE", "Number"),
    // ATS-CLAMP-Mode: subscribed, ungemappt (Decode beim Live-Flug).
    F::f64("L:MD11_ATS_CLAMP", "Number"),
    // AFS-Targets — Dash-Sentinels: SPD/HDG = -999, V/S = -9999.
    F::f64("L:MD11_AFS_SPD", "Number"),
    F::f64("L:MD11_AFS_HDG", "Number"),
    F::f64("L:MD11_AFS_ALT", "Number"),
    F::f64("L:MD11_AFS_VS", "Number"),
    F::f64("L:MD11_V1", "Number"),
    F::f64("L:MD11_VR", "Number"),
    F::f64("L:MD11_V2", "Number"),
    // Display-exakte N1-Werte der 3 Triebwerke (eng_n1_pct bevorzugt
    // sie gegenueber den Standard-SimVars, wenn > 0).
    F::f64("L:MD11_ENG1_N1", "Number"),
    F::f64("L:MD11_ENG2_N1", "Number"),
    F::f64("L:MD11_ENG3_N1", "Number"),
    // Autobrake-Selector: Positions-Enum undokumentiert → "#{n}".
    F::f64("L:MD11_CTR_AUTOBRAKE_SW", "Number"),
    // ---- iFly 737 MAX 8 (v0.16.11) — WASM-strings + HubHop ----
    // Quelle: WASM-Strings-Dump + INTERIOR.xml-Behaviors des iFly-Pakets.
    // ⚠️ iFly-Namensschema (Sweep v1.5.4): pro Lampen-Objekt existieren
    // ZWEI LVars — `<Objekt>_VAL` treibt die ANIM (Tastendruck/Objekt-
    // Zustand), `<Objekt>_LIGHT_VAL` den EMISSIVE_CODE (Lampe leuchtet).
    // Fuer Warnlampen IMMER die `_LIGHT_VAL`-Variante lesen. CMD A/B und
    // A/T ARM heissen schon `*_LIGHT_VAL` (Objekt = SW_LIGHT, treibt
    // EMISSIVE direkt, keine Doppel-Variante). Nur bei
    // AircraftProfile::IflyMax8 gemappt.
    F::f64("L:VC_CMD_A_SW_LIGHT_VAL", "Number"), // AP CMD A LED (EMISSIVE, verifiziert)
    F::f64("L:VC_CMD_B_SW_LIGHT_VAL", "Number"), // AP CMD B LED (EMISSIVE, verifiziert)
    F::f64("L:VC_AT_ARM_LIGHT_VAL", "Number"),   // A/T ARM light (ARM-Semantik wie PMDG NG3)
    F::f64("L:VC_Master_Caution_Light_1_LIGHT_VAL", "Number"), // Capt-Seite, EMISSIVE
    F::f64("L:VC_Fire_Warning_Light_1_LIGHT_VAL", "Number"), // 737: Fire-Warn = rote Master-Klasse
    F::f64("L:VC_WARNING_LIGHT_CABIN_ALTITUDE_L_LIGHT_VAL", "Number"),
    F::f64("L:Animation_Engine_1_Reverser_VAL", "Number"), // 0..1 Reverser-STELLUNG (ANIM gewollt)
    F::f64("L:Animation_Engine_2_Reverser_VAL", "Number"),
    F::f64(
        "L:VC_FLTCTRL_LIGHT_SPEEDBRAKES_EXTENDED_LIGHT_VAL",
        "Number",
    ),
    F::f64("L:VC_Autobrake_SW_VAL", "Number"), // Selektor-Enum unbekannt → "#n"
    // ---- FSLabs A321 (ceo+neo, v0.16.14) — HubHop-Output-Presets ----
    // FSL faehrt die Systeme in einem EXTERNEN Prozess (Paket-WASMs sind
    // Stubs) — die LVars existieren nur zur Laufzeit; HubHop ist die
    // dokumentierte Lese-Oberflaeche. _Brt_Lt = LED-Helligkeit (Button-
    // Presets nutzen ">50"-Idiom) — Schwelle >10 = "leuchtet",
    // Live-Verifikation beim ersten FSL-Flug.
    F::f64("L:VC_GSLD_FCU_AP1_Brt_Lt", "Number"),
    F::f64("L:VC_GSLD_FCU_AP2_Brt_Lt", "Number"),
    F::f64("L:VC_GSLD_FCU_ATHR_Brt_Lt", "Number"),
    F::f64("L:VC_GSLD_FCU_APPR_Brt_Lt", "Number"),
    F::f64("L:VC_GSLD_FCU_LOC_Brt_Lt", "Number"),
    F::f64("L:FSL_FCU_SPD", "Number"),
    F::f64("L:FSL_FCU_HDG", "Number"),
    F::f64("L:FSL_FCU_ALT", "Number"),
    F::f64("L:FSL_FCU_VS", "Number"),
    F::f64("L:FSL_FCU_SPD_MANAGED", "Number"),
    F::f64("L:FSL_FCU_HDG_MANAGED", "Number"),
    F::f64("L:FSL_FCU_ALT_MANAGED", "Number"),
    F::f64("L:FSL_FCU_SPD_DASHED", "Number"),
    F::f64("L:FSL_FCU_HDG_DASHED", "Number"),
    // v0.16.20: Casing-Fix. Die echte FSLabs-Variable heisst "_Button_"
    // (gemischt, vgl. WinWing-Profil /tmp/fsl_all_lvars.txt), NICHT
    // "_BUTTON_". Mit der falschen Schreibweise loesten die LVars nie auf
    // (Peters Log las Autobrake ueber den ganzen Flug None) — LVar-Namen
    // sind in MSFS case-sensitiv.
    F::f64("L:VC_MIP_BRAKES_AUTOBRK_LO_Button_BOT", "Number"),
    F::f64("L:VC_MIP_BRAKES_AUTOBRK_MED_Button_BOT", "Number"),
    F::f64("L:VC_MIP_BRAKES_AUTOBRK_MAX_Button_BOT", "Number"),
    // ---- FSLabs A321 PREMIUM (v0.16.20) — echte LVars aus dem
    //      WinWing/StreamDeck-Forum-Profil (FSLabsA3x_Scripts.xml) ----
    // Quelle: /tmp/fsl_all_lvars.txt (202 Vars) + die Read-Kontexte der
    // Skripte (z.B. `(L:VC_PED_PARK_BRAKE_Switch, Number) 0 ==`). Alle
    // Namen WOERTLICH (case-sensitiv) uebernommen. Nur bei
    // AircraftProfile::FsLabsA321 konsultiert. Hintergrund (Peters Log,
    // 0.16.18): FSL FAELSCHT die Standard-SimVars — am Gate mit echt
    // ausgeschalteten Triebwerken + gesetzter Parkbremse lasen wir
    // engines_running=2 (gefaelschte COMBUSTION), parking_brake=False
    // (toter SimVar). Die echten FSL-Schalter unten liefern die wahren
    // Signale, damit die Auto-End-FSM (TaxiIn→BlocksOn→Arrived) feuert.
    //
    // KRITISCH (Flug-Ende):
    //   PARK_BRAKE_Switch: Skript `0 == if{ released }` → !=0 = gesetzt.
    //   ENG_x_MSTR_Switch: Skript-Schwellen `20 >=`=ON, `10 <=`=OFF →
    //     Position, kein 0/1. Wir werten >= 15 (Mitte) = Master ON.
    //   FSLA320_WHEEL_CHOCKS: Bool-Toggle (`! (>L:...)`), Bonus-Signal.
    F::f64("L:VC_PED_PARK_BRAKE_Switch", "Number"),
    F::f64("L:VC_PED_ENG_1_MSTR_Switch", "Number"),
    F::f64("L:VC_PED_ENG_2_MSTR_Switch", "Number"),
    F::f64("L:FSLA320_WHEEL_CHOCKS", "Bool"),
    // PREMIUM (Mapping auf bestehende SimSnapshot-Felder):
    //   EFIS_CPT_BARO_STD: !=0 = STD-Fenster (baro_std).
    //   Caution/Warning_Button_BOT: Skript `0 != if{ MSTR ... }` → !=0
    //     = Master-Lampe gedrueckt/aktiv.
    //   SPD_BRK_LEVER: Skript `0 ==`=eingefahren, `10 ==`=armed →
    //     diskrete Stellung, NICHT 0..1. Auf 0..1 normalisiert
    //     (Annahme Range 0..~50; "Range beim naechsten Flug verifizieren").
    //   ENGFIRE_x_LT_TOP: rote Feuer-Lampe → hebt master_warning.
    //   AI_Eng_x_Anti_Ice_Button: Skript `0 !=`=an → engine_anti_ice.
    //   ATCXPDR_MODE_SWITCH: Skript `/10` → 0=STBY,1=TA,2=TARA.
    F::f64("L:FSL_EFIS_CPT_BARO_STD", "Number"),
    F::f64("L:VC_GSLD_CP_Caution_Button_BOT", "Number"),
    F::f64("L:VC_GSLD_CP_Warning_Button_BOT", "Number"),
    F::f64("L:VC_PED_SPD_BRK_LEVER", "Number"),
    F::f64("L:VC_PED_ENGFIRE_1_LT_TOP", "Number"),
    F::f64("L:VC_PED_ENGFIRE_2_LT_TOP", "Number"),
    F::f64("L:VC_OVHD_AI_Eng_1_Anti_Ice_Button", "Number"),
    F::f64("L:VC_OVHD_AI_Eng_2_Anti_Ice_Button", "Number"),
    F::f64("L:VC_PED_ATCXPDR_MODE_SWITCH", "Number"),
    // v0.16.20 (Review-Fund): Transponder ON/OFF-Schalter. Skript
    // (FSLabsA3x_Scripts.xml) liest ihn `/10` → 0=OFF, 1=AUTO, 2=ON
    // (Rohwert 0/10/20). Wird genutzt, um `xpdr_mode_label` zu
    // unterdruecken (None), wenn der Transponder AUS ist — der
    // MODE-Switch labelt sonst auch bei abgeschaltetem XPDR. LOCKSTEP:
    // append-only am Tabellen-Ende, gleiche Reihenfolge im
    // pull_f64!-Block + Telemetry-Struct.
    F::f64("L:VC_PED_ATCXPDR_ON_OFF_Switch", "Number"),
    // ---- Contrail Falcon 50 PREMIUM (v0.17.x, Aircraft-Scan) ----
    // FMA-Slots des Collins EFIS-86C. Number-Enums (verifiziert in
    // EADIConstants/Types.js, hex): lateral 0=NONE/1=GA/2=ROLL/3=LOC/
    // 4=HDG/5=VOR/6=FMS; vertikal 0=NONE/1=GA/2=ALT/3=ALTS/4=VS/5=DES/
    // 7=IAS/9=GS/10=PITCH/11=VNV. Unbekannte Werte fliessen als "#n"
    // (Label-Bestaetigung am ersten D-BETI-Flug). Quelle: L:EFIS_C86C_
    // FMA_SLOT_*. LOCKSTEP: append-only am Tabellen-Ende, gleiche
    // Reihenfolge im pull_f64!-Block + Telemetry-Struct + Byte-Test.
    F::f64("L:EFIS_C86C_FMA_SLOT_LAT_ACTIVE", "Number"),
    F::f64("L:EFIS_C86C_FMA_SLOT_LAT_ARMED", "Number"),
    F::f64("L:EFIS_C86C_FMA_SLOT_VERT_ACTIVE", "Number"),
    F::f64("L:EFIS_C86C_FMA_SLOT_VERT_ARMED1", "Number"),
    // Phase 2b: Autothrottle-Status + Triebwerks-Feuerlampen (→ master_
    // warning). AUTOTHROTTLE_ACTIVE ist ein sauberes 0/1-Flag; die 3
    // FIRE-Lampen sind die rote Master-Warning-Klasse (Konvention wie
    // iFly/FSLabs/PMDG). LOCKSTEP: append-only, gleiche Reihenfolge in
    // Struct + from_block + Byte-Test.
    F::f64("L:CTL_FA50_AUTOTHROTTLE_ACTIVE", "Bool"),
    F::f64("L:CTL_FA50_LIGHT_WARN_FIRE_ENG1", "Bool"),
    F::f64("L:CTL_FA50_LIGHT_WARN_FIRE_ENG2", "Bool"),
    F::f64("L:CTL_FA50_LIGHT_WARN_FIRE_ENG3", "Bool"),
    // ---- Gruppe I: Synaptic A220 (-100/-300) — offizielle Vendor-Doku
    // docs.synapticsim.com/pilots/simvars, noch KEIN Live-Flug zur
    // Verifikation (Profil aus Doku gebaut, 2026-07-28). Nur bei
    // AircraftProfile::SynapticA220 konsultiert. FG-Booleans bilden das
    // FMA-Äquivalent (kein Enum wie bei FBW/INI — jeder Modus ist ein
    // eigenes Bool). LOCKSTEP: append-only, gleiche Reihenfolge in
    // Struct + from_block + Byte-Test.
    F::f64("L:A22X FG LNAV", "Bool"),
    F::f64("L:A22X FG Heading", "Bool"),
    F::f64("L:A22X FG Approach", "Bool"),
    F::f64("L:A22X FG Altitude", "Bool"),
    F::f64("L:A22X FG VNAV", "Bool"),
    F::f64("L:A22X FG Vertical Speed", "Bool"),
    F::f64("L:A22X FG Flight Path Angle", "Bool"),
    F::f64("L:A22X FG Flight Level", "Bool"),
    F::f64("L:A22X Caution PBA", "Bool"),
    F::f64("L:A22X Warning PBA", "Bool"),
    F::f64("L:A22X Autobrake", "Enum"),
    F::f64("L:A22X Flight Stage", "Enum"),
    // ---- Gruppe I Erweiterung (v1.3.5 #Premium, Feldbefund 31.07.2026) ----
    // Vollständiger Doku-Abgleich (docs.synapticsim.com/pilots/simvars)
    // gegen einen echten Flug, nachdem die Klappen-Diskrepanz auffiel —
    // dabei gefunden: `AUTOPILOT MASTER`/Autothrottle/Klappen/Cabin-Signs
    // lasen für dieses Profil durchgehend falsch (AP false, A/THR nie
    // gesetzt) oder gar nicht (Signs immer None), obwohl die generischen
    // SimVars für andere Felder (Fahrwerk, Parkbremse) korrekt sind.
    // Jedes Feld einzeln gegen die Doku verifiziert, kein Rätselraten.
    F::f64("L:A22X Flap Lever", "Number"),
    F::f64("L:A22X AP Master", "Bool"),
    F::f64("L:A22X AT Master", "Bool"),
    F::f64("L:A22X Seat Belt Lights", "Enum"),
    F::f64("L:A22X No PED Lights", "Enum"),
    // ---- iFly 737 MAX 8, Nachzuegler (v1.5.3) ----
    // WASM-Strings des iFly-Pakets (11.08.2026, direkt vom Community-
    // Share gezogen): `VC_Parking_Brake_SW_VAL` ist der HEBELzustand.
    // Grund fuer den Sonderweg: der iFly kippt den Standard-SimVar
    // BRAKE PARKING POSITION beim Systemstart minutenlang auf "geloest"
    // (Serverlogs: 25 s bzw. 4 min nach Flugstart am kalten Flieger,
    // Ruecksprung erst nach bis zu 14 min) und laesst ihn laut
    // GSX-Forum auch in der Gegenrichtung klemmen. Gleiches Muster wie
    // FSLabs, gleiche Loesung. Die ebenfalls vorhandene
    // VC_Parking_Brake_LIGHT_VAL waere die Warnleuchte — die haengt an
    // der Elektrik und taugt darum nicht als Hebel-Wahrheit.
    F::f64("L:VC_Parking_Brake_SW_VAL", "Number"),
    // ---- Rasterbewusste Klappen-Labels (v1.5.3, #ifly-audit) ----
    // Generische SimVars (kein Addon-Special): Rasten-Index des Hebels
    // und Rastenanzahl. Damit heissen die Boeing-Stufen endlich Boeing
    // (UP/1/2/5/10/15/25/30/40) statt durchs Airbus-Prozentraster
    // gezogen zu werden ("Flaps 5" -> "1+F", Thomas' Flug 11.08.2026).
    F::f64("FLAPS HANDLE INDEX", "Number"),
    F::f64("FLAPS NUM HANDLE POSITIONS", "Number"),
    // ---- Echtheit der Aufzeichnung (v1.6.12) ----
    // Bis hierher standen beide Werte im Snapshot FEST auf ihrem Ruhewert
    // (`simulation_rate: 1.0`, `slew_mode: false`) und wurden nie gefragt.
    // Die Flug-Logs zeigten deshalb ueberall 1.0 — nicht weil der Zeitraffer
    // aus war, sondern weil wir nie hingesehen haben.
    //
    // Zeitraffer verzerrt jede Rate, die wir gegen die WANDUHR bilden (unser
    // 50-Hz-Aufsetzpuffer stempelt mit `Utc::now()`). Slew bewegt das Flugzeug
    // ohne Flug — die beiden Sperren in lib.rs, die dann die Phasen-Engine
    // einfrieren, liefen bei direkter MSFS-Anbindung ins Leere, weil
    // `slew_mode` nur ueber die Stratos-Bruecke gesetzt wurde.
    //
    // ANHAENGEN, nicht einfuegen: die Reihenfolge dieser Tabelle IST das
    // Byte-Layout. `pattern_buffer_proves_field_offsets` beweist das Feld fuer
    // Feld und faellt bei jeder Verschiebung um.
    F::f64("SIMULATION RATE", "Number"),
    F::bool("IS SLEW ACTIVE"),
    // ---- Gruppe J: Synaptic A220 Vollausbau (v1.7.x, Aircraft-Scan
    //      vom 12.09.2026, Paket 1.0.8 "Synaptic / iniBuilds") ----
    //
    // Quelle ist der Piloten-Scan des ausgelieferten Pakets, nicht die
    // Doku allein: jeder Name unten ist ENTWEDER in
    // docs.synapticsim.com/pilots/simvars belegt ODER im Modell-XML des
    // Pakets als Animations-/Sichtbarkeits-Code nachweisbar (beim
    // Reverser der Fall). Wo beides fehlte, ist der Kanal bewusst NICHT
    // aufgenommen — undokumentierte Skalen zu raten hat uns beim
    // `Flap Lever` schon einen Fehlbefund gekostet (v1.6.1).
    //
    // WICHTIG: iniBuilds ist hier nur der Vertrieb, Entwickler bleibt
    // Synaptic. Die `INI_*`-Schicht der echten iniBuilds-Muster
    // (A350/A340) trifft deshalb NICHT zu — von den 28 `INI_*`-LVars,
    // die `is_ini` liest, existiert im A220-Paket genau EINER
    // (`INI_VAPP_SPEED`, aus der gemeinsamen EFB-Codebasis). Der A220
    // bleibt darum ein eigenes Profil und wird NICHT in `is_ini`
    // aufgenommen.
    //
    // ANHAENGEN, nicht einfuegen (siehe SIMULATION RATE oben).
    //
    // Geschwindigkeiten aus dem EFB/FMS. `INI_VAPP_SPEED` ist dieselbe
    // Variable, die die A350/A340 fuettern. `FMS_*_PERF` schreibt das
    // EFB beim "Send to PERF" — sie bleiben legitim 0, wenn der Pilot
    // die Uebergabe nicht nutzt; 0 heisst hier "nicht gesetzt", nie
    // "Pilotenfehler".
    F::f64("L:INI_VAPP_SPEED", "Number"),
    F::f64("L:FMS_VR_PERF", "Number"),
    F::f64("L:FMS_FLEX_PERF", "Number"),
    // Reverser-Stellung je Triebwerk. NICHT in der Vendor-Doku, aber im
    // Paket eindeutig belegt: Engines.xml animiert `ENG_#SIDE#_REV` mit
    // `(L:A22X Engine #INDEX# Reverser) 100 *` bei ANIM_LENGTH 100 —
    // also ein 0..1-Stellungswert. Gleiches Muster wie beim iFly.
    F::f64("L:A22X Engine 1 Reverser", "Number"),
    F::f64("L:A22X Engine 2 Reverser", "Number"),
    // BEWUSST NICHT AUFGENOMMEN: `L:A22X Spoiler Lever`. Der Hebel ist
    // laut Doku ausschliesslich die 0..1-STELLUNG ("written for
    // animation") — er belegt NICHT, dass die Bodenstoerklappen
    // tatsaechlich ausgefahren sind, und genau das verlangt der Vertrag
    // von `ground_spoilers_active`. Ein eigener Zustandskanal existiert
    // im Paket nicht (einzige Spoiler-LVars: dieser Hebel und
    // `Aural Config Spoilers`). Aus dem Hebel abzuleiten hiesse raten,
    // in BEIDE Richtungen: ein manuell gezogener Hebel am Boden ergaebe
    // ein falsches Ja, eine Automatik ohne Hebelweg ein falsches Nein.
    // Fuehrt der erste echte Flug den Hebel bei automatischer
    // Ausfahrung mit, kann man es BELEGT nachruesten. Bis dahin bleibt
    // das Feld `None` wie vor diesem Profil. (Codex-Befund 12.09.2026.)
    // BEWUSST NICHT AUFGENOMMEN: `L:A22X Parking Brake`. Der Kanal
    // existiert und ist dokumentiert, aber der v1.3.5-Feldbefund
    // (31.07.2026, Gruppe I oben) hat am echten Flug festgestellt, dass
    // die generischen SimVars beim A220 genau fuer Fahrwerk UND
    // Parkbremse KORREKT lesen. Ein Override haette also keinen
    // belegten Fehler behoben, aber ein neues Risiko geschaffen: lehnt
    // SimConnect den LVar ab, liest er 0 — und die Bremse meldete sich
    // dauerhaft als geloest. Kein Beleg, kein Override.
    // Systemschalter mit dokumentierten Enums.
    F::f64("L:A22X APU Switch", "Enum"),
    F::f64("L:A22X Wing Anti Ice", "Enum"),
    // Startkonfigurations-Aurals (Doku: Bool, "aural is currently
    // playing"). Zusammen sind sie das, was bei anderen Mustern der
    // SimVar-Konfigurationsalarm waere — den fuellt fuer den A220 sonst
    // niemand.
    F::f64("L:A22X Aural Config Flaps", "Bool"),
    F::f64("L:A22X Aural Config Spoilers", "Bool"),
    F::f64("L:A22X Aural Config Trim", "Bool"),
    F::f64("L:A22X Aural Config Brakes", "Bool"),
    F::f64("L:A22X Aural Config Thrust Lever", "Bool"),
    // Codex-Befund 12.09.2026: die Ursachenliste war unvollstaendig.
    // Das Paket fuehrt ACHT `Aural Config *`-Kanaele, registriert waren
    // nur fuenf — Sidestick, Autopilot und Autothrottle fehlten, ihre
    // Fehlkonfiguration haette den Alarm also nie ausgeloest.
    F::f64("L:A22X Aural Config Sidestick", "Bool"),
    F::f64("L:A22X Aural Config Autopilot", "Bool"),
    F::f64("L:A22X Aural Config Autothrottle", "Bool"),
    // TAWS-Gleitwegabweichung ("GLIDESLOPE"-Ruf) → below_gs_alert.
    F::f64("L:A22X Aural Glideslope", "Bool"),
    // `ENG COMBUSTION:1..4` — laut MSFS-SDK (2020 + 2024, Aircraft Engine
    // Variables) die nur lesbare Variable "True if the indexed engine is
    // running"; `GENERAL ENG COMBUSTION` ist dagegen ein setzbarer
    // Schalter. Wird vorerst NUR ins Flug-Log geschrieben
    // (`engine_signals`), nicht ins Urteil `engines_running`: wie sie sich
    // auf den Addons der Flotte verhält, ist noch nicht gemessen, und ein
    // unbelegtes Laufsignal, das bei einem Addon auf "an" klemmt, würde
    // genau den Fehler erzeugen, den der PC-12-Fix beseitigt. Die Logs
    // der nächsten Flüge entscheiden. LOCKSTEP: append-only.
    F::bool("ENG COMBUSTION:1"),
    F::bool("ENG COMBUSTION:2"),
    F::bool("ENG COMBUSTION:3"),
    F::bool("ENG COMBUSTION:4"),
    // ================================================================
    // Gruppe K (Audit 26.09.2026, 705 MSFS-2024-Fluege): Cockpit-Signale,
    // die bei den betroffenen Mustern nie ankamen (Anschnallzeichen,
    // Transponder-Modus, Spoiler ARMED, APU). Jede Belegung ist durch
    // HubHop-Presets und/oder Fremdcode (flight-fabric) belegt — Quelle
    // steht je Zeile. Wie alle LVars: fremde Muster lesen 0, JEDES Mapping
    // ist profil-gegated. ANHAENGEN, nicht einfuegen (siehe SIMULATION RATE).
    // ================================================================
    // Fenix A32x Transponder (HubHop + flight-fabric):
    //   S_XPDR_OPERATION 0=STBY 1=AUTO 2=ON, S_XPDR_MODE 0=STBY 1=TA 2=TA/RA.
    F::f64("L:S_XPDR_OPERATION", "Number"),
    F::f64("L:S_XPDR_MODE", "Number"),
    // iniBuilds A350/A380: 1 = Ground-Spoiler armiert (drei unabhaengige
    // Fremdcode-Quellen fuer die A350, flight-fabric fuer die A380).
    F::f64("L:INI_SPOILERS_ARMED", "Number"),
    // iniBuilds A350/A380 APU MASTER 0/1 (HubHop A350 2020+2024,
    // flight-fabric A380).
    F::f64("L:INI_APU_MASTER_SWITCH", "Number"),
    // iniBuilds A350 TCAS-Wahlschalter: 2=TA/RA 3=TA ONLY belegt das Paket
    // (A350_Interior.behavior.xml), 0=STBY stammt nur aus HubHop; die 1 ist
    // fuer die A350 nirgends belegt.
    F::f64("L:INI_tcas_mode_pedestal", "Number"),
    // iniBuilds SEAT BELTS 0=ON 1=AUTO 2=OFF — A380 (flight-fabric +
    // HubHop), A350 (Paket v1.2.6 A350_Interior.behavior.xml:99290 +
    // en-US.locPak; die iniBuilds-PDF "A350 LVARs-FEB2025" sagt umgekehrt
    // 0=OFF — Paket gewinnt, Rohwert laeuft zur Gegenprobe mit).
    F::f64("L:INI_SEATBELTS_SWITCH", "Number"),
    // Aerosoft A346 (HubHop): ATC 0=STBY 1=AUTO 2=ON, TCAS 0=STBY 1=TA
    // 2=TA/RA, APU MASTER-Lampe > 0 = an.
    F::f64("L:AB_PDS_XPDR_STBY_AUTO_ON", "Number"),
    F::f64("L:AB_PDS_XPDR_STBY_TA_TARA", "Number"),
    F::f64("L:AB_VC_OVH_APU_MASTER_ON", "Number"),
    // TFDi MD-11 Transponder-Modusknopf (HubHop, Paket
    // AftFootPedestal.xml:2015): 0=STBY 1=XPNDR 2=TA ONLY 3=TA/RA.
    F::f64("L:md11_ped_xpndr_mode_kb", "Number"),
    // FSReborn Phenom 300E Signs/Outlet (HubHop): 0 = Schild aus,
    // 1 oder 2 = Schild an.
    F::f64("L:FSR_300E_PAX_SWITCH_SETTING", "Number"),
    // PMDG ohne SDK-Broadcast (24/44 737-, 14/37 777-Fluege ohne pmdg-
    // Block): die Cockpit-Schalter-LVars (HubHop). Nur Rueckfall — kommt
    // ein SDK-Block, gewinnt er im Adapter-Merge.
    //   737 switch_343 > 0 = SPEED BRAKE ARMED
    //   737 switch_800 0/10/20/30/40 = STBY/ALT-OFF/XPNDR/TA/TA-RA
    //   737 switch_460 0/10/20/30/40/50 = RTO/OFF/1/2/3/MAX
    //   737 switch_104 0/50/100 = FASTEN BELTS OFF/AUTO/ON
    //   777 switch_498_a 0 = RET, 200 = ARMED, > 200 ausgefahren
    //   777 switch_749_a wie 737 switch_800
    //   777 switch_30_a 0/50/100 = SEAT BELTS OFF/AUTO/ON
    F::f64("L:switch_343_73X", "Number"),
    F::f64("L:switch_800_73X", "Number"),
    F::f64("L:switch_460_73X", "Number"),
    F::f64("L:switch_104_73X", "Number"),
    F::f64("L:switch_498_a", "Number"),
    F::f64("L:switch_749_a", "Number"),
    F::f64("L:switch_30_a", "Number"),
    // ---- Gruppe K, Teil B (Runde 2, belegt aus Paketen/Hersteller-SDKs) ----
    // FSLabs A321 (Paket …Common_Templates.xml:7774/7837, ANIM_LENGTH 20):
    // Strobe und SEAT BELTS 0=OFF 10=AUTO 20=ON; APU MASTER untere
    // Tastenhaelfte > 70 = "ON"-Legende hell.
    F::f64("L:VC_OVHD_EXTLT_Strobe_Switch", "Number"),
    F::f64("L:VC_OVHD_SIGNS_SeatBelts_Switch", "Number"),
    F::f64("L:VC_OVHD_APU_Master_Button_BOT", "Number"),
    // iniBuilds A350 STROBE 0=ON 1=AUTO 2=OFF (Paket v1.2.6 A350_Interior.
    // behavior.xml:96718 + en-US.locPak; PDF "A350 LVARs-FEB2025" sagt
    // 0=OFF, siehe Mapping). Fuer die A380 weiter nur roh.
    F::f64("L:INI_LIGHTS_STROBE", "Number"),
    // iFly 737 MAX 8 (SDK_Defines.h + Paket iFly737Max_INTERIOR.xml):
    //   Transponder 0=ALT OFF 10=XPNDR 20=TA ONLY 30=TA/RA (SDK:718)
    //   FASTEN BELTS 0=OFF 10=AUTO 20=ON (SDK:77)
    //   Speedbrake-Hebel 0..224, 0=DOWN 35=ARMED (SDK:537, Paket :21546).
    //   Frueher stand hier `L:VC_FLTCTRL_LIGHT_SPEED_BRAKE_ARMED_VAL` —
    //   das ist nur die Lampentest-Animation, kein ARMED-Zustand.
    F::f64("L:VC_Transponder_Mode_SW_VAL", "Number"),
    F::f64("L:VC_Fasten_Belts_SW_VAL", "Number"),
    F::f64("L:VC_Spoiler_Lever_VAL", "Number"),
    // TFDi MD-11 (Paket Overhead.xml:1521): SEAT BELTS 0=Off 1=Auto 2=On.
    F::f64("L:MD11_OVHD_LTS_SEAT_BELTS_SW", "Number"),
    // TFDi MD-11 Speedbrake (Paket FootPedestalLower.xml:53): HANDLE 1 +
    // RNG 0 = ARMED, HANDLE 2 = ausgefahren.
    F::f64("L:MD11_SPDBRK_HANDLE", "Number"),
    F::f64("L:MD11_SPDBRK_RNG", "Number"),
    // iniBuilds A350 Autobrake: `L:INI_AUTOBRAKE_ARMED` treibt die Leuchte
    // der Taste "LDG AUTO BRK" (Paket A350_Interior.behavior.xml:98473,
    // Helligkeitsfaktor, > 0 = leuchtet; Klick setzt
    // `INI_AUTOBRAKE_ARMED_CMD`, :94431). Die Stufe (LO/2/3/HI/BTV) waehlt
    // der Pilot im OIS, sie liegt nur im WASM. DISCONNECTED und
    // BTV_EXIT_SELECTED: Namen aus den WASM-Strings, Werte unbekannt —
    // nur roh ins Flug-Log. Die A380 (Paket verschluesselt) liest dieselben
    // Namen VERSUCHSWEISE mit, unbelegt.
    F::f64("L:INI_AUTOBRAKE_ARMED", "Number"),
    F::f64("L:INI_AUTOBRAKE_DISCONNECTED", "Number"),
    F::f64("L:INI_BTV_EXIT_SELECTED", "Number"),
    // ---- Runde 3: FSS E-Jets (Paket `Community2024/fss-aircraft-e17x`,
    // Verhaltensordner `ModelBehaviorDefs/FSS/Cockpit/Instruments/`) ----
    // Overhead/PanelExtLight.xml: Beacon :431-437, Strobe :371-384, Nav
    // :311-324, Landing L/R/Nose :10-50, Taxi Nose/Side :165-185 — je
    // 0 = Off, sonst On.
    F::f64("L:FSS_EXX_OVHD_EXLT_RED_BCN_SWITCH", "Number"),
    F::f64("L:FSS_EXX_OVHD_EXLT_STROBE_SWITCH", "Number"),
    F::f64("L:FSS_EXX_OVHD_EXLT_NAV_SWITCH", "Number"),
    F::f64("L:FSS_EXX_OVHD_EXLT_LANDING_L_SWITCH", "Number"),
    F::f64("L:FSS_EXX_OVHD_EXLT_LANDING_R_SWITCH", "Number"),
    F::f64("L:FSS_EXX_OVHD_EXLT_LANDING_NOSE_SWITCH", "Number"),
    F::f64("L:FSS_EXX_OVHD_EXLT_TAXI_NOSE_SWITCH", "Number"),
    F::f64("L:FSS_EXX_OVHD_EXLT_TAXI_SIDE_SWITCH", "Number"),
    // Overhead/PanelPsgrSigns.xml:104-111: 0 = Off, sonst On.
    F::f64("L:FSS_EXX_OVHD_PSGR_FSTN_BELT_SWITCH", "Number"),
    // Overhead/PanelAPUCtrl.xml:17-28: 0=Off 1=On 2=Start.
    F::f64("L:FSS_EXX_OVHD_APU_MASTER", "Number"),
    // Front/Front.xml:217-241: 0=RTO 1=OFF 2=LO 3=MED 4=HI.
    F::f64("L:FSS_EXX_AUTOBRAKE", "Number"),
    // Pedestal/Pedestal.xml:68-76: 0 = Off.
    F::f64("L:FSS_EXX_PARKBRAKE_BV_LEVER", "Number"),
    // Autopilot (19.10.2026, Entwurf): die Standard-`AUTOPILOT *`-SimVars
    // bewegten sich in Stephans E195-Luftmessung nicht. Zustand = die
    // FGP-Lampen; fss.wasm setzt die Namen aus `FSS_EXX_FGC_` + `LT_*`
    // zusammen. HubHop (E1XX, „Cpt Yoke AP Disc“) prüft `LT_AP` 1 ==.
    F::f64("L:FSS_EXX_FGC_LT_AP", "Number"),
    F::f64("L:FSS_EXX_FGC_LT_HDG", "Number"),
    F::f64("L:FSS_EXX_FGC_LT_NAV", "Number"),
    F::f64("L:FSS_EXX_FGC_LT_Alt", "Number"),
    F::f64("L:FSS_EXX_FGC_LT_APP", "Number"),
    // iniBuilds A330 (MSFS 2024), gemessen 26.09.2026: Strobe 0=ON 1=AUTO
    // 2=OFF, ATC-Wahlschalter 0=STBY 1=AUTO 2=ON. LVars — koennen nicht
    // abgelehnt werden, stehen deshalb VOR dem Standard-SimVar-Schwanz.
    F::f64("L:INI_STROBE_LIGHT_SWITCH", "Number"),
    F::f64("L:INI_TCAS_STBY_STATE", "Number"),
    // Bordbuch (26.09.2026): Sim-Uhrzeit fuer Tag/Nacht aus dem Sonnenstand.
    // Standard seit FSX (SDK „Environment Variables"), wird nicht abgelehnt
    // — darum VOR dem riskanten Standard-SimVar-Schwanz.
    F::f64("ZULU TIME", "Seconds"),
    F::f64("ZULU DAY OF YEAR", "Number"),
    F::f64("ZULU YEAR", "Number"),
    // FBW A32NX, gemessen 28.09.2026 mit „Flugzeug vermessen" (Pilot
    // Thorben2406): Parkbremse und APU bewegen die Standard-SimVars NICHT,
    // TCAS steht nur hier, der Strobe-Schalter unterscheidet AUTO von ON.
    F::f64("L:A32NX_PARK_BRAKE_LEVER_POS", "Number"),
    F::f64("L:A32NX_OVHD_APU_MASTER_SW_PB_IS_ON", "Number"),
    F::f64("L:A32NX_SWITCH_TCAS_POSITION", "Number"),
    F::f64("L:LIGHTING_STROBE_0", "Number"),
    // iniBuilds A380, gemessen 28.09.2026 im Reiseflug (Thomas): 1 = HDG-
    // Fenster gestrichelt (NAV, managed), 0 = HDG gewählt.
    F::f64("L:INI_FCU_HDG_DASHED", "Number"),
    // Fenix A320 CFM WF, gemessen 29.09.2026 im Reiseflug mit „Flugzeug
    // vermessen" (Pilot 25, Einreichung 2eef246e): die FCU-LAMPEN sind der
    // Zustand, die `L:S_FCU_*`-Tasten oben nur Tastendruecke (keine davon
    // ging in einem Schritt mit). Die Standard-AP-SimVars bewegten sich in
    // keinem Schritt — deshalb stand der Fenix-AP in allen Flug-Logs auf
    // „aus". AP1 1/0/1 + AP2 0/1/0 (nur AP1 → nur AP2 → nur AP1), AP2
    // 0/1/0/1 (ein AP → beide → ein AP → beide), A/THR 1/0/1, APPR 0/1/0,
    // HDG-Fenster gestrichelt 1/0/1 (NAV → HDG → NAV).
    F::f64("L:I_FCU_AP1", "Number"),
    F::f64("L:I_FCU_AP2", "Number"),
    F::f64("L:I_FCU_ATHR", "Number"),
    F::f64("L:I_FCU_APPR", "Number"),
    F::f64("L:B_FCU_HEADING_DASHED", "Number"),
    // FSS E-Jets: VREF-Marke des PFD (Kapitaen). Name belegt in der
    // YourControls-Definition „FlightSim Studio - Embraer E-Jet Series";
    // die Bedeutung (kt) prueft `landing_scoring::vref` an der Formel.
    F::f64("L:FSS_EXX_PFD_GV_AIRSPD_VREF_1", "Number"),
    // BlueBird 757 (26.10.2026): offizielle Hersteller-Liste
    // support.bluebirdsim.com/docs/simvars, Stand 21.10.2026 — Werte siehe
    // `AircraftProfile::BlueBird757`. Schalter-LVars, nicht die `_ON`-
    // Lampen (haengen an Strom/Lampentest); die Kabinen-Gurtlampe nur roh.
    // LVars — koennen nicht abgelehnt werden, darum VOR dem Standard-Schwanz.
    F::f64("L:B757_OVHD_SEATBELTS_SWITCH", "Number"),
    F::f64("L:B757_OVHD_NO_SMOKING_SWITCH", "Number"),
    F::f64("L:BBS757_PASS_SEAT_BELT_SIGNS_CABIN", "Number"),
    F::f64("L:B757_OVHD_BEACON_LIGHT", "Number"),
    F::f64("L:B757_OVHD_STROBE", "Number"),
    F::f64("L:B757_OVHD_NAV_LIGHTS", "Number"),
    F::f64("L:B757_OVHD_LOGO_BUTTON", "Number"),
    F::f64("L:B757_OVHD_WING_LIGHTS", "Number"),
    F::f64("L:B757_OVHD_LEFT_LANDING_LIGHT", "Number"),
    F::f64("L:B757_OVHD_RIGHT_LANDING_LIGHT", "Number"),
    F::f64("L:B757_OVHD_NOSE_LANDING_LIGHT", "Number"),
    F::f64("L:B757_OVHD_APU_SWITCH", "Number"),
    F::f64("L:BBS_AUTOBRAKE_KNOB", "Number"),
    F::f64("L:B757_PED_TCAS_MODE_KNOB", "Number"),
    F::f64("L:AT_ARM_SWITCH", "Number"),
    F::f64("L:B757_MCP_CMD_1_BUTTON", "Number"),
    F::f64("L:B757_MCP_CMD_2_BUTTON", "Number"),
    F::f64("L:B757_MCP_CMD_3_BUTTON", "Number"),
    F::f64("L:B757_MCP_HOLD_1_BUTTON", "Number"),
    F::f64("L:B757_MCP_HOLD_2_BUTTON", "Number"),
    F::f64("L:B757_MCP_LNAV_BUTTON", "Number"),
    F::f64("L:B757_MCP_LOC_BUTTON", "Number"),
    F::f64("L:B757_MCP_APP_BUTTON", "Number"),
    // Synaptic A220 (27.10.2026): eigene Licht- und Transponder-LVars laut
    // docs.synapticsim.com/pilots/simvars (Stand 24.10.2026). Nur zur
    // Gegenprobe ins Flug-Log (`cockpit_rohwerte`); ausgewertet werden
    // weiter die Standard-SimVars, die in echten A220-Fluegen stimmen.
    F::f64("L:A22X Nav Lights", "Bool"),
    F::f64("L:A22X Beacon Lights", "Bool"),
    F::f64("L:A22X Strobe Lights", "Bool"),
    F::f64("L:A22X Logo Lights", "Bool"),
    F::f64("L:A22X Taxi Lights", "Enum"),
    F::f64("L:A22X L Landing Lights", "Bool"),
    F::f64("L:A22X R Landing Lights", "Bool"),
    F::f64("L:A22X Nose Landing Lights", "Bool"),
    F::f64("L:A22X Transponder Mode", "Enum"),
    // 09.12.2026 Fenix-RMP (F6): Der Fenix haelt COM ACTIVE/STANDBY nicht
    // mit dem RMP gleich. Frequenz in kHz, -1 ohne Strom; RMP1 = COM1,
    // RMP2 = COM2 (vpilot-handoff RadioSimConnectClient.cs, mrlm-net/simconnect
    // docs/systems.md). Fremde Muster lesen 0. Steht als letzte LVar VOR den
    // riskanten Standard-SimVars (s4_070): eine abgelehnte SimVar schneidet
    // den Block ab, LVars werden nie abgelehnt.
    F::f64("L:N_PED_RMP1_ACTIVE", "Number"),
    F::f64("L:N_PED_RMP1_STDBY", "Number"),
    F::f64("L:N_PED_RMP2_ACTIVE", "Number"),
    F::f64("L:N_PED_RMP2_STDBY", "Number"),
    // HubHop-Abgleich (22.12.2026): fehlende Zustaende je Muster. Vor dem
    // riskanten Standard-Schwanz, weil LVars nie abgelehnt werden.
    // iFly 737 MAX 8: MCP-Lampen (`*_LIGHT_VAL` 0/1) und Schalter (`*_SW_VAL`, 0/10/20).
    F::f64("L:VC_HDG_SEL_SW_LIGHT_VAL", "Number"),
    F::f64("L:VC_LNAV_SW_LIGHT_VAL", "Number"),
    F::f64("L:VC_VOR_LOC_SW_LIGHT_VAL", "Number"),
    F::f64("L:VC_APP_SW_LIGHT_VAL", "Number"),
    F::f64("L:VC_ALT_HLD_SW_LIGHT_VAL", "Number"),
    F::f64("L:VC_VNAV_SW_LIGHT_VAL", "Number"),
    F::f64("L:VC_LVL_CHG_SW_LIGHT_VAL", "Number"),
    F::f64("L:VC_VS_SW_LIGHT_VAL", "Number"),
    F::f64("L:VC_N1_SW_LIGHT_VAL", "Number"),
    F::f64("L:VC_SPEED_SW_LIGHT_VAL", "Number"),
    F::f64("L:VC_No_Smoking_SW_VAL", "Number"),
    F::f64("L:VC_Wing_Light_SW_VAL", "Number"),
    F::f64("L:VC_Wheel_Well_Light_SW_VAL", "Number"),
    F::f64("L:VC_Landing_Light_1_SW_VAL", "Number"),
    F::f64("L:VC_Landing_Light_2_SW_VAL", "Number"),
    // PMDG 737 ohne SDK: MCP-Lampen, Warnlampen, NO SMOKING 0/50/100.
    F::f64("L:ngx_MCP_CMDA", "Number"),
    F::f64("L:ngx_MCP_CMDB", "Number"),
    F::f64("L:ngx_MCP_ATArm", "Number"),
    F::f64("L:ngx_MCP_VNav", "Number"),
    F::f64("L:ngx_MCP_LNav", "Number"),
    F::f64("L:ngx_MCP_VORLock", "Number"),
    F::f64("L:ngx_MCP_LvlChg", "Number"),
    F::f64("L:ngx_MCP_HdgSel", "Number"),
    F::f64("L:ngx_MCP_App", "Number"),
    F::f64("L:ngx_MCP_AltHold", "Number"),
    F::f64("L:switch_3481_73X", "Number"),
    F::f64("L:switch_3471_73X", "Number"),
    F::f64("L:switch_103_73X", "Number"),
    // PMDG 777 ohne SDK: MCP-Lampen, Warnlampen, NO SMOKING 0/50/100.
    F::f64("L:switch_2031_a", "Number"),
    F::f64("L:switch_2291_a", "Number"),
    F::f64("L:switch_2071_a", "Number"),
    F::f64("L:switch_2111_a", "Number"),
    F::f64("L:switch_2191_a", "Number"),
    F::f64("L:switch_2261_a", "Number"),
    F::f64("L:switch_2271_a", "Number"),
    F::f64("L:switch_2281_a", "Number"),
    F::f64("L:switch_1771_a", "Number"),
    F::f64("L:switch_1772_a", "Number"),
    F::f64("L:switch_29_a", "Number"),
    // FBW A32NX/A380X: Warnlampen 0/1, NO SMOKING 0=ON 1=AUTO 2=OFF (FBW-Doku).
    F::f64("L:A32NX_MASTER_CAUTION", "Number"),
    F::f64("L:A32NX_MASTER_WARNING", "Number"),
    F::f64("L:XMLVAR_SWITCH_OVHD_INTLT_NOSMOKING_Position", "Number"),
    // iniBuilds: NO SMOKING 0=ON 1=AUTO 2=OFF, Fluegellicht (nur Rohwert), Enteisung A350/A380 und A330.
    F::f64("L:INI_NO_SMOKING_SWITCH", "Number"),
    F::f64("L:INI_LIGHTS_WING", "Number"),
    F::f64("L:INI_ENG_ANTI_ICE1_STATE", "Number"),
    F::f64("L:INI_ENG_ANTI_ICE2_STATE", "Number"),
    F::f64("L:INI_ENG_ANTI_ICE3_STATE", "Number"),
    F::f64("L:INI_ENG_ANTI_ICE4_STATE", "Number"),
    F::f64("L:INI_WING_ANTI_ICE1_STATE", "Number"),
    F::f64("L:INI_ENG1_ANTI_ICE", "Number"),
    F::f64("L:INI_ENG2_ANTI_ICE", "Number"),
    F::f64("L:INI_WING_ANTI_ICE", "Number"),
    // FSLabs: ON-Lampe der Fluegelenteisung.
    F::f64("L:VC_OVHD_AI_WING_ANTI_ICE_BUTTON_BOT", "Number"),
    // FSS E-Jet: A/T-Lampe; die uebrigen nur als Rohwerte (Bedeutung unbestaetigt).
    F::f64("L:FSS_EXX_FGC_LT_AT", "Number"),
    F::f64("L:FSS_EXX_OVHD_HEATING_ICE_ENG1_BTN", "Number"),
    F::f64("L:FSS_EXX_OVHD_HEATING_ICE_ENG2_BTN", "Number"),
    F::f64("L:FSS_EXX_MASTER_CAUT", "Number"),
    F::f64("L:FSS_EXX_MASTER_WARN", "Number"),
    F::f64("L:FSS_EXX_SIGNLIGHT_NOSMOKING", "Number"),
    // BlueBird 757: Enteisungstasten (Schalter, nicht die `_ON`-Lampen), uebrige MCP-Lampen.
    F::f64("L:B757_OVHD_ANTI_ICE_L_ENG_BUTTON", "Number"),
    F::f64("L:B757_OVHD_ANTI_ICE_R_ENG_BUTTON", "Number"),
    F::f64("L:B757_OVHD_ANTI_ICE_WING_BUTTON", "Number"),
    F::f64("L:B757_MCP_VNAV_BUTTON", "Number"),
    F::f64("L:B757_MCP_FLCH_BUTTON", "Number"),
    F::f64("L:B757_MCP_VS_BUTTON", "Number"),
    F::f64("L:B757_MCP_SPD_BUTTON", "Number"),
    F::f64("L:B757_MCP_THR_BUTTON", "Number"),
    // TFDi MD-11: Warnlampen, ON-Lampen der Enteisung, Kabinenschild.
    F::f64("L:MD11_GSL_MST_CAUT_LT", "Number"),
    F::f64("L:MD11_GSL_MST_WRN_LT", "Number"),
    F::f64("L:MD11_OVHD_AICE_ENG1_ON_LT", "Number"),
    F::f64("L:MD11_OVHD_AICE_ENG2_ON_LT", "Number"),
    F::f64("L:MD11_OVHD_AICE_ENG3_ON_LT", "Number"),
    F::f64("L:MD11_OVHD_AICE_WING_ON_LT", "Number"),
    F::f64("L:MD11_CAB_NOSMOKE_LT", "Number"),
    // Microsoft ATR 42/72-600: Warnlampen (Modi und Schilder: `profile/msfs.json`).
    F::f64("L:MSATR_FWS_MASTER_CAUT_LT", "Number"),
    F::f64("L:MSATR_FWS_MASTER_WARN_LT", "Number"),
    // iniBuilds A350/A380: ALT-Lampe am FCU, am A350-1000 gemessen 28.09.2026.
    F::f64("L:INI_LEVEL_OFF_LIGHT", "Number"),
    // Aerosoft A346: ALT-Lampe am FCU (HubHop), neben `L:AB_AP_*_LIGHT_ON`.
    F::f64("L:AB_AP_ALT_LIGHT_ON", "Number"),
    // Landelicht-Schalter (HubHop): `LIGHT LANDING ON:1/:2` klebt bei PMDG ohne
    // SDK und beim A346 auf AN (75 Tage Fluege). 737: 0=aus 100=an, bei den
    // einfahrbaren (111/112) 50=ausgefahren, aber aus. 777: != 0. A346: 0/1.
    F::f64("L:switch_111_73X", "Number"),
    F::f64("L:switch_112_73X", "Number"),
    F::f64("L:switch_113_73X", "Number"),
    F::f64("L:switch_114_73X", "Number"),
    F::f64("L:switch_22_a", "Number"),
    F::f64("L:switch_23_a", "Number"),
    F::f64("L:switch_24_a", "Number"),
    F::f64("L:AB_VC_OVH_EXTLIGHT_LANDING_SW", "Number"),
    // Standardprofil (22.12.2026): Variablen der Asobo-Bausteine, laut HubHop in
    // 4 bis 15 Mustern. Ausgewertet wird nur Baro STD, der Rest laeuft roh mit.
    F::f64("L:XMLVAR_Baro1_ForcedToSTD", "Number"),
    F::f64("L:LIGHTING_LANDING_1", "Number"),
    F::f64("L:LIGHTING_LANDING_2", "Number"),
    F::f64("L:LIGHTING_TAXI_1", "Number"),
    F::f64("L:LIGHTING_STROBE_1", "Number"),
    F::f64("L:LIGHTING_BEACON_1", "Number"),
    F::f64("L:LIGHTING_NAV_1", "Number"),
    F::f64("L:LIGHTING_LOGO_1", "Number"),
    F::f64("L:LIGHTING_WING_1", "Number"),
    F::f64("L:DEICE_Pitot_1", "Number"),
    F::f64("L:XMLVAR_Autopilot_1_Status", "Number"),
    // 23.12.2026, zweite Suchrunde. A350 (HubHop): 0=AUTO 1=ON.
    F::f64("L:INI_PROBE_WINDOW_HEAT1_STATE", "Number"),
    // iniBuilds A320neo/A321LR (HubHop „FCU LOC/APPR Button Annunciator“).
    F::f64("L:INI_LOCALIZER_BUTTON", "Number"),
    F::f64("L:INI_APPROACH_BUTTON", "Number"),
    // BlueBird 757: MASTER-Lampen (msfs-blind-assist, Bbs757LightTable).
    F::f64("L:BBS_CA_MASTER_WARNING", "Number"),
    F::f64("L:BBS_CA_MASTER_CAUTION", "Number"),
    // Aerosoft A340-600 (HubHop): Fluegellicht 0/1, Strobe 0 OFF 1 AUTO 2 ON.
    F::f64("L:AB_VC_OVH_EXTLIGHT_WING_SW", "Number"),
    F::f64("L:AB_VC_OVH_EXTLIGHT_STROBE_SW", "Number"),
    // 23.12.2026, dritte Suchrunde. A220 laut Hersteller-Doku; FSS-FMA und
    // -Sonden sowie die A340-Namen laufen nur roh, bis Fluege sie klaeren.
    F::f64("L:A22X Wing Insp Lights", "Number"),
    F::f64("L:FSS_EXX_OVHD_EXLT_INSP_SWITCH", "Number"),
    F::f64("L:FSS_EXX_PFD_GV_FMA_LATERAL_FD_MODE_1", "Number"),
    F::f64("L:FSS_EXX_PFD_GV_FMA_LATERAL_FD_MODE_ARM_1", "Number"),
    F::f64("L:FSS_EXX_PFD_GV_FMA_VERTICAL_FD_MODE_1", "Number"),
    F::f64("L:FSS_EXX_PFD_GV_FMA_VERTICAL_FD_MODE_ARM_1", "Number"),
    F::f64("L:FSS_EXX_PFD_GV_FMA_AT_STATUS", "Number"),
    F::f64("L:FSS_EXX_PFD_GV_FMA_AT_ACTIVE", "Number"),
    F::f64("L:FSS_EXX_PFD_GV_FMA_AT_ARMED", "Number"),
    F::f64("L:FSS_EXX_ADS_HEATER", "Number"),
    F::f64("L:BBS_AUTO_THROTTLE", "Number"),
    F::f64("L:switch_3951_73X", "Number"),
    F::f64("L:INI_WING_LIGHT_SWITCH", "Number"),
    F::f64("L:INI_AUTOTHROTTLE_ARMED", "Number"),
    F::f64("L:INI_MCU_HDG_SEL_LIGHT", "Number"),
    F::f64("L:INI_MCU_NAV_LIGHT", "Number"),
    // iniBuilds A330/A32x: senkrechte Betriebsart; FSLabs: Rauchverbot.
    F::f64("L:FMGS_vertical_mode", "Number"),
    F::f64("L:VC_OVHD_SIGNS_NoSmoking_Switch", "Number"),
    // iniBuilds-FCU (Mode-S-Plugin fuer VATSIM, am A380 live geprueft
    // 22.12.2026; Namen in der A380-LVar-Liste von cpuwolf).
    F::f64("L:INI_TRACK_FPA_STATE", "Number"),
    F::f64("L:INI_FCU_VS_DASHED", "Number"),
    F::f64("AUTOPILOT VERTICAL HOLD", "Bool"),
    F::f64("L:INI_SIGNS_NO_MOBILE", "Number"),
    // Fenix und FSLabs: Bedienfeld fuer die Betriebsart (Mode-S-Plugin,
    // dort an A320 CFM und A321neo PW geprueft; I_FCU_LOC: FlightFabric).
    F::f64("L:B_FCU_TRACK_FPA_MODE", "Number"),
    F::f64("L:B_FCU_VERTICALSPEED_DASHED", "Number"),
    F::f64("L:I_FCU_LOC", "Number"),
    F::f64("L:FSL_FCU_TRKFPA", "Number"),
    F::f64("L:FSL_FCU_VS_DASHED", "Number"),
    // APU: `APU PCT RPM` steht bei Fenix, PMDG und A220 dauerhaft auf 0
    // (139 Fluege, 02.-23.12.2026). Fenix: oberes Feld der START-Taste =
    // AVAIL (HubHop). A220: Skala unbelegt, nur roh.
    F::f64("L:I_OH_ELEC_APU_START_U", "Number"),
    F::f64("L:A22X APU RPM", "Number"),
    // Lernpaket vmsACARS (29.09.2026), AP1a: zweiter G-Kanal. vmsACARS 3
    // benotet die Landung unter MSFS aus `SEMIBODY LOADFACTOR Y` statt aus
    // `G FORCE`; unser `G FORCE` laeuft rund 614 ms hinter der Sinkrate
    // her. Erst nur mitschreiben und vergleichen, die Note bleibt bei
    // `G FORCE`. Standard seit FSX, wird nicht abgelehnt — darum VOR dem
    // riskanten Standard-SimVar-Schwanz.
    F::f64("SEMIBODY LOADFACTOR Y", "Number"),
    // Standard-SimVars. SEATBELTS/TRANSPONDER STATE dienen als Rueckfall fuer
    // die Muster, die sie laut Paket bedienen (siehe Mapping); alle drei
    // laufen zusaetzlich roh ins Flug-Log. GANZ ans Ende: anders als LVars
    // kann SimConnect eine SimVar ablehnen (MSFS 2020 kennt nicht jede),
    // dann fehlt der Schwanz ab hier — davor verrutscht nichts. Die
    // riskanteste (TRANSPONDER STATE, erst spaet im SDK) steht ganz am
    // Tabellenende, hinter den Landelichtern.
    F::f64("AUTO BRAKE SWITCH CB", "Number"),
    F::f64("CABIN SEATBELTS ALERT SWITCH", "Bool"),
    // Runde 3: indizierte Landelichter. `LIGHT LANDING` (ohne Index) sieht
    // nur den ersten Kreis; Black Square schaltet links/rechts ueber
    // `(1 K:LANDING_LIGHTS_SET)` / `(2 K:LANDING_LIGHTS_SET)` (Baron
    // Professional User Guide 2025, S. 142ff) — Audit: Baron 0 %, Bonanza
    // 0–42 %, Commander 7 % Landelicht unter 10 000 ft. Dokumentierte
    // indizierte Form laut SDK (Aircraft_System_Variables, Lights):
    // "LIGHT LANDING ON … Use landing [lightdef] index". Ans Ende gehaengt,
    // damit keine bestehende Position sich verschiebt; fehlen sie im Block,
    // bleiben sie None.
    F::f64("LIGHT LANDING ON:1", "Bool"),
    F::f64("LIGHT LANDING ON:2", "Bool"),
    // Ueberziehgeschwindigkeit in Landekonfiguration aus dem Flugmodell —
    // nur mitgeschrieben, siehe `SimSnapshot::design_vs0_kt`.
    F::f64("DESIGN SPEED VS0", "knots"),
    // 08.12.2026 VATSIM-Funkfeld (vPilot-Bruecke): Standby, Senden, Hoeren.
    // Ans Ende gehaengt wie oben; fehlen sie im Block, bleiben sie None.
    F::f64("COM STANDBY FREQUENCY:1", "MHz"),
    F::f64("COM STANDBY FREQUENCY:2", "MHz"),
    F::f64("COM TRANSMIT:1", "Bool"),
    F::f64("COM TRANSMIT:2", "Bool"),
    F::f64("COM RECEIVE:1", "Bool"),
    F::f64("COM RECEIVE:2", "Bool"),
    // 16.10.2026: TRANSPONDER STATE:1 (erst spaet im SDK, MSFS 2020 kann es
    // ablehnen) steht in `OPTIONALE_FELDER` — eine Ablehnung trifft dort
    // nur diesen Wert.
];

/// SimVars, die nicht jeder Simulator kennt — jede in einer EIGENEN
/// Data-Definition mit eigener Anfrage (`OPTIONAL_DEFINITION_BASE + i`).
///
/// ⚠ Nie in `TELEMETRY_FIELDS`: SimConnect laesst ein abgelehntes Datum
/// aus dem Block WEG, alles dahinter rueckt nach vorn. MSFS 2020 kennt
/// `FUEL TOTAL QUANTITY WEIGHT EX1` nicht; solange es Feld 36 der
/// Hauptdefinition war, stand bei Pilot 15 (27 Fluege ab 02.10.2026) ab
/// dort jeder Wert auf dem Platz seines Nachfolgers — Windrichtung =
/// Windstaerke, Windstaerke = QNH, TOTAL WEIGHT = Leergewicht. Hier
/// bleibt eine Ablehnung auf ihr eigenes Feld beschraenkt (None).
pub const OPTIONALE_FELDER: &[TelemetryField] = &[
    F::f64("FUEL TOTAL QUANTITY WEIGHT EX1", "pounds"),
    F::f64("TRANSPONDER STATE:1", "Number"),
    // F7 (VATSIM): Strom am Funkgerät statt Avionik-Hauptschalter, den viele
    // Airliner nicht nutzen. Optional, weil nicht jedes Flugzeug den Kreis führt.
    F::f64("CIRCUIT NAVCOM1 ON", "Bool"),
    // HubHop-Abgleich 22.12.2026: Standard-SimVars, die Muster ohne eigenes
    // Profil bedienen (CJ4, PC-12, Vision Jet, Concorde …).
    F::f64("LIGHT WING", "Bool"),
    F::f64("AUTOPILOT THROTTLE ARM", "Bool"),
    F::f64("CABIN NO SMOKING ALERT SWITCH", "Bool"),
    F::f64("MASTER CAUTION ACTIVE", "Bool"),
    F::f64("MASTER CAUTION ACKNOWLEDGED", "Bool"),
    F::f64("MASTER WARNING ACTIVE", "Bool"),
    F::f64("MASTER WARNING ACKNOWLEDGED", "Bool"),
    // Standardprofil: Umkehrschub (ausgewertet), FCU-Werte (nur roh).
    F::f64("TURB ENG REVERSE NOZZLE PERCENT:1", "Percent"),
    F::f64("TURB ENG REVERSE NOZZLE PERCENT:2", "Percent"),
    F::f64("AUTOPILOT ALTITUDE LOCK VAR", "Feet"),
    F::f64("AUTOPILOT HEADING LOCK DIR", "Degrees"),
    // TFDi MD-11: Landelicht-Schalter am Rumpf 0 RETRACT, 1 ausgefahren aus,
    // 2 ON (FlightFabric, 23.12.2026; Namensreihe wie die Anschnallzeichen).
    F::f64("L:MD11_OVHD_LTS_LDG_L_SW", "Number"),
    F::f64("L:MD11_OVHD_LTS_LDG_R_SW", "Number"),
];
/// Index von `FUEL TOTAL QUANTITY WEIGHT EX1` in `OPTIONALE_FELDER`.
pub const OPT_FUEL_EX1: usize = 0;
/// Index von `TRANSPONDER STATE:1` in `OPTIONALE_FELDER`.
pub const OPT_TRANSPONDER_STATE: usize = 1;
/// Index von `CIRCUIT NAVCOM1 ON` in `OPTIONALE_FELDER`.
pub const OPT_NAVCOM1_STROM: usize = 2;
/// Index von `LIGHT WING` in `OPTIONALE_FELDER`.
pub const OPT_LIGHT_WING: usize = 3;
/// Index von `AUTOPILOT THROTTLE ARM` in `OPTIONALE_FELDER`.
pub const OPT_AT_ARM: usize = 4;
/// Index von `CABIN NO SMOKING ALERT SWITCH` in `OPTIONALE_FELDER`.
pub const OPT_NO_SMOKING: usize = 5;
/// Index von `MASTER CAUTION ACTIVE`; `… ACKNOWLEDGED` folgt direkt.
pub const OPT_MASTER_CAUTION: usize = 6;
/// Index von `MASTER WARNING ACTIVE`; `… ACKNOWLEDGED` folgt direkt.
pub const OPT_MASTER_WARNING: usize = 8;
/// Index von `TURB ENG REVERSE NOZZLE PERCENT:1`; `:2` folgt direkt.
pub const OPT_UMKEHRSCHUB: usize = 10;
/// Index von `AUTOPILOT ALTITUDE LOCK VAR`; `… HEADING LOCK DIR` folgt direkt.
pub const OPT_FCU_ROH: usize = 12;
/// Index von `L:MD11_OVHD_LTS_LDG_L_SW`; `…_R_SW` folgt direkt.
pub const OPT_MD11_LDG: usize = 14;

/// Werte der optionalen Definitionen, je Feld `None`, solange (oder weil)
/// der Simulator nichts liefert.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct OptionaleWerte(pub [Option<f64>; OPTIONALE_FELDER.len()]);

impl OptionaleWerte {
    /// Block der optionalen Definition `idx` einlesen (genau ein f64).
    pub fn einlesen(&mut self, idx: usize, bytes: &[u8]) {
        if let Some(platz) = self.0.get_mut(idx) {
            *platz = read_f64(bytes, 0).filter(|v| v.is_finite());
        }
    }
}

/// Bytes eines vollstaendigen Hauptblocks ohne die `ausgelassen`en Felder.
pub fn blocklaenge(ausgelassen: &[usize]) -> usize {
    TELEMETRY_FIELDS
        .iter()
        .enumerate()
        .filter(|(i, _)| !ausgelassen.contains(i))
        .map(|(_, f)| f.kind.size())
        .sum()
}

/// Paketkennungen der `AddToDataDefinition`-Aufrufe der Hauptdefinition,
/// in Registrierungsreihenfolge.
///
/// Entscheidet NICHT ueber das Lesen eines Blocks, sondern nur, welches
/// Feld beim naechsten Registrieren ausgelassen wird: Lehnt der Simulator
/// ein Hauptfeld ab, rueckt alles dahinter nach vorn — jeder Block waere
/// zu kurz und wuerde verworfen. Ohne Auslassen hiesse das Neuverbinden
/// mit derselben Definition, also Dauerausfall.
#[derive(Debug, Default)]
pub struct Paketbuch {
    /// (Index in `TELEMETRY_FIELDS`, Paketkennung falls ermittelbar).
    eintraege: Vec<(usize, Option<u32>)>,
}

impl Paketbuch {
    pub fn registriert(&mut self, feld: usize, send_id: Option<u32>) {
        self.eintraege.push((feld, send_id));
    }

    /// Feld zur Paketkennung einer Ausnahme. Scheiterte
    /// `GetLastSentPacketID` fuer dieses Feld, wird die Kennung aus dem
    /// naechsten bekannten Nachbarn abgeleitet: Die Aufrufe laufen ohne
    /// anderes Paket dazwischen, die Kennungen sind fortlaufend.
    pub fn feld(&self, send_id: u32) -> Option<usize> {
        if let Some((feld, _)) = self.eintraege.iter().find(|(_, id)| *id == Some(send_id)) {
            return Some(*feld);
        }
        let (pos, id) = self
            .eintraege
            .iter()
            .enumerate()
            .filter_map(|(pos, (_, id))| id.map(|id| (pos as i64, id as i64)))
            .min_by_key(|(_, id)| (send_id as i64 - id).abs())?;
        let ziel = pos + (send_id as i64 - id);
        let (feld, eigene) = self.eintraege.get(usize::try_from(ziel).ok()?)?;
        // Hat das Ziel eine eigene, andere Kennung, passt die Ableitung nicht.
        eigene.is_none().then_some(*feld)
    }
}

/// Ergebnis von [`hauptdefinition_registrieren`].
#[derive(Debug, Default)]
pub struct Registrierung {
    /// Nicht registrierte Felder: vorab ausgelassen oder synchron abgelehnt.
    pub ausgelassen: Vec<usize>,
    /// Davon bei DIESER Registrierung synchron abgelehnt (fuers Log).
    pub sofort_abgelehnt: Vec<usize>,
    /// HRESULT je Eintrag in `sofort_abgelehnt`, gleiche Reihenfolge.
    pub sofort_hr: Vec<i32>,
    pub pakete: Paketbuch,
    /// `Some`: die Verbindung riss beim Registrieren ab. Dann ist NICHTS
    /// registriert, und `ausgelassen` ist die uebergebene Liste — keine
    /// Ablehnung dieser Verbindung darf in eine spaetere wandern.
    pub abriss: Option<Abriss>,
}

/// Abgebrochene Registrierung: tote Verbindung statt Einzelablehnung.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Abriss {
    /// HRESULT des letzten gescheiterten Aufrufs.
    pub hr: i32,
    /// Versuchte Aufrufe bis zum Abbruch (vorab ausgelassene zaehlen nicht).
    pub versucht: usize,
}

/// Registriert die Hauptdefinition ueber `hinzufuegen` (je Feld ein
/// `AddToDataDefinition`: `Ok(Paketkennung)` oder `Err(HRESULT)`).
///
/// ⚠ Ein synchron abgelehntes Feld wird NICHT zum Abbruch: es kommt in
/// `ausgelassen`, Parser und Laengenwaechter rechnen ohne es. Frueher
/// brach die Registrierung ab, und jede Neuverbindung scheiterte an
/// derselben SimVar — Dauerausfall.
///
/// ⚠ Scheitern [`crate::handle_frist::ABRISS_NACH_FEHLERN_IN_FOLGE`]
/// Aufrufe in Folge, ist die Verbindung tot (MSFS beendet sich): sofort
/// abbrechen, statt jedes weitere Feld zu versuchen und als ausgelassen
/// zu fuehren (Feldbefund 13.11.2026: 422 Fehler in 7 ms).
pub fn hauptdefinition_registrieren(
    ausgelassen: &[usize],
    mut hinzufuegen: impl FnMut(&TelemetryField) -> Result<Option<u32>, i32>,
) -> Registrierung {
    let mut r = Registrierung {
        ausgelassen: ausgelassen.to_vec(),
        ..Default::default()
    };
    let mut waechter = crate::handle_frist::Abrisswaechter::default();
    let mut versucht = 0;
    for (idx, feld) in TELEMETRY_FIELDS.iter().enumerate() {
        if ausgelassen.contains(&idx) {
            continue;
        }
        versucht += 1;
        match hinzufuegen(feld) {
            Ok(send_id) => {
                waechter.erfolg();
                r.pakete.registriert(idx, send_id);
            }
            Err(hr) => {
                if waechter.fehler() {
                    return Registrierung {
                        ausgelassen: ausgelassen.to_vec(),
                        abriss: Some(Abriss { hr, versucht }),
                        ..Default::default()
                    };
                }
                r.ausgelassen.push(idx);
                r.sofort_abgelehnt.push(idx);
                r.sofort_hr.push(hr);
            }
        }
    }
    r
}

/// Nach so vielen verworfenen Hauptbloecken in Folge (~10 s bei
/// VISUAL_FRAME) wird neu verbunden und neu registriert.
pub const NEU_VERBINDEN_NACH_VERWORFENEN: u32 = 300;

/// Was mit einem Hauptblock geschieht.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blockpruefung {
    Lesen,
    /// Zu kurz — NIE parsen. `erstmals`: einmal je Verbindung loggen.
    Verwerfen {
        erstmals: bool,
    },
    /// Anhaltend zu kurz: neu verbinden statt verschoben lesen.
    NeuVerbinden,
}

/// Laengenwaechter fuer den Hauptblock einer Verbindung.
///
/// ⚠ Zu kurz heisst: ein Datum der Hauptdefinition wurde abgelehnt, ab
/// dort stuende jedes Feld auf dem Platz seines Nachfolgers. Laenger ist
/// unbedenklich — gelesen wird ab Byte 0, eine Verschiebung entsteht nur
/// durch ein FEHLENDES Datum.
#[derive(Debug, Default)]
pub struct Blockwaechter {
    pub verworfen_in_folge: u32,
    pub verworfen_gesamt: u64,
}

impl Blockwaechter {
    pub fn pruefen(&mut self, laenge: usize, erwartet: usize) -> Blockpruefung {
        if laenge >= erwartet {
            self.verworfen_in_folge = 0;
            return Blockpruefung::Lesen;
        }
        self.verworfen_in_folge += 1;
        self.verworfen_gesamt += 1;
        if self.verworfen_in_folge >= NEU_VERBINDEN_NACH_VERWORFENEN {
            Blockpruefung::NeuVerbinden
        } else {
            Blockpruefung::Verwerfen {
                erstmals: self.verworfen_gesamt == 1,
            }
        }
    }
}

// Helper builders so the table above stays compact.
struct F;
impl F {
    const fn str(name: &'static str, unit: &'static str) -> TelemetryField {
        TelemetryField {
            name,
            unit,
            kind: FieldKind::String256,
        }
    }
    const fn f64(name: &'static str, unit: &'static str) -> TelemetryField {
        TelemetryField {
            name,
            unit,
            kind: FieldKind::Float64,
        }
    }
    const fn bool(name: &'static str) -> TelemetryField {
        TelemetryField {
            name,
            unit: "bool",
            kind: FieldKind::Int32,
        }
    }
}

/// Decoded telemetry — one snapshot's worth of values, before the
/// final mapping into [`SimSnapshot`].
#[derive(Debug, Default)]
pub struct Telemetry {
    pub title: String,
    pub atc_model: String,
    pub atc_id: String,

    pub lat: f64,
    pub lon: f64,
    pub altitude_msl_ft: f64,
    pub altitude_agl_ft: f64,
    /// v0.7.17 (B-003) — INDICATED ALTITUDE (cockpit PFD reading,
    /// baro-corrected). 0.0 when the SimVar is absent.
    pub altitude_indicated_ft: f64,
    /// v0.7.17 (B-003) — PRESSURE ALTITUDE (always STD). 0.0 when absent.
    pub altitude_pressure_ft: f64,

    pub heading_true_deg: f64,
    pub heading_magnetic_deg: f64,
    pub pitch_deg: f64,
    pub bank_deg: f64,
    pub vertical_speed_fpm: f64,
    /// Body-frame velocity components in feet per second. Used to
    /// compute sideslip / crab angle natively at touchdown.
    pub velocity_body_x_fps: f64,
    pub velocity_body_z_fps: f64,

    pub groundspeed_kt: f64,
    pub indicated_airspeed_kt: f64,
    pub true_airspeed_kt: f64,
    pub g_force: f64,
    /// Body-frame wind components in knots. Positive aircraft_wind_x
    /// = crosswind from the right; positive aircraft_wind_z = tailwind.
    pub aircraft_wind_x_kt: f64,
    pub aircraft_wind_z_kt: f64,

    pub on_ground: bool,
    pub parking_brake: bool,
    pub stall_warning: bool,
    pub overspeed_warning: bool,
    pub gear_position: f64,
    pub flaps_position: f64,
    pub eng1_firing: bool,
    pub eng2_firing: bool,
    pub eng3_firing: bool,
    pub eng4_firing: bool,
    /// v0.13.17: N1 je Triebwerk (TURB ENG N1:1..4). Fallback-Signal fuer
    /// `engines_running`, wenn `GENERAL ENG COMBUSTION` konstant 0 liefert
    /// (siehe TELEMETRY_FIELDS-Kommentar). Skala je Addon 0-1 ODER 0-100;
    /// die Auswertung normalisiert.
    pub n1_pct_1: f64,
    pub n1_pct_2: f64,
    pub n1_pct_3: f64,
    pub n1_pct_4: f64,

    pub fuel_total_lb_ex1: f64,
    pub fuel_total_lb_legacy: f64,
    pub total_weight_lb: f64,
    pub empty_weight_lb: f64,

    pub wind_direction_deg: f64,
    pub wind_speed_kt: f64,
    pub qnh_hpa: f64,
    pub oat_c: f64,
    pub tat_c: f64,
    pub mach: f64,

    pub transponder_bcd: f64,
    pub com1_mhz: f64,
    pub com2_mhz: f64,
    pub nav1_mhz: f64,
    pub nav2_mhz: f64,

    pub light_landing: bool,
    pub light_beacon: bool,
    pub light_strobe: bool,
    pub light_taxi: bool,
    pub light_nav: bool,
    pub light_logo: bool,

    pub ap_master: bool,
    pub ap_heading: bool,
    pub ap_altitude: bool,
    pub ap_nav: bool,
    pub ap_approach: bool,

    pub eng1_ff_pph: f64,
    pub eng2_ff_pph: f64,
    pub eng3_ff_pph: f64,
    pub eng4_ff_pph: f64,

    pub spoilers_handle_position: f64,
    pub spoilers_armed: bool,

    pub pushback_state: f64,

    pub apu_switch: bool,
    pub apu_pct_rpm: f64,
    pub battery_master: bool,
    pub avionics_master: bool,
    pub pitot_heat: bool,
    pub eng1_anti_ice: bool,
    pub eng2_anti_ice: bool,
    pub eng3_anti_ice: bool,
    pub eng4_anti_ice: bool,
    pub structural_deice: bool,

    // FBW A32NX LVars
    pub fbw_xpdr: f64,
    pub fbw_ap_active: f64,
    pub fbw_ap_hdg: f64,
    pub fbw_ap_alt: f64,
    pub fbw_ap_nav: f64,
    pub fbw_ap_appr: f64,
    pub fbw_total_fuel_kg: f64,

    // Fenix A320 LVars
    pub fnx_beacon: f64,
    pub fnx_strobe: f64,
    pub fnx_nav_logo: f64,
    pub fnx_park_brake: f64,
    pub fnx_signs_seatbelts: f64,
    pub fnx_signs_smoking: f64,
    pub fnx_apu_master: f64,
    pub fnx_apu_start: f64,
    pub fnx_eng1_anti_ice: f64,
    pub fnx_eng2_anti_ice: f64,
    pub fnx_wing_anti_ice: f64,
    pub fnx_probe_heat: f64,
    pub fnx_bat1: f64,
    pub fnx_bat2: f64,
    pub fnx_ext_pwr: f64,
    pub fnx_fcu_ap1: f64,
    pub fnx_fcu_ap2: f64,
    pub fnx_fcu_appr: f64,
    pub fnx_fcu_athr: f64,
    pub fnx_fcu_alt: f64,
    pub fnx_fcu_hdg: f64,
    pub fnx_fcu_spd: f64,
    pub fnx_fcu_vs: f64,
    pub fnx_autobrake_lo: f64,
    pub fnx_autobrake_med: f64,
    pub fnx_autobrake_max: f64,

    // v0.7.16 Fenix A32x extension LVars (read-only).
    pub fnx_ext_lt_wing: f64,
    pub fnx_ext_lt_rwy_turnoff: f64,
    pub fnx_ext_lt_landing_l: f64,
    pub fnx_ext_lt_landing_r: f64,
    pub fnx_ext_lt_landing_both: f64,
    pub fnx_ext_lt_nose: f64,
    pub fnx_fc_flaps_lever: f64,

    // v0.13.13: FSReborn Phenom 300E Engine-Knob-State (0=STOP, 1=RUN,
    // 2=START). Wird in `telemetry_to_snapshot` als Quelle fuer
    // engines_running genutzt wenn AircraftProfile::FsrPhenom300e
    // detected ist — Standard SimVar GENERAL ENG COMBUSTION:N ist beim
    // FSR in Cold&Dark unzuverlaessig (Pilot-Befund Michael 2026-05-26).
    pub fsr_phenom_eng1_knob: f64,
    pub fsr_phenom_eng2_knob: f64,

    // Aerosoft A340-600 (ToLiss port) — WASM-Analyse 2026-06-10.
    // `GENERAL ENG COMBUSTION EX1:1..4`: die SimVar-Variante, die die
    // A346 statt der plain Combustion treibt. Addon-agnostisch per
    // Engine mit `engN_firing` geODERt (liest auf anderen Addons false).
    pub eng1_combustion_ex1: bool,
    pub eng2_combustion_ex1: bool,
    pub eng3_combustion_ex1: bool,
    pub eng4_combustion_ex1: bool,
    // `TURB ENG CORRECTED FF:1..4` (pounds per hour): die Fuel-Flow-
    // Variante der A346. Kaskade im Mapping: PPH-Summe > 0 gewinnt,
    // sonst diese Summe, sonst None (dann greift die v0.13.18-FOB-
    // Ableitung im Position-Streamer).
    pub eng1_ff_corrected_pph: f64,
    pub eng2_ff_corrected_pph: f64,
    pub eng3_ff_corrected_pph: f64,
    pub eng4_ff_corrected_pph: f64,
    // `L:AB_AP_*_LIGHT_ON`: FCU-Annunciator-Lampen der A346 — laut
    // WASM-Analyse die EINZIGE AP-State-Quelle (Standard-SimVars tot).
    // Nur bei AircraftProfile::AerosoftA346 konsultiert.
    pub a346_ap1_light: f64,
    pub a346_ap2_light: f64,
    pub a346_athr_light: f64,
    pub a346_appr_light: f64,
    pub a346_loc_light: f64,

    // Aerosoft A340-600 full profile (v0.16.4) — Komfort-/System-
    // LVars, nur bei AircraftProfile::AerosoftA346 konsultiert.
    // Cabin signs (Schalterposition, geclamped 0..=2 im Mapping).
    pub a346_seatbelt_sw: f64,
    pub a346_no_smoking_sw: f64,
    // Anti-Ice-Schalter: 4 Engines + Wing + Probe/Window.
    pub a346_antiice_engl1: f64,
    pub a346_antiice_engl2: f64,
    pub a346_antiice_engr1: f64,
    pub a346_antiice_engr2: f64,
    pub a346_antiice_wing: f64,
    pub a346_antiice_probewindow: f64,
    // BAT-"OFF"-Annunciator-LAMPEN — INVERTIERT: 1 = Batterie aus,
    // 0 = Batterie an (oder LVar noch nicht initialisiert).
    pub a346_bat1_off_light: f64,
    pub a346_bat2_off_light: f64,
    // Autobrake-Modus-Enum (Annahme 0=OFF/1=LO/2=MED/3=MAX).
    pub a346_autobrake_mode: f64,
    // Gear-Selector-Lever (0=up/1=down angenommen, unverifiziert).
    pub a346_gear_lever: f64,
    // ---- iniBuilds A350 (v0.16.8) — nur bei AircraftProfile::IniA350 konsultiert ----
    pub a350_ap1_on: f64,
    pub a350_ap2_on: f64,
    pub a350_athr_light: f64,
    pub a350_appr_light: f64,
    pub a350_loc_light: f64,

    // ================================================================
    // v0.16.10 (#Premium) — LOCKSTEP mit dem Tabellen-Ende, gleiche
    // Gruppen-Reihenfolge (A Fenix, B FBW, C INI, D A346, E MD-11).
    // ================================================================

    // Gruppe A: Fenix A32x Premium (HubHop-Output).
    pub fnx_perf_v1: f64,
    pub fnx_perf_vr: f64,
    pub fnx_perf_v2: f64,
    pub fnx_perf_flex: f64,
    pub fnx_master_caution: f64,
    pub fnx_master_warning: f64,
    pub fnx_speedbrake_handle: f64,
    pub fnx_fcu_spd_managed: f64,
    pub fnx_fcu_hdg_managed: f64,
    pub fnx_fcu_alt_managed: f64,
    pub fnx_baro_std: f64,
    pub fnx_eng1_fire: f64,
    pub fnx_eng2_fire: f64,

    // Gruppe B: FBW-A32NX-Familie (FBW-Doku).
    pub fbw_ap1_active: f64,
    pub fbw_ap2_active: f64,
    pub fbw_athr_status: f64,
    pub fbw_athr_mode: f64,
    pub fbw_fma_lateral: f64,
    pub fbw_fma_vertical: f64,
    pub fbw_fwc_phase: f64,
    pub fbw_vspeeds_v2: f64,
    pub fbw_vspeeds_vls: f64,
    pub fbw_vspeeds_vapp: f64,
    pub fbw_autobrake_armed_mode: f64,
    pub fbw_flaps_handle_index: f64,
    pub fbw_spoilers_armed: f64,
    pub fbw_ground_spoilers_active: f64,
    pub fbw_fcu_spd_dot: f64,
    pub fbw_fcu_hdg_dot: f64,
    pub fbw_fcu_alt_managed: f64,

    // Gruppe C: iniBuilds A350/A340 Premium (WASM-strings).
    pub ini_roll_mode: f64,
    pub ini_pitch_mode: f64,
    pub ini_throttle_mode: f64,
    pub ini_v1: f64,
    pub ini_vr: f64,
    pub ini_v2: f64,
    pub ini_vls: f64,
    pub ini_vapp: f64,
    pub ini_vref: f64,
    pub ini_flex_temp: f64,
    pub ini_lever_toga: f64,
    pub ini_lever_flex_mct: f64,
    pub ini_lever_cl: f64,
    pub ini_flaps_handle_index: f64,
    pub ini_ground_spoilers: f64,
    pub ini_autobrake_engaged: f64,
    pub ini_master_caution: f64,
    pub ini_master_warning: f64,
    pub ini_fuel_flow1_kg: f64,
    pub ini_fuel_flow2_kg: f64,
    pub ini_fuel_flow3_kg: f64,
    pub ini_fuel_flow4_kg: f64,
    pub ini_autobrake_level: f64,

    // Gruppe D: Aerosoft A346 Premium-Extras (WASM-strings).
    pub a346_flight_phase: f64,
    pub a346_fcu_spd_managed: f64,
    pub a346_fcu_hdg_managed: f64,
    pub a346_fcu_vs_managed: f64,
    pub a346_master_warning_light: f64,
    pub a346_master_caution_light: f64,
    pub a346_spd_brk_lever_pos: f64,
    pub a346_spoiler_lever_armed: f64,
    pub a346_eng1_rev_ratio: f64,
    pub a346_eng2_rev_ratio: f64,
    pub a346_eng3_rev_ratio: f64,
    pub a346_eng4_rev_ratio: f64,

    // Gruppe E: TFDi MD-11 (TFDi-Doku + WASM-strings).
    pub md11_ap_state: f64,
    pub md11_ats_state: f64,
    pub md11_ats_clamp: f64,
    pub md11_afs_spd: f64,
    pub md11_afs_hdg: f64,
    pub md11_afs_alt: f64,
    pub md11_afs_vs: f64,
    pub md11_v1: f64,
    pub md11_vr: f64,
    pub md11_v2: f64,
    pub md11_eng1_n1: f64,
    pub md11_eng2_n1: f64,
    pub md11_eng3_n1: f64,
    pub md11_autobrake_sw: f64,

    // Gruppe F: iFly 737 MAX 8 (v0.16.11, WASM-strings + HubHop) —
    // nur bei AircraftProfile::IflyMax8 konsultiert.
    pub ifly_cmd_a_light: f64,
    pub ifly_cmd_b_light: f64,
    pub ifly_at_arm_light: f64,
    pub ifly_master_caution_light: f64,
    pub ifly_fire_warning_light: f64,
    pub ifly_cabin_alt_warning_light: f64,
    pub ifly_eng1_reverser: f64,
    pub ifly_eng2_reverser: f64,
    pub ifly_speedbrakes_extended_light: f64,
    pub ifly_autobrake_sw: f64,

    // Gruppe G: FSLabs A321 (v0.16.14, HubHop-Output-Presets) —
    // nur bei AircraftProfile::FsLabsA321 konsultiert.
    pub fsl_ap1_light: f64,
    pub fsl_ap2_light: f64,
    pub fsl_athr_light: f64,
    pub fsl_appr_light: f64,
    pub fsl_loc_light: f64,
    pub fsl_fcu_spd: f64,
    pub fsl_fcu_hdg: f64,
    pub fsl_fcu_alt: f64,
    pub fsl_fcu_vs: f64,
    pub fsl_fcu_spd_managed: f64,
    pub fsl_fcu_hdg_managed: f64,
    pub fsl_fcu_alt_managed: f64,
    pub fsl_fcu_spd_dashed: f64,
    pub fsl_fcu_hdg_dashed: f64,
    pub fsl_autobrake_lo_light: f64,
    pub fsl_autobrake_med_light: f64,
    pub fsl_autobrake_max_light: f64,
    // ---- FSLabs A321 PREMIUM (v0.16.20) ----
    pub fsl_park_brake_switch: f64,
    pub fsl_eng1_mstr_switch: f64,
    pub fsl_eng2_mstr_switch: f64,
    pub fsl_wheel_chocks: f64,
    pub fsl_baro_std: f64,
    pub fsl_master_caution: f64,
    pub fsl_master_warning: f64,
    pub fsl_spd_brk_lever: f64,
    pub fsl_engfire1_lt: f64,
    pub fsl_engfire2_lt: f64,
    pub fsl_eng1_anti_ice: f64,
    pub fsl_eng2_anti_ice: f64,
    pub fsl_xpdr_mode_switch: f64,
    // v0.16.20 (Review-Fund): XPDR ON/OFF-Schalter (0=OFF, 10=AUTO,
    // 20=ON per Skript-`/10`). Gated `xpdr_mode_label` auf OFF.
    pub fsl_xpdr_on_off_switch: f64,
    // ---- Contrail Falcon 50 PREMIUM (v0.17.x) ----
    // EFIS-86C FMA-Slot-Enums (siehe TELEMETRY_FIELDS-Kommentar).
    pub contrail_fma_lat_active: f64,
    pub contrail_fma_lat_armed: f64,
    pub contrail_fma_vert_active: f64,
    pub contrail_fma_vert_armed1: f64,
    // Phase 2b: Autothrottle + Triebwerks-Feuerlampen.
    pub contrail_autothrottle_active: f64,
    pub contrail_fire_eng1: f64,
    pub contrail_fire_eng2: f64,
    pub contrail_fire_eng3: f64,

    // Gruppe I: Synaptic A220 (siehe TELEMETRY_FIELDS-Kommentar) — nur
    // bei AircraftProfile::SynapticA220 konsultiert.
    pub syn_fg_lnav: f64,
    pub syn_fg_heading: f64,
    pub syn_fg_approach: f64,
    pub syn_fg_altitude: f64,
    pub syn_fg_vnav: f64,
    pub syn_fg_vs: f64,
    pub syn_fg_fpa: f64,
    pub syn_fg_flight_level: f64,
    pub syn_caution_pba: f64,
    pub syn_warning_pba: f64,
    pub syn_autobrake: f64,
    pub syn_flight_stage: f64,
    // Gruppe I Erweiterung (v1.3.5, siehe TELEMETRY_FIELDS-Kommentar).
    pub syn_flap_lever: f64,
    pub syn_ap_master: f64,
    pub syn_at_master: f64,
    pub syn_seatbelt_sign: f64,
    pub syn_no_smoking_sign: f64,
    /// v1.5.3: iFly-Parkbrems-HEBEL (siehe Registrierungs-Kommentar).
    /// Nur bei AircraftProfile::IflyMax8 konsultiert.
    pub ifly_park_brake_sw: f64,
    /// v1.5.3 (#ifly-audit): Klappenhebel-Rastenindex + Rastenanzahl.
    pub flap_handle_index: f64,
    pub flap_num_positions: f64,

    /// v1.6.12 — Zeitraffer des Simulators (1.0 = Echtzeit).
    pub simulation_rate: f64,
    /// v1.6.12 — Slew-Modus: das Flugzeug wird bewegt, nicht geflogen.
    pub slew_active: bool,

    // Gruppe J: Synaptic A220 Vollausbau (siehe TELEMETRY_FIELDS) —
    // nur bei AircraftProfile::SynapticA220 konsultiert.
    pub syn_vapp: f64,
    pub syn_vr: f64,
    pub syn_flex_temp: f64,
    pub syn_eng1_reverser: f64,
    pub syn_eng2_reverser: f64,
    pub syn_apu_switch: f64,
    pub syn_wing_anti_ice: f64,
    pub syn_aural_cfg_flaps: f64,
    pub syn_aural_cfg_spoilers: f64,
    pub syn_aural_cfg_trim: f64,
    pub syn_aural_cfg_brakes: f64,
    pub syn_aural_cfg_thrust_lever: f64,
    pub syn_aural_cfg_sidestick: f64,
    pub syn_aural_cfg_autopilot: f64,
    pub syn_aural_cfg_autothrottle: f64,
    pub syn_aural_glideslope: f64,
    // `ENG COMBUSTION:1..4` (Tabellen-Ende, nur fuer `engine_signals`).
    pub eng1_combustion_state: bool,
    pub eng2_combustion_state: bool,
    pub eng3_combustion_state: bool,
    pub eng4_combustion_state: bool,

    // Gruppe K (Audit 26.09.2026) — siehe TELEMETRY_FIELDS.
    pub fnx_xpdr_operation: f64,
    pub fnx_xpdr_mode: f64,
    pub ini_spoilers_armed: f64,
    pub ini_apu_master_switch: f64,
    pub ini_tcas_mode: f64,
    pub ini_seatbelts_switch: f64,
    pub a346_xpdr_stby_auto_on: f64,
    pub a346_xpdr_tcas_mode: f64,
    pub a346_apu_master_on: f64,
    pub md11_xpdr_mode_kb: f64,
    pub fsr_pax_switch: f64,
    pub pmdg737_speedbrake_arm_sw: f64,
    pub pmdg737_xpdr_mode_sw: f64,
    pub pmdg737_autobrake_sw: f64,
    pub pmdg737_fasten_belts_sw: f64,
    pub pmdg777_speedbrake_lever_sw: f64,
    pub pmdg777_xpdr_mode_sw: f64,
    pub pmdg777_seat_belts_sw: f64,
    // Gruppe K, Teil B — Runde 2 ausgewertet (siehe TELEMETRY_FIELDS).
    pub fsl_strobe_sw: f64,
    pub fsl_seatbelts_sw: f64,
    pub fsl_apu_master_bot: f64,
    pub ini_lights_strobe: f64,
    pub ifly_xpdr_mode_sw: f64,
    pub ifly_fasten_belts_sw: f64,
    pub ifly_spoiler_lever: f64,
    pub md11_seat_belts_sw: f64,
    pub md11_spdbrk_handle: f64,
    pub md11_spdbrk_rng: f64,
    pub ini_autobrake_armed: f64,
    pub ini_autobrake_disconnected: f64,
    pub ini_btv_exit_selected: f64,
    // Runde 3: FSS E-Jets (siehe TELEMETRY_FIELDS).
    pub fss_beacon_sw: f64,
    pub fss_strobe_sw: f64,
    pub fss_nav_sw: f64,
    pub fss_landing_l_sw: f64,
    pub fss_landing_r_sw: f64,
    pub fss_landing_nose_sw: f64,
    pub fss_taxi_nose_sw: f64,
    pub fss_taxi_side_sw: f64,
    pub fss_fasten_belt_sw: f64,
    pub fss_apu_master: f64,
    pub fss_autobrake: f64,
    pub fss_parkbrake_lever: f64,
    /// FSS E-Jet FGP-Lampen `L:FSS_EXX_FGC_LT_AP/HDG/NAV/Alt/APP`, 0 = aus.
    pub fss_ap_lampe: f64,
    pub fss_hdg_lampe: f64,
    pub fss_nav_lampe: f64,
    pub fss_alt_lampe: f64,
    pub fss_app_lampe: f64,
    /// iniBuilds A330 `L:INI_STROBE_LIGHT_SWITCH` 0=ON 1=AUTO 2=OFF.
    pub ini_strobe_light_switch: f64,
    /// iniBuilds A330 `L:INI_TCAS_STBY_STATE` 0=STBY 1=AUTO 2=ON.
    pub ini_tcas_stby_state: f64,
    /// `ZULU TIME` (Sekunden seit Mitternacht UTC), `ZULU DAY OF YEAR`
    /// (1..366), `ZULU YEAR` — Sim-Uhrzeit fuer das Bordbuch.
    pub zulu_time_s: f64,
    pub zulu_tag_im_jahr: f64,
    pub zulu_jahr: f64,
    /// `AUTO BRAKE SWITCH CB` — nur roh ins Flug-Log.
    /// Fenix: AVAIL-Lampe der APU; A220: APU-Drehzahl (Rohwert).
    pub fnx_apu_avail: f64,
    pub syn_apu_rpm: f64,
    pub roh_std_autobrake_switch_cb: f64,
    /// FBW A32NX `L:A32NX_PARK_BRAKE_LEVER_POS` 1 = gesetzt (gemessen).
    pub fbw_park_brake_lever: f64,
    /// FBW A32NX `L:A32NX_OVHD_APU_MASTER_SW_PB_IS_ON` 1 = APU-Master an.
    pub fbw_apu_master: f64,
    /// FBW A32NX `L:A32NX_SWITCH_TCAS_POSITION` 0 = STBY, 1 = TA, 2 = TA/RA.
    pub fbw_tcas_position: f64,
    /// FBW A32NX `L:LIGHTING_STROBE_0` 2 = OFF, 1 = AUTO, 0 = ON.
    pub fbw_strobe: f64,
    /// iniBuilds A380 `L:INI_FCU_HDG_DASHED` 1 = NAV (managed), 0 = HDG.
    pub ini_fcu_hdg_dashed: f64,
    /// Fenix `L:I_FCU_AP1` / `L:I_FCU_AP2` — FCU-Lampen, 1 = AP eingerastet
    /// (gemessen 29.09.2026).
    pub fnx_fcu_ap1_lampe: f64,
    pub fnx_fcu_ap2_lampe: f64,
    /// Fenix `L:I_FCU_ATHR` — A/THR-Lampe, 1 = an (gemessen 29.09.2026).
    pub fnx_fcu_athr_lampe: f64,
    /// Fenix `L:I_FCU_APPR` — APPR-Lampe, 1 = gedrueckt (gemessen 29.09.2026).
    pub fnx_fcu_appr_lampe: f64,
    /// Fenix `L:B_FCU_HEADING_DASHED` 1 = HDG-Fenster gestrichelt (NAV),
    /// 0 = HDG gewaehlt (gemessen 29.09.2026).
    pub fnx_fcu_hdg_dashed: f64,
    pub fss_vref: f64,
    /// BlueBird 757 `L:B757_*`/`L:BBS*` (Hersteller-Liste, siehe
    /// `AircraftProfile::BlueBird757`).
    pub bbs_seatbelts_sw: f64,
    pub bbs_no_smoking_sw: f64,
    pub bbs_gurt_lampe_kabine: f64,
    pub bbs_beacon_sw: f64,
    pub bbs_strobe_sw: f64,
    pub bbs_nav_sw: f64,
    pub bbs_logo_sw: f64,
    pub bbs_wing_sw: f64,
    pub bbs_landing_l_sw: f64,
    pub bbs_landing_r_sw: f64,
    pub bbs_landing_nose_sw: f64,
    pub bbs_apu_sw: f64,
    pub bbs_autobrake_knob: f64,
    pub bbs_tcas_mode_knob: f64,
    pub bbs_at_arm_switch: f64,
    pub bbs_cmd_l_lampe: f64,
    pub bbs_cmd_c_lampe: f64,
    pub bbs_cmd_r_lampe: f64,
    pub bbs_hdg_hold_lampe: f64,
    pub bbs_alt_hold_lampe: f64,
    pub bbs_lnav_lampe: f64,
    pub bbs_loc_lampe: f64,
    pub bbs_app_lampe: f64,
    /// Synaptic A220, nur Rohwerte zur Gegenprobe (`cockpit_rohwerte`).
    pub syn_nav_lights: f64,
    pub syn_beacon_lights: f64,
    pub syn_strobe_lights: f64,
    pub syn_logo_lights: f64,
    pub syn_taxi_lights: f64,
    pub syn_landing_l_lights: f64,
    pub syn_landing_r_lights: f64,
    pub syn_landing_nose_lights: f64,
    pub syn_transponder_mode: f64,
    /// iFly 737 MAX 8: MCP-Lampen (`*_LIGHT_VAL` 0/1) und Schalter (`*_SW_VAL`, 0/10/20).
    pub ifly_hdg_sel_lampe: f64,
    pub ifly_lnav_lampe: f64,
    pub ifly_vor_loc_lampe: f64,
    pub ifly_app_lampe: f64,
    pub ifly_alt_hld_lampe: f64,
    pub ifly_vnav_lampe: f64,
    pub ifly_lvl_chg_lampe: f64,
    pub ifly_vs_lampe: f64,
    pub ifly_n1_lampe: f64,
    pub ifly_speed_lampe: f64,
    pub ifly_no_smoking_sw: f64,
    pub ifly_wing_light_sw: f64,
    pub ifly_wheel_well_light_sw: f64,
    pub ifly_landing_light_1_sw: f64,
    pub ifly_landing_light_2_sw: f64,
    /// PMDG 737 ohne SDK: MCP-Lampen, Warnlampen, NO SMOKING 0/50/100.
    pub pmdg737_cmd_a: f64,
    pub pmdg737_cmd_b: f64,
    pub pmdg737_at_arm: f64,
    pub pmdg737_vnav: f64,
    pub pmdg737_lnav: f64,
    pub pmdg737_vor_loc: f64,
    pub pmdg737_lvl_chg: f64,
    pub pmdg737_hdg_sel: f64,
    pub pmdg737_app: f64,
    pub pmdg737_alt_hold: f64,
    pub pmdg737_master_caution: f64,
    pub pmdg737_fire_warn: f64,
    pub pmdg737_no_smoking_sw: f64,
    /// PMDG 777 ohne SDK: MCP-Lampen, Warnlampen, NO SMOKING 0/50/100.
    pub pmdg777_ap_l: f64,
    pub pmdg777_ap_r: f64,
    pub pmdg777_at: f64,
    pub pmdg777_lnav: f64,
    pub pmdg777_hdg_hold: f64,
    pub pmdg777_alt_hold: f64,
    pub pmdg777_loc: f64,
    pub pmdg777_app: f64,
    pub pmdg777_master_caution: f64,
    pub pmdg777_master_warning: f64,
    pub pmdg777_no_smoking_sw: f64,
    /// FBW A32NX/A380X: Warnlampen 0/1, NO SMOKING 0=ON 1=AUTO 2=OFF (FBW-Doku).
    pub fbw_master_caution: f64,
    pub fbw_master_warning: f64,
    pub fbw_no_smoking_sw: f64,
    /// iniBuilds: NO SMOKING 0=ON 1=AUTO 2=OFF, Fluegellicht (nur Rohwert), Enteisung A350/A380 und A330.
    pub ini_no_smoking_sw: f64,
    pub ini_lights_wing: f64,
    pub ini_eng_anti_ice1: f64,
    pub ini_eng_anti_ice2: f64,
    pub ini_eng_anti_ice3: f64,
    pub ini_eng_anti_ice4: f64,
    pub ini_wing_anti_ice1: f64,
    pub ini_a330_eng1_anti_ice: f64,
    pub ini_a330_eng2_anti_ice: f64,
    pub ini_a330_wing_anti_ice: f64,
    /// FSLabs: ON-Lampe der Fluegelenteisung.
    pub fsl_wing_anti_ice: f64,
    /// FSS E-Jet: A/T-Lampe; die uebrigen nur als Rohwerte (Bedeutung unbestaetigt).
    pub fss_at_lampe: f64,
    pub fss_eng1_ice_btn: f64,
    pub fss_eng2_ice_btn: f64,
    pub fss_master_caut: f64,
    pub fss_master_warn: f64,
    pub fss_nosmoking_schild: f64,
    /// BlueBird 757: Enteisungstasten (Schalter, nicht die `_ON`-Lampen), uebrige MCP-Lampen.
    pub bbs_anti_ice_l: f64,
    pub bbs_anti_ice_r: f64,
    pub bbs_anti_ice_wing: f64,
    pub bbs_vnav_lampe: f64,
    pub bbs_flch_lampe: f64,
    pub bbs_vs_lampe: f64,
    pub bbs_spd_lampe: f64,
    pub bbs_thr_lampe: f64,
    /// TFDi MD-11: Warnlampen, ON-Lampen der Enteisung, Kabinenschild.
    pub md11_master_caution: f64,
    pub md11_master_warning: f64,
    pub md11_eng1_anti_ice: f64,
    pub md11_eng2_anti_ice: f64,
    pub md11_eng3_anti_ice: f64,
    pub md11_wing_anti_ice: f64,
    pub md11_no_smoking_schild: f64,
    /// Microsoft ATR 42/72-600: Warnlampen.
    pub msatr_master_caution: f64,
    pub msatr_master_warning: f64,
    /// iniBuilds `L:INI_LEVEL_OFF_LIGHT`: ALT-Lampe am FCU.
    pub ini_level_off_lampe: f64,
    /// Aerosoft A346 `L:AB_AP_ALT_LIGHT_ON`.
    pub a346_alt_lampe: f64,
    /// Landelicht-Schalter `L:switch_111_73X`.
    pub pmdg737_ldg_einfahr_l: f64,
    /// Landelicht-Schalter `L:switch_112_73X`.
    pub pmdg737_ldg_einfahr_r: f64,
    /// Landelicht-Schalter `L:switch_113_73X`.
    pub pmdg737_ldg_fest_l: f64,
    /// Landelicht-Schalter `L:switch_114_73X`.
    pub pmdg737_ldg_fest_r: f64,
    /// Landelicht-Schalter `L:switch_22_a`.
    pub pmdg777_ldg_l: f64,
    /// Landelicht-Schalter `L:switch_23_a`.
    pub pmdg777_ldg_bug: f64,
    /// Landelicht-Schalter `L:switch_24_a`.
    pub pmdg777_ldg_r: f64,
    /// Landelicht-Schalter `L:AB_VC_OVH_EXTLIGHT_LANDING_SW`.
    pub a346_ldg_schalter: f64,
    /// Asobo-Baustein `L:XMLVAR_Baro1_ForcedToSTD`.
    pub asobo_baro_std: f64,
    /// Asobo-Baustein `L:LIGHTING_LANDING_1`.
    pub asobo_landing_1: f64,
    /// Asobo-Baustein `L:LIGHTING_LANDING_2`.
    pub asobo_landing_2: f64,
    /// Asobo-Baustein `L:LIGHTING_TAXI_1`.
    pub asobo_taxi_1: f64,
    /// Asobo-Baustein `L:LIGHTING_STROBE_1`.
    pub asobo_strobe_1: f64,
    /// Asobo-Baustein `L:LIGHTING_BEACON_1`.
    pub asobo_beacon_1: f64,
    /// Asobo-Baustein `L:LIGHTING_NAV_1`.
    pub asobo_nav_1: f64,
    /// Asobo-Baustein `L:LIGHTING_LOGO_1`.
    pub asobo_logo_1: f64,
    /// Asobo-Baustein `L:LIGHTING_WING_1`.
    pub asobo_wing_1: f64,
    /// Asobo-Baustein `L:DEICE_Pitot_1`.
    pub asobo_pitot_1: f64,
    /// Asobo-Baustein `L:XMLVAR_Autopilot_1_Status`.
    pub asobo_ap1_status: f64,
    /// `SEMIBODY LOADFACTOR Y` (g). Zweiter G-Kanal zum Vergleich mit
    /// `G FORCE`. `None`, wenn der Block vor diesem Feld endet — eine
    /// erfundene 0 waere als G-Wert falsch.
    pub semibody_loadfactor_y: Option<f64>,
    /// `CABIN SEATBELTS ALERT SWITCH`. `None`, wenn der Block vor diesem
    /// Feld endet (SimVar abgelehnt) — dann darf der Rueckfall nicht
    /// "OFF" melden.
    pub std_cabin_seatbelts_alert: Option<f64>,
    /// `TRANSPONDER STATE:1` (0=Off 1=Standby 2=Test 3=On 4=Alt 5=Ground),
    /// `None` wie oben.
    pub std_transponder_state: Option<f64>,
    /// `CIRCUIT NAVCOM1 ON` aus `OPTIONALE_FELDER` (None = nicht geliefert).
    pub std_navcom1_strom: Option<f64>,
    /// Standard-SimVars aus `OPTIONALE_FELDER` fuer Muster ohne eigenes Profil.
    pub std_light_wing: Option<bool>,
    pub std_at_arm: Option<bool>,
    pub std_no_smoking: Option<bool>,
    /// Lampe leuchtet = aktiv und nicht quittiert.
    pub std_master_caution: Option<bool>,
    pub std_master_warning: Option<bool>,
    /// `TURB ENG REVERSE NOZZLE PERCENT:1/:2` (aus `OPTIONALE_FELDER`).
    pub std_umkehrschub: [Option<f64>; 2],
    /// `AUTOPILOT ALTITUDE LOCK VAR` / `… HEADING LOCK DIR`, nur roh.
    pub std_fcu_roh: [Option<f64>; 2],
    /// TFDi MD-11 Landelicht-Schalter links/rechts, 2 = ON.
    pub md11_ldg: [Option<f64>; 2],
    /// Runde 3: `LIGHT LANDING ON:1` / `:2` (Bool). `None`, wenn der Block
    /// vor dem Feld endet — dann zaehlt nur `LIGHT LANDING`.
    pub std_light_landing_on_1: Option<f64>,
    pub std_light_landing_on_2: Option<f64>,
    /// `DESIGN SPEED VS0`; `None` wie oben.
    pub design_vs0: Option<f64>,
    /// VATSIM-Funkfeld: Standby-Frequenzen (MHz), Senden/Hoeren (Bool).
    /// `None`, wenn der Block vor dem Feld endet.
    pub com1_standby_mhz: Option<f64>,
    pub com2_standby_mhz: Option<f64>,
    pub com1_transmit: Option<f64>,
    pub com2_transmit: Option<f64>,
    pub com1_receive: Option<f64>,
    pub com2_receive: Option<f64>,
    /// iniBuilds A350 PROBE/WINDOW HEAT: 0=AUTO 1=ON.
    pub ini_probe_window_heat: f64,
    /// iniBuilds A320neo/A321LR: LOC- und APPR-Tastenlampe.
    pub ini_loc_taste: f64,
    pub ini_appr_taste: f64,
    /// BlueBird 757: MASTER WARNING / CAUTION.
    pub bbs_master_warning: f64,
    pub bbs_master_caution: f64,
    pub a346_wing_schalter: f64,
    pub a346_strobe_schalter: f64,
    /// Dritte Suchrunde 23.12.2026, Namen siehe `TELEMETRY_FIELDS`.
    pub syn_wing_insp: f64,
    pub fss_insp_sw: f64,
    pub fss_fma_quer: f64,
    pub fss_fma_quer_arm: f64,
    pub fss_fma_senkrecht: f64,
    pub fss_fma_senkrecht_arm: f64,
    pub fss_fma_at_status: f64,
    pub fss_fma_at_aktiv: f64,
    pub fss_fma_at_scharf: f64,
    pub fss_ads_heater: f64,
    pub bbs_auto_throttle: f64,
    pub pmdg737_vs: f64,
    pub ini_wing_light_sw: f64,
    pub ini_athr_scharf: f64,
    pub ini_mcu_hdg_lampe: f64,
    pub ini_mcu_nav_lampe: f64,
    pub ini_fmgs_senkrecht: f64,
    pub fsl_no_smoking_sw: f64,
    pub ini_track_fpa: f64,
    pub ini_fcu_vs_dashed: f64,
    pub std_vertical_hold: f64,
    pub ini_no_mobile_sw: f64,
    pub fnx_fcu_track_fpa: f64,
    pub fnx_fcu_vs_dashed: f64,
    pub fnx_fcu_loc_lampe: f64,
    pub fsl_fcu_track_fpa: f64,
    pub fsl_fcu_vs_dashed: f64,
    /// Fenix-RMP-Frequenzen in kHz (siehe Feldliste); `None` wie oben.
    pub fenix_rmp1_aktiv_khz: Option<f64>,
    pub fenix_rmp1_standby_khz: Option<f64>,
    pub fenix_rmp2_aktiv_khz: Option<f64>,
    pub fenix_rmp2_standby_khz: Option<f64>,
    /// MSFS-2024-Input-Events (B:-Variablen, 26.09.2026) — Name ohne
    /// `B:`-Praefix → Wert. Kommen NICHT aus dem Datenblock, sondern aus
    /// den Abos des Adapters (`crate::eingabe_events`); leer bei MSFS 2020
    /// und bei Mustern ohne diese Events. Gedeutet nur im jeweiligen
    /// Profil-Zweig, dort mit Vorrang vor den `L:INI_`-Belegungen.
    pub eingaben: std::collections::BTreeMap<String, f64>,
}

// ---- Touchdown sample (separate data definition #2) ----
//
// MSFS itself latches these the moment the gear contacts the ground;
// values stay frozen until the next takeoff. Lives in its own data
// definition so a rejection (e.g. on aircraft / sim builds that
// don't expose all of these yet) can't shift the per-tick telemetry
// layout. Verified field names + units against the MSFS 2024 SDK
// docs:
// https://docs.flightsimulator.com/msfs2024/html/6_Programming_APIs/SimVars/Aircraft_SimVars/Aircraft_Misc_Variables.htm

pub const TOUCHDOWN_FIELDS: &[TelemetryField] = &[
    F::f64("PLANE TOUCHDOWN NORMAL VELOCITY", "feet per second"),
    F::f64("PLANE TOUCHDOWN PITCH DEGREES", "degrees"),
    F::f64("PLANE TOUCHDOWN BANK DEGREES", "degrees"),
    F::f64("PLANE TOUCHDOWN HEADING DEGREES MAGNETIC", "degrees"),
    F::f64("PLANE TOUCHDOWN LATITUDE", "radians"),
    F::f64("PLANE TOUCHDOWN LONGITUDE", "radians"),
];

/// Alle L:-Variablen, die der Client in irgendeinem Profil liest — für
/// „Flugzeug vermessen" (29.09.2026). Direkt aus [`TELEMETRY_FIELDS`] und
/// [`TOUCHDOWN_FIELDS`] abgeleitet, damit die Messung nie eine eigene,
/// auseinanderlaufende Liste pflegt. Doppelte fallen erst in
/// `vermessung::l_felder_mit_profil` weg.
pub fn profil_lvar_namen() -> Vec<&'static str> {
    TELEMETRY_FIELDS
        .iter()
        .chain(TOUCHDOWN_FIELDS)
        .map(|f| f.name)
        .filter(|n| n.starts_with("L:"))
        .collect()
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Touchdown {
    pub vs_fps: f64,
    pub pitch_deg: f64,
    pub bank_deg: f64,
    pub heading_mag_deg: f64,
    pub lat_rad: f64,
    pub lon_rad: f64,
}

impl Touchdown {
    pub fn from_block(bytes: &[u8]) -> Self {
        let mut t = Touchdown::default();
        let mut off = 0usize;
        if let Some(v) = read_f64(bytes, off) {
            t.vs_fps = v;
        }
        off += 8;
        if let Some(v) = read_f64(bytes, off) {
            t.pitch_deg = v;
        }
        off += 8;
        if let Some(v) = read_f64(bytes, off) {
            t.bank_deg = v;
        }
        off += 8;
        if let Some(v) = read_f64(bytes, off) {
            t.heading_mag_deg = v;
        }
        off += 8;
        if let Some(v) = read_f64(bytes, off) {
            t.lat_rad = v;
        }
        off += 8;
        if let Some(v) = read_f64(bytes, off) {
            t.lon_rad = v;
        }
        let _ = off;
        t
    }

    pub fn _dummy() {} // keep impl block aligned
}

// ---- Live SimVar/LVar Inspector (debug feature) ----
//
// A user-driven watchlist that registers arbitrary SimVar / LVar
// names against SimConnect at runtime. Lives behind a separate data
// definition (#3) so the user can add a name with a typo without
// breaking real telemetry.

/// Type discriminator for watched values. Matches the SimConnect
/// data type we use for the corresponding `AddToDataDefinition` call.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WatchKind {
    /// FLOAT64. Use for raw numeric SimVars and LVars (most cases).
    Number,
    /// INT32. Use for SimConnect bool SimVars (e.g. SIM ON GROUND).
    Bool,
    /// STRING256. Use for TITLE / ATC MODEL etc.
    String,
}

impl WatchKind {
    pub fn size(self) -> usize {
        match self {
            WatchKind::Number => 8,
            WatchKind::Bool => 4,
            WatchKind::String => 256,
        }
    }
}

/// Latest value for one watch entry.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum WatchValue {
    Number(f64),
    Bool(bool),
    String(String),
}

/// One entry in the inspector's watchlist. `value` is None until the
/// next dispatch tick after registration.
#[derive(Debug, Clone, serde::Serialize)]
pub struct InspectorWatch {
    pub id: u32,
    pub name: String,
    pub unit: String,
    pub kind: WatchKind,
    /// Set whenever a SIMCONNECT_RECV_EXCEPTION fires for this entry
    /// during registration, so the UI can render an error indicator
    /// instead of a stale value.
    pub error: Option<String>,
    pub value: Option<WatchValue>,
}

/// Mutable inspector state, owned by the adapter's `Shared`.
#[derive(Debug, Default)]
pub struct InspectorState {
    pub watches: Vec<InspectorWatch>,
    pub next_id: u32,
    /// Set when the watchlist has changed and the worker needs to
    /// re-register data definition #3.
    pub dirty: bool,
    /// Zaehlt jede Aenderung der Liste. Ist eine Anmeldung gescheitert,
    /// wartet der Worker 5 s — aber nur fuer DIESEN Stand: Aendert der
    /// Pilot die Liste, geht die neue sofort raus.
    pub fassung: u64,
}

impl InspectorState {
    pub fn add(&mut self, name: String, unit: String, kind: WatchKind) -> u32 {
        self.next_id += 1;
        let id = self.next_id;
        self.watches.push(InspectorWatch {
            id,
            name,
            unit,
            kind,
            error: None,
            value: None,
        });
        self.dirty = true;
        self.fassung += 1;
        id
    }

    pub fn remove(&mut self, id: u32) {
        let before = self.watches.len();
        self.watches.retain(|w| w.id != id);
        if self.watches.len() != before {
            self.dirty = true;
            self.fassung += 1;
        }
    }

    /// Clear every watch's `error` field. Called right before a fresh
    /// `register_inspector()` attempt so a name the pilot just fixed
    /// (or a transient SimConnect hiccup) gets a clean slate instead
    /// of showing a stale error forever.
    pub fn clear_errors(&mut self) {
        for w in &mut self.watches {
            w.error = None;
        }
    }

    /// Attribute a SIMCONNECT_RECV_EXCEPTION to the watch with this
    /// stable `id`, so the UI can render an error indicator instead of
    /// a stale value. No-op if the watch was removed before the
    /// (async) exception arrived.
    ///
    /// Keyed on `id`, NOT `name`: the pilot can legitimately add the
    /// same SimVar/LVar name twice (e.g. once as Number, once as Bool,
    /// to test both interpretations) — nothing rejects duplicate names
    /// (see `add`). Matching by name would attribute every exception to
    /// whichever of the two happens to come first in `watches`,
    /// leaving the actual failing one (if it's the second) silently
    /// stuck at `error: None` — the exact bug this method exists to
    /// fix, just for the duplicate-name case. `id` is unique by
    /// construction (`next_id` is a monotonic counter), so it can't
    /// collide.
    pub fn set_error(&mut self, id: u32, message: String) {
        if let Some(w) = self.watches.iter_mut().find(|w| w.id == id) {
            w.error = Some(message);
        }
    }

    /// Parse the data block returned by SimConnect for the inspector
    /// definition — fields are at fixed offsets in watchlist order,
    /// same parsing model as the main telemetry block.
    pub fn ingest(&mut self, bytes: &[u8]) {
        let mut off = 0usize;
        for w in &mut self.watches {
            match w.kind {
                WatchKind::Number => {
                    if let Some(v) = read_f64(bytes, off) {
                        w.value = Some(WatchValue::Number(v));
                    }
                    off += 8;
                }
                WatchKind::Bool => {
                    if let Some(v) = read_i32(bytes, off) {
                        w.value = Some(WatchValue::Bool(v != 0));
                    }
                    off += 4;
                }
                WatchKind::String => {
                    if let Some(v) = read_str256(bytes, off) {
                        w.value = Some(WatchValue::String(v));
                    }
                    off += 256;
                }
            }
        }
    }
}

/// Correlate an async `SIMCONNECT_RECV_EXCEPTION` back to the inspector
/// watch whose `AddToDataDefinition` call produced it. Returns the
/// watch's stable `id` (not its name — see `InspectorState::set_error`
/// for why a name isn't a safe enough key when duplicate names exist).
///
/// `send_ids` is the `(send_id, watch_id)` table captured while
/// registering the inspector's data definition — one entry per watch,
/// in call order (see `Connection::register_inspector`). SimConnect
/// often accepts an unresolvable SimVar/LVar name synchronously (the
/// `AddToDataDefinition` call itself returns success) and only reports
/// the problem later via an exception whose `dwSendID` matches that
/// specific `AddToDataDefinition` call — this is the only reliable way
/// to attribute the failure to one watch out of many sharing the same
/// data definition.
pub fn inspector_watch_for_exception(
    send_ids: &[(u32, u32)],
    exception_send_id: u32,
) -> Option<u32> {
    send_ids
        .iter()
        .find(|(id, _)| *id == exception_send_id)
        .map(|(_, watch_id)| *watch_id)
}

impl Touchdown {
    /// `true` while no *real* touchdown has happened yet.
    ///
    /// MSFS populates the PLANE TOUCHDOWN * SimVars with the
    /// aircraft's current state when it's spawned on the ground —
    /// matching live position, heading, pitch — but with `vs_fps`
    /// at exactly 0. That's not a useful "touchdown" for an ACARS
    /// landing analyzer, only an actual descent ends with a
    /// non-zero touchdown rate. Filtering on `vs_fps == 0` cleanly
    /// rejects both the all-zero pre-spawn state and the
    /// spawn-on-ground state, leaving real landings to come
    /// through.
    pub fn is_uninitialised(&self) -> bool {
        self.vs_fps == 0.0
    }
}

impl Telemetry {
    #[cfg(test)]
    fn from_block(bytes: &[u8]) -> Self {
        Self::from_block_ohne(bytes, &[])
    }

    /// Walk the buffer in TELEMETRY_FIELDS order.
    ///
    /// `ausgelassen`: Indizes in `TELEMETRY_FIELDS`, die bei dieser
    /// Verbindung gar nicht registriert wurden (vom Simulator zuvor
    /// abgelehnt, siehe `Paketbuch`). Sie verbrauchen keine Bytes und
    /// bleiben auf ihrem Default (Option-Felder: None).
    fn from_block_ohne(bytes: &[u8], ausgelassen: &[usize]) -> Self {
        let mut t = Telemetry::default();
        let mut off = 0usize;
        let mut feld = 0usize;

        // Macro-equivalent: pull next field into `dst` if the buffer
        // is long enough. Strings copy the NUL-terminated content.
        macro_rules! pull_f64 {
            ($dst:expr) => {
                if !ausgelassen.contains(&feld) {
                    if let Some(v) = read_f64(bytes, off) {
                        $dst = v;
                    }
                    off += 8;
                }
                feld += 1;
            };
        }
        // Option-Feld: abgeschnitten oder ausgelassen bleibt None, nie 0.
        macro_rules! pull_opt_f64 {
            ($dst:expr) => {
                if !ausgelassen.contains(&feld) {
                    $dst = read_f64(bytes, off);
                    off += 8;
                }
                feld += 1;
            };
        }
        macro_rules! pull_i32 {
            ($dst:expr) => {
                if !ausgelassen.contains(&feld) {
                    if let Some(v) = read_i32(bytes, off) {
                        $dst = v != 0;
                    }
                    off += 4;
                }
                feld += 1;
            };
        }
        macro_rules! pull_str {
            ($dst:expr) => {
                if !ausgelassen.contains(&feld) {
                    if let Some(v) = read_str256(bytes, off) {
                        $dst = v;
                    }
                    off += 256;
                }
                feld += 1;
            };
        }

        // Same order as TELEMETRY_FIELDS — keep these in lock-step.
        pull_str!(t.title);
        pull_str!(t.atc_model);
        pull_str!(t.atc_id);

        pull_f64!(t.lat);
        pull_f64!(t.lon);
        pull_f64!(t.altitude_msl_ft);
        pull_f64!(t.altitude_agl_ft);
        pull_f64!(t.altitude_indicated_ft);
        pull_f64!(t.altitude_pressure_ft);

        pull_f64!(t.heading_true_deg);
        pull_f64!(t.heading_magnetic_deg);
        pull_f64!(t.pitch_deg);
        pull_f64!(t.bank_deg);
        pull_f64!(t.vertical_speed_fpm);
        pull_f64!(t.velocity_body_x_fps);
        pull_f64!(t.velocity_body_z_fps);

        pull_f64!(t.groundspeed_kt);
        pull_f64!(t.indicated_airspeed_kt);
        pull_f64!(t.true_airspeed_kt);
        pull_f64!(t.g_force);
        pull_f64!(t.aircraft_wind_x_kt);
        pull_f64!(t.aircraft_wind_z_kt);

        pull_i32!(t.on_ground);
        pull_i32!(t.parking_brake);
        pull_i32!(t.stall_warning);
        pull_i32!(t.overspeed_warning);
        pull_f64!(t.gear_position);
        pull_f64!(t.flaps_position);
        pull_i32!(t.eng1_firing);
        pull_i32!(t.eng2_firing);
        pull_i32!(t.eng3_firing);
        pull_i32!(t.eng4_firing);
        // v0.13.17: N1 je Triebwerk — MUSS direkt nach den COMBUSTION-
        // Feldern stehen (Lockstep mit TELEMETRY_FIELDS).
        pull_f64!(t.n1_pct_1);
        pull_f64!(t.n1_pct_2);
        pull_f64!(t.n1_pct_3);
        pull_f64!(t.n1_pct_4);

        pull_f64!(t.fuel_total_lb_legacy);
        pull_f64!(t.total_weight_lb);
        pull_f64!(t.empty_weight_lb);

        pull_f64!(t.wind_direction_deg);
        pull_f64!(t.wind_speed_kt);
        pull_f64!(t.qnh_hpa);
        pull_f64!(t.oat_c);
        pull_f64!(t.tat_c);
        pull_f64!(t.mach);

        pull_f64!(t.transponder_bcd);
        pull_f64!(t.com1_mhz);
        pull_f64!(t.com2_mhz);
        pull_f64!(t.nav1_mhz);
        pull_f64!(t.nav2_mhz);

        pull_i32!(t.light_landing);
        pull_i32!(t.light_beacon);
        pull_i32!(t.light_strobe);
        pull_i32!(t.light_taxi);
        pull_i32!(t.light_nav);
        pull_i32!(t.light_logo);

        pull_i32!(t.ap_master);
        pull_i32!(t.ap_heading);
        pull_i32!(t.ap_altitude);
        pull_i32!(t.ap_nav);
        pull_i32!(t.ap_approach);

        pull_f64!(t.eng1_ff_pph);
        pull_f64!(t.eng2_ff_pph);
        pull_f64!(t.eng3_ff_pph);
        pull_f64!(t.eng4_ff_pph);

        pull_f64!(t.spoilers_handle_position);
        pull_i32!(t.spoilers_armed);

        pull_f64!(t.pushback_state);

        pull_i32!(t.apu_switch);
        pull_f64!(t.apu_pct_rpm);
        pull_i32!(t.battery_master);
        pull_i32!(t.avionics_master);
        pull_i32!(t.pitot_heat);
        pull_i32!(t.eng1_anti_ice);
        pull_i32!(t.eng2_anti_ice);
        pull_i32!(t.eng3_anti_ice);
        pull_i32!(t.eng4_anti_ice);
        pull_i32!(t.structural_deice);

        pull_f64!(t.fbw_xpdr);
        pull_f64!(t.fbw_ap_active);
        pull_f64!(t.fbw_ap_hdg);
        pull_f64!(t.fbw_ap_alt);
        pull_f64!(t.fbw_ap_nav);
        pull_f64!(t.fbw_ap_appr);
        pull_f64!(t.fbw_total_fuel_kg);

        pull_f64!(t.fnx_beacon);
        pull_f64!(t.fnx_strobe);
        pull_f64!(t.fnx_nav_logo);
        pull_f64!(t.fnx_park_brake);
        pull_f64!(t.fnx_signs_seatbelts);
        pull_f64!(t.fnx_signs_smoking);
        pull_f64!(t.fnx_apu_master);
        pull_f64!(t.fnx_apu_start);
        pull_f64!(t.fnx_eng1_anti_ice);
        pull_f64!(t.fnx_eng2_anti_ice);
        pull_f64!(t.fnx_wing_anti_ice);
        pull_f64!(t.fnx_probe_heat);
        pull_f64!(t.fnx_bat1);
        pull_f64!(t.fnx_bat2);
        pull_f64!(t.fnx_ext_pwr);
        pull_f64!(t.fnx_fcu_ap1);
        pull_f64!(t.fnx_fcu_ap2);
        pull_f64!(t.fnx_fcu_appr);
        pull_f64!(t.fnx_fcu_athr);
        pull_f64!(t.fnx_fcu_alt);
        pull_f64!(t.fnx_fcu_hdg);
        pull_f64!(t.fnx_fcu_spd);
        pull_f64!(t.fnx_fcu_vs);
        pull_f64!(t.fnx_autobrake_lo);
        pull_f64!(t.fnx_autobrake_med);
        pull_f64!(t.fnx_autobrake_max);

        // v0.7.16 Fenix A32x extension LVars — same TELEMETRY_FIELDS
        // order as registered above.
        pull_f64!(t.fnx_ext_lt_wing);
        pull_f64!(t.fnx_ext_lt_rwy_turnoff);
        pull_f64!(t.fnx_ext_lt_landing_l);
        pull_f64!(t.fnx_ext_lt_landing_r);
        pull_f64!(t.fnx_ext_lt_landing_both);
        pull_f64!(t.fnx_ext_lt_nose);
        pull_f64!(t.fnx_fc_flaps_lever);

        // v0.13.13: FSR Phenom 300E Engine-Knob LVars — gleiche
        // TELEMETRY_FIELDS-Reihenfolge wie oben registriert. Werte:
        //   0 = STOP   (engine commanded off)
        //   1 = RUN    (engine commanded running)
        //   2 = START  (engine in start sequence)
        pull_f64!(t.fsr_phenom_eng1_knob);
        pull_f64!(t.fsr_phenom_eng2_knob);

        // Aerosoft A340-600 (ToLiss port) — gleiche TELEMETRY_FIELDS-
        // Reihenfolge wie am Tabellen-Ende registriert (Lockstep):
        // 4× COMBUSTION EX1 (bool), 4× TURB ENG CORRECTED FF (f64),
        // 5× AB_AP_*_LIGHT_ON LVars (f64).
        pull_i32!(t.eng1_combustion_ex1);
        pull_i32!(t.eng2_combustion_ex1);
        pull_i32!(t.eng3_combustion_ex1);
        pull_i32!(t.eng4_combustion_ex1);
        pull_f64!(t.eng1_ff_corrected_pph);
        pull_f64!(t.eng2_ff_corrected_pph);
        pull_f64!(t.eng3_ff_corrected_pph);
        pull_f64!(t.eng4_ff_corrected_pph);
        pull_f64!(t.a346_ap1_light);
        pull_f64!(t.a346_ap2_light);
        pull_f64!(t.a346_athr_light);
        pull_f64!(t.a346_appr_light);
        pull_f64!(t.a346_loc_light);

        // Aerosoft A346 full profile (v0.16.4) — gleiche TELEMETRY_
        // FIELDS-Reihenfolge wie am Tabellen-Ende registriert
        // (Lockstep): 2× Signs, 6× Anti-Ice, 2× BAT-OFF-Lampen,
        // Autobrake-Mode, Gear-Lever — alle f64.
        pull_f64!(t.a346_seatbelt_sw);
        pull_f64!(t.a346_no_smoking_sw);
        pull_f64!(t.a346_antiice_engl1);
        pull_f64!(t.a346_antiice_engl2);
        pull_f64!(t.a346_antiice_engr1);
        pull_f64!(t.a346_antiice_engr2);
        pull_f64!(t.a346_antiice_wing);
        pull_f64!(t.a346_antiice_probewindow);
        pull_f64!(t.a346_bat1_off_light);
        pull_f64!(t.a346_bat2_off_light);
        pull_f64!(t.a346_autobrake_mode);
        pull_f64!(t.a346_gear_lever);
        // ---- iniBuilds A350 (v0.16.8) ----
        pull_f64!(t.a350_ap1_on);
        pull_f64!(t.a350_ap2_on);
        pull_f64!(t.a350_athr_light);
        pull_f64!(t.a350_appr_light);
        pull_f64!(t.a350_loc_light);

        // ---- v0.16.10 (#Premium) — Lockstep mit dem Tabellen-Ende:
        // Gruppe A (13× Fenix), B (17× FBW), C (23× INI), D (12× A346),
        // E (14× MD-11), F (10× iFly, v0.16.11), G (17× FSLabs,
        // v0.16.14), alle f64.
        pull_f64!(t.fnx_perf_v1);
        pull_f64!(t.fnx_perf_vr);
        pull_f64!(t.fnx_perf_v2);
        pull_f64!(t.fnx_perf_flex);
        pull_f64!(t.fnx_master_caution);
        pull_f64!(t.fnx_master_warning);
        pull_f64!(t.fnx_speedbrake_handle);
        pull_f64!(t.fnx_fcu_spd_managed);
        pull_f64!(t.fnx_fcu_hdg_managed);
        pull_f64!(t.fnx_fcu_alt_managed);
        pull_f64!(t.fnx_baro_std);
        pull_f64!(t.fnx_eng1_fire);
        pull_f64!(t.fnx_eng2_fire);

        pull_f64!(t.fbw_ap1_active);
        pull_f64!(t.fbw_ap2_active);
        pull_f64!(t.fbw_athr_status);
        pull_f64!(t.fbw_athr_mode);
        pull_f64!(t.fbw_fma_lateral);
        pull_f64!(t.fbw_fma_vertical);
        pull_f64!(t.fbw_fwc_phase);
        pull_f64!(t.fbw_vspeeds_v2);
        pull_f64!(t.fbw_vspeeds_vls);
        pull_f64!(t.fbw_vspeeds_vapp);
        pull_f64!(t.fbw_autobrake_armed_mode);
        pull_f64!(t.fbw_flaps_handle_index);
        pull_f64!(t.fbw_spoilers_armed);
        pull_f64!(t.fbw_ground_spoilers_active);
        pull_f64!(t.fbw_fcu_spd_dot);
        pull_f64!(t.fbw_fcu_hdg_dot);
        pull_f64!(t.fbw_fcu_alt_managed);

        pull_f64!(t.ini_roll_mode);
        pull_f64!(t.ini_pitch_mode);
        pull_f64!(t.ini_throttle_mode);
        pull_f64!(t.ini_v1);
        pull_f64!(t.ini_vr);
        pull_f64!(t.ini_v2);
        pull_f64!(t.ini_vls);
        pull_f64!(t.ini_vapp);
        pull_f64!(t.ini_vref);
        pull_f64!(t.ini_flex_temp);
        pull_f64!(t.ini_lever_toga);
        pull_f64!(t.ini_lever_flex_mct);
        pull_f64!(t.ini_lever_cl);
        pull_f64!(t.ini_flaps_handle_index);
        pull_f64!(t.ini_ground_spoilers);
        pull_f64!(t.ini_autobrake_engaged);
        pull_f64!(t.ini_master_caution);
        pull_f64!(t.ini_master_warning);
        pull_f64!(t.ini_fuel_flow1_kg);
        pull_f64!(t.ini_fuel_flow2_kg);
        pull_f64!(t.ini_fuel_flow3_kg);
        pull_f64!(t.ini_fuel_flow4_kg);
        pull_f64!(t.ini_autobrake_level);

        pull_f64!(t.a346_flight_phase);
        pull_f64!(t.a346_fcu_spd_managed);
        pull_f64!(t.a346_fcu_hdg_managed);
        pull_f64!(t.a346_fcu_vs_managed);
        pull_f64!(t.a346_master_warning_light);
        pull_f64!(t.a346_master_caution_light);
        pull_f64!(t.a346_spd_brk_lever_pos);
        pull_f64!(t.a346_spoiler_lever_armed);
        pull_f64!(t.a346_eng1_rev_ratio);
        pull_f64!(t.a346_eng2_rev_ratio);
        pull_f64!(t.a346_eng3_rev_ratio);
        pull_f64!(t.a346_eng4_rev_ratio);

        pull_f64!(t.md11_ap_state);
        pull_f64!(t.md11_ats_state);
        pull_f64!(t.md11_ats_clamp);
        pull_f64!(t.md11_afs_spd);
        pull_f64!(t.md11_afs_hdg);
        pull_f64!(t.md11_afs_alt);
        pull_f64!(t.md11_afs_vs);
        pull_f64!(t.md11_v1);
        pull_f64!(t.md11_vr);
        pull_f64!(t.md11_v2);
        pull_f64!(t.md11_eng1_n1);
        pull_f64!(t.md11_eng2_n1);
        pull_f64!(t.md11_eng3_n1);
        pull_f64!(t.md11_autobrake_sw);

        pull_f64!(t.ifly_cmd_a_light);
        pull_f64!(t.ifly_cmd_b_light);
        pull_f64!(t.ifly_at_arm_light);
        pull_f64!(t.ifly_master_caution_light);
        pull_f64!(t.ifly_fire_warning_light);
        pull_f64!(t.ifly_cabin_alt_warning_light);
        pull_f64!(t.ifly_eng1_reverser);
        pull_f64!(t.ifly_eng2_reverser);
        pull_f64!(t.ifly_speedbrakes_extended_light);
        pull_f64!(t.ifly_autobrake_sw);

        pull_f64!(t.fsl_ap1_light);
        pull_f64!(t.fsl_ap2_light);
        pull_f64!(t.fsl_athr_light);
        pull_f64!(t.fsl_appr_light);
        pull_f64!(t.fsl_loc_light);
        pull_f64!(t.fsl_fcu_spd);
        pull_f64!(t.fsl_fcu_hdg);
        pull_f64!(t.fsl_fcu_alt);
        pull_f64!(t.fsl_fcu_vs);
        pull_f64!(t.fsl_fcu_spd_managed);
        pull_f64!(t.fsl_fcu_hdg_managed);
        pull_f64!(t.fsl_fcu_alt_managed);
        pull_f64!(t.fsl_fcu_spd_dashed);
        pull_f64!(t.fsl_fcu_hdg_dashed);
        pull_f64!(t.fsl_autobrake_lo_light);
        pull_f64!(t.fsl_autobrake_med_light);
        pull_f64!(t.fsl_autobrake_max_light);
        // ---- FSLabs A321 PREMIUM (v0.16.20) ----
        pull_f64!(t.fsl_park_brake_switch);
        pull_f64!(t.fsl_eng1_mstr_switch);
        pull_f64!(t.fsl_eng2_mstr_switch);
        pull_f64!(t.fsl_wheel_chocks);
        pull_f64!(t.fsl_baro_std);
        pull_f64!(t.fsl_master_caution);
        pull_f64!(t.fsl_master_warning);
        pull_f64!(t.fsl_spd_brk_lever);
        pull_f64!(t.fsl_engfire1_lt);
        pull_f64!(t.fsl_engfire2_lt);
        pull_f64!(t.fsl_eng1_anti_ice);
        pull_f64!(t.fsl_eng2_anti_ice);
        pull_f64!(t.fsl_xpdr_mode_switch);
        // v0.16.20 (Review-Fund): XPDR ON/OFF — neuer outermost-Slot.
        pull_f64!(t.fsl_xpdr_on_off_switch);
        // ---- Contrail Falcon 50 PREMIUM (v0.17.x) ----
        pull_f64!(t.contrail_fma_lat_active);
        pull_f64!(t.contrail_fma_lat_armed);
        pull_f64!(t.contrail_fma_vert_active);
        pull_f64!(t.contrail_fma_vert_armed1);
        // Phase 2b: Autothrottle + Feuerlampen.
        pull_f64!(t.contrail_autothrottle_active);
        pull_f64!(t.contrail_fire_eng1);
        pull_f64!(t.contrail_fire_eng2);
        pull_f64!(t.contrail_fire_eng3);

        pull_f64!(t.syn_fg_lnav);
        pull_f64!(t.syn_fg_heading);
        pull_f64!(t.syn_fg_approach);
        pull_f64!(t.syn_fg_altitude);
        pull_f64!(t.syn_fg_vnav);
        pull_f64!(t.syn_fg_vs);
        pull_f64!(t.syn_fg_fpa);
        pull_f64!(t.syn_fg_flight_level);
        pull_f64!(t.syn_caution_pba);
        pull_f64!(t.syn_warning_pba);
        pull_f64!(t.syn_autobrake);
        pull_f64!(t.syn_flight_stage);
        pull_f64!(t.syn_flap_lever);
        pull_f64!(t.syn_ap_master);
        pull_f64!(t.syn_at_master);
        pull_f64!(t.syn_seatbelt_sign);
        pull_f64!(t.syn_no_smoking_sign);
        pull_f64!(t.ifly_park_brake_sw);
        pull_f64!(t.flap_handle_index);
        pull_f64!(t.flap_num_positions);

        pull_f64!(t.simulation_rate);
        pull_i32!(t.slew_active);

        // ---- Gruppe J: Synaptic A220 Vollausbau ----
        pull_f64!(t.syn_vapp);
        pull_f64!(t.syn_vr);
        pull_f64!(t.syn_flex_temp);
        pull_f64!(t.syn_eng1_reverser);
        pull_f64!(t.syn_eng2_reverser);
        pull_f64!(t.syn_apu_switch);
        pull_f64!(t.syn_wing_anti_ice);
        pull_f64!(t.syn_aural_cfg_flaps);
        pull_f64!(t.syn_aural_cfg_spoilers);
        pull_f64!(t.syn_aural_cfg_trim);
        pull_f64!(t.syn_aural_cfg_brakes);
        pull_f64!(t.syn_aural_cfg_thrust_lever);
        pull_f64!(t.syn_aural_cfg_sidestick);
        pull_f64!(t.syn_aural_cfg_autopilot);
        pull_f64!(t.syn_aural_cfg_autothrottle);
        pull_f64!(t.syn_aural_glideslope);
        pull_i32!(t.eng1_combustion_state);
        pull_i32!(t.eng2_combustion_state);
        pull_i32!(t.eng3_combustion_state);
        pull_i32!(t.eng4_combustion_state);

        // ---- Gruppe K (Audit 26.09.2026) ----
        pull_f64!(t.fnx_xpdr_operation);
        pull_f64!(t.fnx_xpdr_mode);
        pull_f64!(t.ini_spoilers_armed);
        pull_f64!(t.ini_apu_master_switch);
        pull_f64!(t.ini_tcas_mode);
        pull_f64!(t.ini_seatbelts_switch);
        pull_f64!(t.a346_xpdr_stby_auto_on);
        pull_f64!(t.a346_xpdr_tcas_mode);
        pull_f64!(t.a346_apu_master_on);
        pull_f64!(t.md11_xpdr_mode_kb);
        pull_f64!(t.fsr_pax_switch);
        pull_f64!(t.pmdg737_speedbrake_arm_sw);
        pull_f64!(t.pmdg737_xpdr_mode_sw);
        pull_f64!(t.pmdg737_autobrake_sw);
        pull_f64!(t.pmdg737_fasten_belts_sw);
        pull_f64!(t.pmdg777_speedbrake_lever_sw);
        pull_f64!(t.pmdg777_xpdr_mode_sw);
        pull_f64!(t.pmdg777_seat_belts_sw);
        pull_f64!(t.fsl_strobe_sw);
        pull_f64!(t.fsl_seatbelts_sw);
        pull_f64!(t.fsl_apu_master_bot);
        pull_f64!(t.ini_lights_strobe);
        pull_f64!(t.ifly_xpdr_mode_sw);
        pull_f64!(t.ifly_fasten_belts_sw);
        pull_f64!(t.ifly_spoiler_lever);
        pull_f64!(t.md11_seat_belts_sw);
        pull_f64!(t.md11_spdbrk_handle);
        pull_f64!(t.md11_spdbrk_rng);
        pull_f64!(t.ini_autobrake_armed);
        pull_f64!(t.ini_autobrake_disconnected);
        pull_f64!(t.ini_btv_exit_selected);
        pull_f64!(t.fss_beacon_sw);
        pull_f64!(t.fss_strobe_sw);
        pull_f64!(t.fss_nav_sw);
        pull_f64!(t.fss_landing_l_sw);
        pull_f64!(t.fss_landing_r_sw);
        pull_f64!(t.fss_landing_nose_sw);
        pull_f64!(t.fss_taxi_nose_sw);
        pull_f64!(t.fss_taxi_side_sw);
        pull_f64!(t.fss_fasten_belt_sw);
        pull_f64!(t.fss_apu_master);
        pull_f64!(t.fss_autobrake);
        pull_f64!(t.fss_parkbrake_lever);
        pull_f64!(t.fss_ap_lampe);
        pull_f64!(t.fss_hdg_lampe);
        pull_f64!(t.fss_nav_lampe);
        pull_f64!(t.fss_alt_lampe);
        pull_f64!(t.fss_app_lampe);
        pull_f64!(t.ini_strobe_light_switch);
        pull_f64!(t.ini_tcas_stby_state);
        pull_f64!(t.zulu_time_s);
        pull_f64!(t.zulu_tag_im_jahr);
        pull_f64!(t.zulu_jahr);
        pull_f64!(t.fbw_park_brake_lever);
        pull_f64!(t.fbw_apu_master);
        pull_f64!(t.fbw_tcas_position);
        pull_f64!(t.fbw_strobe);
        pull_f64!(t.ini_fcu_hdg_dashed);
        pull_f64!(t.fnx_fcu_ap1_lampe);
        pull_f64!(t.fnx_fcu_ap2_lampe);
        pull_f64!(t.fnx_fcu_athr_lampe);
        pull_f64!(t.fnx_fcu_appr_lampe);
        pull_f64!(t.fnx_fcu_hdg_dashed);
        pull_f64!(t.fss_vref);
        pull_f64!(t.bbs_seatbelts_sw);
        pull_f64!(t.bbs_no_smoking_sw);
        pull_f64!(t.bbs_gurt_lampe_kabine);
        pull_f64!(t.bbs_beacon_sw);
        pull_f64!(t.bbs_strobe_sw);
        pull_f64!(t.bbs_nav_sw);
        pull_f64!(t.bbs_logo_sw);
        pull_f64!(t.bbs_wing_sw);
        pull_f64!(t.bbs_landing_l_sw);
        pull_f64!(t.bbs_landing_r_sw);
        pull_f64!(t.bbs_landing_nose_sw);
        pull_f64!(t.bbs_apu_sw);
        pull_f64!(t.bbs_autobrake_knob);
        pull_f64!(t.bbs_tcas_mode_knob);
        pull_f64!(t.bbs_at_arm_switch);
        pull_f64!(t.bbs_cmd_l_lampe);
        pull_f64!(t.bbs_cmd_c_lampe);
        pull_f64!(t.bbs_cmd_r_lampe);
        pull_f64!(t.bbs_hdg_hold_lampe);
        pull_f64!(t.bbs_alt_hold_lampe);
        pull_f64!(t.bbs_lnav_lampe);
        pull_f64!(t.bbs_loc_lampe);
        pull_f64!(t.bbs_app_lampe);
        pull_f64!(t.syn_nav_lights);
        pull_f64!(t.syn_beacon_lights);
        pull_f64!(t.syn_strobe_lights);
        pull_f64!(t.syn_logo_lights);
        pull_f64!(t.syn_taxi_lights);
        pull_f64!(t.syn_landing_l_lights);
        pull_f64!(t.syn_landing_r_lights);
        pull_f64!(t.syn_landing_nose_lights);
        pull_f64!(t.syn_transponder_mode);
        pull_opt_f64!(t.fenix_rmp1_aktiv_khz);
        pull_opt_f64!(t.fenix_rmp1_standby_khz);
        pull_opt_f64!(t.fenix_rmp2_aktiv_khz);
        pull_opt_f64!(t.fenix_rmp2_standby_khz);
        pull_f64!(t.ifly_hdg_sel_lampe);
        pull_f64!(t.ifly_lnav_lampe);
        pull_f64!(t.ifly_vor_loc_lampe);
        pull_f64!(t.ifly_app_lampe);
        pull_f64!(t.ifly_alt_hld_lampe);
        pull_f64!(t.ifly_vnav_lampe);
        pull_f64!(t.ifly_lvl_chg_lampe);
        pull_f64!(t.ifly_vs_lampe);
        pull_f64!(t.ifly_n1_lampe);
        pull_f64!(t.ifly_speed_lampe);
        pull_f64!(t.ifly_no_smoking_sw);
        pull_f64!(t.ifly_wing_light_sw);
        pull_f64!(t.ifly_wheel_well_light_sw);
        pull_f64!(t.ifly_landing_light_1_sw);
        pull_f64!(t.ifly_landing_light_2_sw);
        pull_f64!(t.pmdg737_cmd_a);
        pull_f64!(t.pmdg737_cmd_b);
        pull_f64!(t.pmdg737_at_arm);
        pull_f64!(t.pmdg737_vnav);
        pull_f64!(t.pmdg737_lnav);
        pull_f64!(t.pmdg737_vor_loc);
        pull_f64!(t.pmdg737_lvl_chg);
        pull_f64!(t.pmdg737_hdg_sel);
        pull_f64!(t.pmdg737_app);
        pull_f64!(t.pmdg737_alt_hold);
        pull_f64!(t.pmdg737_master_caution);
        pull_f64!(t.pmdg737_fire_warn);
        pull_f64!(t.pmdg737_no_smoking_sw);
        pull_f64!(t.pmdg777_ap_l);
        pull_f64!(t.pmdg777_ap_r);
        pull_f64!(t.pmdg777_at);
        pull_f64!(t.pmdg777_lnav);
        pull_f64!(t.pmdg777_hdg_hold);
        pull_f64!(t.pmdg777_alt_hold);
        pull_f64!(t.pmdg777_loc);
        pull_f64!(t.pmdg777_app);
        pull_f64!(t.pmdg777_master_caution);
        pull_f64!(t.pmdg777_master_warning);
        pull_f64!(t.pmdg777_no_smoking_sw);
        pull_f64!(t.fbw_master_caution);
        pull_f64!(t.fbw_master_warning);
        pull_f64!(t.fbw_no_smoking_sw);
        pull_f64!(t.ini_no_smoking_sw);
        pull_f64!(t.ini_lights_wing);
        pull_f64!(t.ini_eng_anti_ice1);
        pull_f64!(t.ini_eng_anti_ice2);
        pull_f64!(t.ini_eng_anti_ice3);
        pull_f64!(t.ini_eng_anti_ice4);
        pull_f64!(t.ini_wing_anti_ice1);
        pull_f64!(t.ini_a330_eng1_anti_ice);
        pull_f64!(t.ini_a330_eng2_anti_ice);
        pull_f64!(t.ini_a330_wing_anti_ice);
        pull_f64!(t.fsl_wing_anti_ice);
        pull_f64!(t.fss_at_lampe);
        pull_f64!(t.fss_eng1_ice_btn);
        pull_f64!(t.fss_eng2_ice_btn);
        pull_f64!(t.fss_master_caut);
        pull_f64!(t.fss_master_warn);
        pull_f64!(t.fss_nosmoking_schild);
        pull_f64!(t.bbs_anti_ice_l);
        pull_f64!(t.bbs_anti_ice_r);
        pull_f64!(t.bbs_anti_ice_wing);
        pull_f64!(t.bbs_vnav_lampe);
        pull_f64!(t.bbs_flch_lampe);
        pull_f64!(t.bbs_vs_lampe);
        pull_f64!(t.bbs_spd_lampe);
        pull_f64!(t.bbs_thr_lampe);
        pull_f64!(t.md11_master_caution);
        pull_f64!(t.md11_master_warning);
        pull_f64!(t.md11_eng1_anti_ice);
        pull_f64!(t.md11_eng2_anti_ice);
        pull_f64!(t.md11_eng3_anti_ice);
        pull_f64!(t.md11_wing_anti_ice);
        pull_f64!(t.md11_no_smoking_schild);
        pull_f64!(t.msatr_master_caution);
        pull_f64!(t.msatr_master_warning);
        pull_f64!(t.ini_level_off_lampe);
        pull_f64!(t.a346_alt_lampe);
        pull_f64!(t.pmdg737_ldg_einfahr_l);
        pull_f64!(t.pmdg737_ldg_einfahr_r);
        pull_f64!(t.pmdg737_ldg_fest_l);
        pull_f64!(t.pmdg737_ldg_fest_r);
        pull_f64!(t.pmdg777_ldg_l);
        pull_f64!(t.pmdg777_ldg_bug);
        pull_f64!(t.pmdg777_ldg_r);
        pull_f64!(t.a346_ldg_schalter);
        pull_f64!(t.asobo_baro_std);
        pull_f64!(t.asobo_landing_1);
        pull_f64!(t.asobo_landing_2);
        pull_f64!(t.asobo_taxi_1);
        pull_f64!(t.asobo_strobe_1);
        pull_f64!(t.asobo_beacon_1);
        pull_f64!(t.asobo_nav_1);
        pull_f64!(t.asobo_logo_1);
        pull_f64!(t.asobo_wing_1);
        pull_f64!(t.asobo_pitot_1);
        pull_f64!(t.asobo_ap1_status);
        pull_f64!(t.ini_probe_window_heat);
        pull_f64!(t.ini_loc_taste);
        pull_f64!(t.ini_appr_taste);
        pull_f64!(t.bbs_master_warning);
        pull_f64!(t.bbs_master_caution);
        pull_f64!(t.a346_wing_schalter);
        pull_f64!(t.a346_strobe_schalter);
        pull_f64!(t.syn_wing_insp);
        pull_f64!(t.fss_insp_sw);
        pull_f64!(t.fss_fma_quer);
        pull_f64!(t.fss_fma_quer_arm);
        pull_f64!(t.fss_fma_senkrecht);
        pull_f64!(t.fss_fma_senkrecht_arm);
        pull_f64!(t.fss_fma_at_status);
        pull_f64!(t.fss_fma_at_aktiv);
        pull_f64!(t.fss_fma_at_scharf);
        pull_f64!(t.fss_ads_heater);
        pull_f64!(t.bbs_auto_throttle);
        pull_f64!(t.pmdg737_vs);
        pull_f64!(t.ini_wing_light_sw);
        pull_f64!(t.ini_athr_scharf);
        pull_f64!(t.ini_mcu_hdg_lampe);
        pull_f64!(t.ini_mcu_nav_lampe);
        pull_f64!(t.ini_fmgs_senkrecht);
        pull_f64!(t.fsl_no_smoking_sw);
        pull_f64!(t.ini_track_fpa);
        pull_f64!(t.ini_fcu_vs_dashed);
        pull_f64!(t.std_vertical_hold);
        pull_f64!(t.ini_no_mobile_sw);
        pull_f64!(t.fnx_fcu_track_fpa);
        pull_f64!(t.fnx_fcu_vs_dashed);
        pull_f64!(t.fnx_fcu_loc_lampe);
        pull_f64!(t.fsl_fcu_track_fpa);
        pull_f64!(t.fsl_fcu_vs_dashed);
        pull_f64!(t.fnx_apu_avail);
        pull_f64!(t.syn_apu_rpm);
        // Option: ein abgeschnittener Block bleibt None, nie 0 g.
        pull_opt_f64!(t.semibody_loadfactor_y);
        pull_f64!(t.roh_std_autobrake_switch_cb);
        // Option: ein abgeschnittener Block (SimVar abgelehnt) bleibt None.
        pull_opt_f64!(t.std_cabin_seatbelts_alert);
        pull_opt_f64!(t.std_light_landing_on_1);
        pull_opt_f64!(t.std_light_landing_on_2);
        pull_opt_f64!(t.design_vs0);
        pull_opt_f64!(t.com1_standby_mhz);
        pull_opt_f64!(t.com2_standby_mhz);
        pull_opt_f64!(t.com1_transmit);
        pull_opt_f64!(t.com2_transmit);
        pull_opt_f64!(t.com1_receive);
        pull_opt_f64!(t.com2_receive);

        // Silence the unused-assignment warning the last `pull_*!`
        // emits (the macro always advances `off`/`feld`, but the very
        // last call doesn't read them again).
        let _ = (off, feld);

        t
    }
}

/// Convenience used by the worker: parse + remap to `SimSnapshot`.
///
/// v0.7.17 (F-001): The previous `fenix_beta_enabled` parameter is
/// removed. The Fenix-A32x LVAR overrides are now ALWAYS applied
/// when `AircraftProfile::is_fenix()` returns true. Tester-Feedback
/// during the v0.7.16 opt-in beta phase was positive — no regression
/// observed, mapping verified against the live `FNX32X_Interior.xml`.
///
/// `cfg_pfad`: aircraft.cfg-Pfad aus dem letzten `AircraftLoaded` (Audit
/// 26.09.2026) — zweite Quelle der Profilerkennung fuer MSFS-2024-Titel
/// ohne Hersteller, siehe `AircraftProfile::detect_mit_pfad`.
pub fn parse(bytes: &[u8], simulator: Simulator, cfg_pfad: Option<&str>) -> SimSnapshot {
    parse_mit_eingaben(
        bytes,
        simulator,
        cfg_pfad,
        &std::collections::BTreeMap::new(),
        &OptionaleWerte::default(),
        &[],
        &mut StandardAnschnallSperre::offen(),
    )
}

/// Sperre fuer den Rueckfall auf die Standard-SimVar
/// `CABIN SEATBELTS ALERT SWITCH` (26.10.2026, LTU 152 / ICE 520): Muster
/// ohne Profil, die die SimVar nicht bedienen (BlueBird 757, Black
/// Square …), liefern dauerhaft 0 — die Kabine nahm das als „Schalter
/// AUS" und sagte „Anschnallzeichen aus" direkt nach dem Abheben an. Wie
/// beim X-Plane-Standard-Dataref zaehlt der Wert erst, wenn er in diesem
/// Flugzeug einmal stabil (2 Bloecke) AN war; bis dahin `None`. Gilt fuer
/// den Standard-Rueckfall und fuer die noch ungemessene BlueBird-757-LVar —
/// andere Profile mit eigener Quelle beruehrt sie nicht. Zuruecksetzen bei
/// SimStart und Flugzeugwechsel (Adapter).
#[derive(Debug, Clone, Default)]
pub struct StandardAnschnallSperre {
    an_in_folge: u8,
    frei: bool,
    /// Weitere Standard-SimVars (Index = `OPT_*`), die in diesem Flugzeug
    /// schon einmal AN waren — gleiche Regel, siehe [`Self::ab_einmal_an`].
    /// Dahinter: vier Autopilotmodi ([`RIEGEL_MODI`]), das Landelicht
    /// ([`RIEGEL_LANDELICHT`]), Baro STD ([`RIEGEL_BARO_STD`]) und
    /// HDG/NAV bei iniBuilds ([`RIEGEL_INI_HDG_NAV`]) und der Strobe-Schalter
    /// des A320neo V2 und des A380 ([`RIEGEL_INI_STROBE`]), dann die beiden
    /// FCU-Fenster von Fenix und FSLabs ([`RIEGEL_FCU_HDG`], [`RIEGEL_FCU_VS`]),
    /// APU-Drehzahl und -AVAIL ([`RIEGEL_APU_DREHZAHL`], [`RIEGEL_APU_AVAIL`]).
    einmal_an: [bool; OPTIONALE_FELDER.len() + 12],
}

/// Erster von vier Plaetzen (HDG, ALT, NAV, APPR) in
/// [`StandardAnschnallSperre`] fuer Muster, deren Quelle tot sein kann.
const RIEGEL_MODI: usize = OPTIONALE_FELDER.len();
/// Platz fuer das Landelicht aus Schalter-LVars (PMDG ohne SDK, A346).
const RIEGEL_LANDELICHT: usize = RIEGEL_MODI + 4;
/// Platz fuer Baro STD aus den Asobo-Bausteinen.
const RIEGEL_BARO_STD: usize = RIEGEL_MODI + 5;
/// Platz fuer die iniBuilds-Quelle von HDG/NAV (einmal ungleich 0 = lebt).
const RIEGEL_INI_HDG_NAV: usize = RIEGEL_MODI + 6;
/// Platz fuer den Strobe-Schalter von A320neo V2/A321LR und A380.
const RIEGEL_INI_STROBE: usize = RIEGEL_MODI + 7;
/// Kursfenster von Fenix/FSLabs: einmal gestrichelt (managed) = Quelle lebt.
const RIEGEL_FCU_HDG: usize = RIEGEL_MODI + 8;
/// V/S-Fenster von Fenix/FSLabs: ebenso.
const RIEGEL_FCU_VS: usize = RIEGEL_MODI + 9;
/// APU-Drehzahl: einmal ueber 0 = das Flugzeug bedient `APU PCT RPM`.
const RIEGEL_APU_DREHZAHL: usize = RIEGEL_MODI + 10;
/// Fenix: AVAIL-Lampe der APU einmal an.
const RIEGEL_APU_AVAIL: usize = RIEGEL_MODI + 11;

impl StandardAnschnallSperre {
    /// Anschnallzeichen ohne Sperre (Einzelaufrufe ohne Verlauf, z. B. `parse`).
    pub fn offen() -> Self {
        Self {
            an_in_folge: 0,
            frei: true,
            einmal_an: [false; OPTIONALE_FELDER.len() + 12],
        }
    }

    /// Wert der Standard-SimVar `idx`, sobald sie in diesem Flugzeug einmal
    /// AN war; vorher `None` — ein Muster ohne Schubautomatik oder
    /// Fluegellicht liefert dauerhaft 0 und bekaeme sonst ein „AUS".
    fn ab_einmal_an(&mut self, idx: usize, wert: Option<bool>) -> Option<bool> {
        if wert == Some(true) {
            self.einmal_an[idx] = true;
        }
        wert.filter(|_| self.einmal_an[idx])
    }

    fn filtern(&mut self, wert: Option<u8>) -> Option<u8> {
        if self.frei {
            return wert;
        }
        match wert {
            Some(n) if n != 0 => {
                self.an_in_folge = self.an_in_folge.saturating_add(1);
                if self.an_in_folge >= 2 {
                    self.frei = true;
                    return wert;
                }
            }
            _ => self.an_in_folge = 0,
        }
        None
    }
}

/// Wie [`parse`], zusaetzlich mit den Werten der abonnierten MSFS-2024-
/// Input-Events (Name ohne `B:` → Wert, siehe `crate::eingabe_events`)
/// und denen der optionalen Definitionen (`OPTIONALE_FELDER`); ohne die
/// bei dieser Verbindung nicht registrierten Hauptfelder (`ausgelassen`).
pub fn parse_mit_eingaben(
    bytes: &[u8],
    simulator: Simulator,
    cfg_pfad: Option<&str>,
    eingaben: &std::collections::BTreeMap<String, f64>,
    optionale: &OptionaleWerte,
    ausgelassen: &[usize],
    anschnall_sperre: &mut StandardAnschnallSperre,
) -> SimSnapshot {
    let mut t = Telemetry::from_block_ohne(bytes, ausgelassen);
    t.eingaben = eingaben.clone();
    // Fehlt EX1 (MSFS 2020), bleibt 0 → Kraftstoff aus der Legacy-SimVar.
    t.fuel_total_lb_ex1 = optionale.0[OPT_FUEL_EX1].unwrap_or(0.0);
    t.std_transponder_state = optionale.0[OPT_TRANSPONDER_STATE];
    t.std_navcom1_strom = optionale.0[OPT_NAVCOM1_STROM];
    let opt = |i: usize| optionale.0[i].map(|v| v != 0.0);
    let lampe = |i: usize| opt(i).map(|aktiv| aktiv && opt(i + 1) != Some(true));
    t.std_light_wing = opt(OPT_LIGHT_WING);
    t.std_at_arm = opt(OPT_AT_ARM);
    t.std_no_smoking = opt(OPT_NO_SMOKING);
    t.std_master_caution = lampe(OPT_MASTER_CAUTION);
    t.std_master_warning = lampe(OPT_MASTER_WARNING);
    t.std_umkehrschub = [optionale.0[OPT_UMKEHRSCHUB], optionale.0[OPT_UMKEHRSCHUB + 1]];
    t.std_fcu_roh = [optionale.0[OPT_FCU_ROH], optionale.0[OPT_FCU_ROH + 1]];
    t.md11_ldg = [optionale.0[OPT_MD11_LDG], optionale.0[OPT_MD11_LDG + 1]];
    telemetry_to_snapshot_gesperrt(t, simulator, cfg_pfad, anschnall_sperre)
}

/// Wert eines abonnierten Input-Events (B:-Variable), falls vorhanden.
fn b_wert(t: &Telemetry, name: &str) -> Option<f64> {
    t.eingaben.get(name).copied().filter(|v| v.is_finite())
}

/// iniBuilds A380 (MSFS 2024) Autobrake aus den Input-Events, gemessen
/// 26.09.2026 durch Drehen des Knopfes: `AIRLINER_MIP_LG_ABRK_KNOB`
/// 0=DISARM 1=BTV 2=LO 3=L2 4=L3 5=HI. BTV=1 gemessen 28.09.2026 im Anflug
/// (0/1/0, mit Landebahn + Abrollweg im OANS — ohne springt der Knopf
/// zurueck, auch in der Luft); LO/L2/HI = 2/3/5 in der Luftmessung
/// bestaetigt. `AIRLINER_MIP_LG_ABRK_RTO` 1 = RTO-Taste gedrueckt.
///
/// ⚠ Die RTO-Taste bleibt nach einmaligem Druecken den GANZEN Flug auf 1
/// (UAE 424, 27.09.2026: RTO=1 vom Rollen bis nach der Landung) — das ist
/// der letzte Tastendruck, nicht der Zustand. Eine Landestufe am Knopf hat
/// deshalb Vorrang; RTO gilt nur, solange der Knopf auf DISARM steht.
/// Vorher stand bei jeder A380-Landung „RTO", obwohl L2 gewaehlt war.
/// Kein Event → None.
/// iniBuilds A380: der tatsaechlich scharfe Zustand aus `L:INI_AUTOBRAKE_LEVEL`
/// — gemessen am Boden (28.09.2026, 07:14) und im Anflug (18:58/20:44):
/// 0=DISARM 1=BTV 4=RTO 5=LO 6=L2 7=L3 8=HI. Anders als die RTO-Taste
/// faellt er nach dem Start zurueck: AIB 422 (28.09.2026) zeigte ueber
/// Knopf + Taste 2481-mal „RTO" in der Luft, weil die Taste auf 1 blieb.
///
/// Stufe 0 heisst DISARM nur, wenn der Knopf auch auf DISARM steht (bzw.
/// nur die Taste gemeldet wird); steht der Knopf auf einer Stufe, gilt er —
/// Schutz, falls die LVar einmal nicht belegt ist. Ohne Events und mit
/// Stufe 0 bleibt es beim bisherigen Weg (`a380_autobrake_label`).
fn a380_autobrake(level: f64, knopf: Option<f64>, rto: Option<f64>) -> Option<String> {
    let n = level.round();
    if (level - n).abs() < 0.25 {
        let aus_level = match n as i64 {
            1 => Some("BTV"),
            4 => Some("RTO"),
            5 => Some("LO"),
            6 => Some("L2"),
            7 => Some("L3"),
            8 => Some("HI"),
            _ => None,
        };
        if let Some(l) = aus_level {
            return Some(l.to_string());
        }
        if n == 0.0 {
            match knopf.map(f64::round) {
                Some(k) if k == 0.0 => return Some("DISARM".to_string()),
                Some(_) => return a380_autobrake_label(knopf, None),
                None => {}
            }
        }
    }
    a380_autobrake_label(knopf, rto)
}

fn a380_autobrake_label(knopf: Option<f64>, rto: Option<f64>) -> Option<String> {
    let rto_gedrueckt = rto.is_some_and(|v| (v - 1.0).abs() < 0.25);
    let Some(k) = knopf else {
        return rto_gedrueckt.then(|| "RTO".to_string());
    };
    if rto_gedrueckt && k.round() == 0.0 {
        return Some("RTO".to_string());
    }
    let n = k.round();
    if (k - n).abs() > 0.25 {
        return None;
    }
    const A380_KNOPF: [&str; 6] = ["DISARM", "BTV", "LO", "L2", "L3", "HI"];
    usize::try_from(n as i64)
        .ok()
        .and_then(|i| A380_KNOPF.get(i))
        .map(|s| s.to_string())
}

/// Map 0.0 → None, anything > 0 → Some. Used for SimVars where a
/// genuine zero is meaningless (frequencies, percentages) so we can
/// tell "this addon doesn't wire it" from "it's actually zero".
fn positive_or_none(v: f32) -> Option<f32> {
    if v > 0.0 {
        Some(v)
    } else {
        None
    }
}

fn read_f64(bytes: &[u8], off: usize) -> Option<f64> {
    bytes.get(off..off + 8).map(|s| {
        let mut buf = [0u8; 8];
        buf.copy_from_slice(s);
        f64::from_le_bytes(buf)
    })
}

fn read_i32(bytes: &[u8], off: usize) -> Option<i32> {
    bytes.get(off..off + 4).map(|s| {
        let mut buf = [0u8; 4];
        buf.copy_from_slice(s);
        i32::from_le_bytes(buf)
    })
}

fn read_str256(bytes: &[u8], off: usize) -> Option<String> {
    bytes.get(off..off + 256).map(|s| {
        let end = s.iter().position(|b| *b == 0).unwrap_or(s.len());
        String::from_utf8_lossy(&s[..end]).into_owned()
    })
}

/// A346 (ToLiss-Port): Gear-Position aus dem SELECTOR LEVER ableiten.
///
/// Die Standard-SimVar `GEAR POSITION` klemmt bei der Aerosoft A346
/// dauerhaft auf "down" (dokumentierter v0.13.17-Aera-Befund) — das
/// Activity-Log zeigte nie "Gear UP" und der Stable-Config-Check sah
/// das Gear immer als ausgefahren. Der Hebel-LVar
/// `L:AB_MPL_LANDING_GEAR_SELECTOR_LEVER` ist die einzige brauchbare
/// Quelle.
///
/// Richtungs-ANNAHME (unverifiziert bis zum ersten Live-Flug):
/// 0 = Lever UP, != 0 = Lever DOWN — die uebliche Konvention solcher
/// Lever-LVars und konsistent damit, dass ein Cold&Dark-Spawn mit
/// uninitialisiertem LVar (0) zwar kurz "up" lesen wuerde, das Log
/// aber nur TRANSITIONEN loggt (der erste Wert latcht still).
/// Sollte der Live-Flug die Gegenrichtung zeigen, ist genau diese
/// eine Funktion zu invertieren.
///
/// Konsumenten von `gear_position` (alle display-/analysefeld-seitig,
/// NICHT score-kritisch — auditiert 2026-06-10):
///   * Activity-Log "Gear UP/DOWN" (lib.rs detect_telemetry_changes)
///   * Stable-Config `gear_ok` im Approach-Buffer (informatives
///     PIREP-/MQTT-Feld; fliesst NICHT in compute_sub_scores ein)
///   * MQTT-Live-Map-Payload (Anzeige)
fn a346_gear_position_from_lever(lever: f64) -> f32 {
    // KORPUS-BELEG (13.08.2026): 8 A346-Fluege auf dem VPS, 12 796
    // Reiseflug-Samples — gear_position dort durchgehend 0.0, am Boden/
    // im Anflug 1.0. Die "≠0 = DOWN"-Deutung stimmt also im Feld; ein
    // Tri-State-Hebel mit 1 = OFF haette im Reiseflug dauerhaft DOWN
    // gemeldet. Damit ist diese Skala gemessen, nicht mehr angenommen.
    if lever != 0.0 {
        1.0 // down
    } else {
        0.0 // up
    }
}

/// f64-Pendant zu `positive_or_none` — fuer die Premium-V-Speeds und
/// FLEX-Temp: 0.0 heisst "noch nicht im FMS eingegeben" → None.
fn positive_f64_or_none(v: f64) -> Option<f64> {
    if v > 0.0 {
        Some(v)
    } else {
        None
    }
}

/// iniBuilds A350: belegte Modi (msfs-blind-assist, im Flug gemessen) als
/// Text; andere Nummern bleiben leer und stehen nur in den Rohwerten.
fn ini_a350_label(v: f64, belegt: &[(i32, &str)]) -> Option<String> {
    let n = v.round() as i32;
    if (v - v.round()).abs() >= 0.25 {
        return None;
    }
    belegt.iter().find(|(nr, _)| *nr == n).map(|(_, text)| text.to_string())
}

/// Airbus-FCU → seitliche Betriebsart: Kursfenster gestrichelt = NAV,
/// sonst HDG oder TRK. LOC und APPR leuchten schon „scharf“, dann ist offen,
/// was gerade fuehrt.
fn fcu_quer(ap: bool, anflug: bool, gestrichelt: bool, trk_fpa: bool) -> Option<String> {
    let text = match (gestrichelt, trk_fpa) {
        (true, _) if anflug => return None,
        (true, _) => "NAV",
        (false, true) => "TRK",
        (false, false) => "HDG",
    };
    ap.then(|| text.to_string())
}

/// Airbus-FCU → V/S oder FPA, solange das Fenster eine Zahl zeigt. Alle
/// anderen Betriebsarten stricheln es, welche davon laeuft, bleibt offen.
fn fcu_senkrecht(ap: bool, gestrichelt: bool, trk_fpa: bool) -> Option<String> {
    (ap && !gestrichelt).then(|| if trk_fpa { "FPA" } else { "V/S" }.to_string())
}

/// TFDi MD-11: HDG- und SPD-Fenster zeigen Striche, genau bei −999
/// (Systems Guide). Andere negative Werte sind nicht belegt.
fn md11_striche(v: f64) -> bool {
    (v + 999.0).abs() < 0.25
}

/// Standardwert, dazu eine Lampe, die ihn auf AN hebt.
fn mit_lampe(standard: Option<bool>, lampe: bool) -> Option<bool> {
    if lampe {
        Some(true)
    } else {
        standard
    }
}

/// Roh-Enum-Durchreicher fuer Mode-/Phase-LVars mit UNBEKANNTER
/// Belegung (iniBuilds `INI_*_MODE_ACTIVE`, A346 `TLS_FLIGHT_PHASE`):
/// 0 → None (kein Mode / uninitialisiert), n → "#{n}". So liefert
/// EIN Live-Flug die Decode-Tabelle (Roh-Wert gegen das PFD ablesen),
/// ohne dass ein erfundenes Label im Log landet.
fn raw_enum_label(v: f64) -> Option<String> {
    let n = v.round() as i32;
    if n == 0 {
        None
    } else {
        Some(format!("#{n}"))
    }
}

/// Wahlschalter mit belegter Tabelle, in der 0 eine ECHTE Stellung ist
/// (Audit 26.09.2026). `raw_enum_label` wirft die 0 weg — fuer Mode-LVars
/// richtig (0 = kein Modus), fuer Autobrake-Wahlschalter falsch: beim A220
/// ist 0 = RTO, beim MD-11 0 = T.O. Diese Stellungen gingen verloren.
/// Unbelegte Werte laufen als "#{n}" durch, damit ein Addon-Update
/// auffaellt statt falsch beschriftet zu werden.
fn enum_label_mit_null(v: f64, labels: &[&str]) -> Option<String> {
    let n = v.round() as i64;
    match usize::try_from(n).ok().and_then(|i| labels.get(i)) {
        Some(l) => Some((*l).to_string()),
        None => Some(format!("#{n}")),
    }
}

/// Synaptic A220 `L:A22X Autobrake` 0=RTO 1=OFF 2=LO 3=MED 4=HI —
/// offiziell belegt (docs.synapticsim.com/pilots/simvars), deckt sich mit
/// den HubHop-Output-Presets.
const A220_AUTOBRAKE: &[&str] = &["RTO", "OFF", "LO", "MED", "HI"];
/// TFDi MD-11 `L:MD11_CTR_AUTOBRAKE_SW` (HubHop, Paket
/// FootPedestalUpper.xml:1493): 0=T.O. 1=OFF 2=MIN 3=MED 4=MAX.
const MD11_AUTOBRAKE: &[&str] = &["T.O.", "OFF", "MIN", "MED", "MAX"];
/// FBW A380X `A32NX_AUTOBRAKES_ARMED_MODE` (fbw-a380x/docs/a380-simvars.md):
/// 0=DISARM 1=BTV 2=LOW 3=L2 4=L3 5=HIGH 6=RTO — eine ANDERE Tabelle als
/// beim A32NX (0=DIS 1=LO 2=MED 3=MAX), obwohl die LVar gleich heisst.
const FBW_A380X_AUTOBRAKE: &[&str] = &["DISARM", "BTV", "LOW", "L2", "L3", "HIGH", "RTO"];
/// FSS E-Jets `L:FSS_EXX_AUTOBRAKE` (Paket Front/Front.xml:217-241):
/// 0=RTO 1=OFF 2=LO 3=MED 4=HI.
const FSS_EJET_AUTOBRAKE: &[&str] = &["RTO", "OFF", "LO", "MED", "HI"];

/// Boeing 787 (Microsoft/Horizon) ueber die Standard-SimVar `AUTO BRAKE
/// SWITCH CB`: Stellungen aus HubHop (`SET_AUTOBRAKE_CONTROL`), in Fluegen
/// gesehen 0 am Start, 1 im Flug, 3 zur Landung.
const B787_AUTOBRAKE: &[&str] = &["RTO", "OFF", "1", "2", "3", "4", "MAX"];
/// BlueBird 757 `L:BBS_AUTOBRAKE_KNOB` 0=RTO 1=OFF 2=DISARM 3..6=1..4
/// 7=MAX AUTO (Hersteller-Liste, Stand 21.10.2026).
const BBS757_AUTOBRAKE: &[&str] = &["RTO", "OFF", "DISARM", "1", "2", "3", "4", "MAX"];

/// BlueBird 757 Schilder-Schalter 0=OFF 1=AUTO 2=ON — nur Werte auf einer
/// Raste, sonst `None` (kein erfundenes OFF).
fn bbs757_schild(v: f64) -> Option<u8> {
    match v.round() as i64 {
        n @ 0..=2 if (v - n as f64).abs() < 0.25 => Some(n as u8),
        _ => None,
    }
}

/// Transponder-Label fuer Airbus-Pedestale mit getrenntem ATC-Schalter
/// (0=STBY 1=AUTO 2=ON) und TCAS-Wahlschalter (0=STBY 1=TA 2=TA/RA) —
/// Fenix A32x (`S_XPDR_OPERATION`/`S_XPDR_MODE`) und Aerosoft A346
/// (`AB_PDS_XPDR_STBY_AUTO_ON`/`AB_PDS_XPDR_STBY_TA_TARA`).
///
/// Vokabular wie `pmdg_xpdr_mode_label` (STBY/ALT-OFF/XPNDR/TA/TA-RA),
/// damit alle Muster dieselben Woerter ins Bordbuch schreiben. Festgelegte
/// Abbildung:
///   ATC STBY                    → "STBY"  (Transponder sendet nicht)
///   ATC AUTO/ON + TCAS STBY     → "XPNDR" (Mode S an, TCAS aus)
///   ATC AUTO/ON + TCAS TA       → "TA"
///   ATC AUTO/ON + TCAS TA/RA    → "TA-RA"
/// Unbekannte Stellungen → None (nicht raten).
fn airbus_xpdr_mode_label(atc: f64, tcas: f64) -> Option<String> {
    let label = match (atc.round() as i64, tcas.round() as i64) {
        (0, _) => "STBY",
        (1 | 2, 0) => "XPNDR",
        (1 | 2, 1) => "TA",
        (1 | 2, 2) => "TA-RA",
        _ => return None,
    };
    Some(label.to_string())
}

/// Sim-Uhrzeit (UTC) aus `ZULU YEAR`, `ZULU DAY OF YEAR` (1-basiert) und
/// `ZULU TIME` (Sekunden). Ein abgeschnittener Block liefert 0/0/0 → `None`,
/// ebenso jeder Wert ausserhalb des Plausiblen.
fn sim_zeit_aus(jahr: f64, tag: f64, sekunden: f64) -> Option<chrono::DateTime<Utc>> {
    use chrono::{Duration, TimeZone};
    if !(1900.0..=2200.0).contains(&jahr)
        || !(1.0..=366.0).contains(&tag)
        || !(0.0..86_401.0).contains(&sekunden)
    {
        return None;
    }
    let neujahr = Utc
        .with_ymd_and_hms(jahr.round() as i32, 1, 1, 0, 0, 0)
        .single()?;
    Some(
        neujahr
            + Duration::days(tag.round() as i64 - 1)
            + Duration::milliseconds((sekunden * 1000.0).round() as i64),
    )
}

/// Schalter-LVar in Zehner-Rasten (0/10/20/…) → Rastenindex, nur wenn der
/// Wert nah an einer Raste liegt (±2.5), sonst None.
fn lvar_raste_zehner(v: f64) -> Option<u8> {
    pmdg_lvar_raste(v, 10.0)
}

/// Dreistufiger Schalter 0=OFF 10=AUTO 20=ON (FSLabs, iFly) → Snapshot-
/// Konvention 0=OFF 1=AUTO 2=ON. Zwischenstellungen → None.
fn lvar_raste_0_10_20(v: f64) -> Option<u8> {
    lvar_raste_zehner(v).filter(|n| *n <= 2)
}

/// iniBuilds-Schalter 0=ON 1=AUTO 2=OFF → Snapshot-Konvention 0=OFF
/// 1=AUTO 2=ON (gespiegelt). Andere Werte → None.
fn ini_on_auto_off_gespiegelt(v: f64) -> Option<u8> {
    let n = v.round();
    if (v - n).abs() > 0.25 {
        return None;
    }
    match n as i64 {
        0 => Some(2),
        1 => Some(1),
        2 => Some(0),
        _ => None,
    }
}

/// PMDG-Schalter-LVars stehen in Rasten zu 10 bzw. 50 (HubHop-Presets
/// schreiben genau diese Werte). Rastenindex nur, wenn der Wert nah an
/// einer Raste liegt — ein Schalter mitten im Weg liefert None.
fn pmdg_lvar_raste(v: f64, schritt: f64) -> Option<u8> {
    let n = (v / schritt).round();
    if n < 0.0 || n > 20.0 || (v - n * schritt).abs() > schritt * 0.25 {
        None
    } else {
        Some(n as u8)
    }
}

/// FBW A32NX FMA lateral mode → PFD-Label. Quelle: FBW-Doku
/// (fbw-a32nx/docs/a320-simvars.md, `A32NX_FMA_LATERAL_MODE`).
/// 0 = kein Mode → None; unbekannte Enum-Werte werden als "#{n}"
/// durchgereicht statt verworfen (neue FBW-Versionen koennten das
/// Enum erweitern — der Roh-Wert bleibt dann analysierbar).
fn fbw_fma_lateral_label(n: i32) -> Option<String> {
    Some(match n {
        0 => return None,
        10 => "HDG".to_string(),
        11 => "TRACK".to_string(),
        20 => "NAV".to_string(),
        30 => "LOC*".to_string(),
        31 => "LOC".to_string(),
        32 => "LAND".to_string(),
        33 => "FLARE".to_string(),
        34 => "ROLLOUT".to_string(),
        40 => "RWY".to_string(),
        41 => "RWY TRK".to_string(),
        50 => "GA TRK".to_string(),
        other => format!("#{other}"),
    })
}

/// FBW A32NX FMA vertical mode → PFD-Label (FBW-Doku, a320-simvars.md,
/// `A32NX_FMA_VERTICAL_MODE`; A380X: dasselbe Enum in dessen `autopilot.ts`). Gleiche "#{n}"-Fallback-Semantik wie lateral.
///
/// 22.12.2026 korrigiert: die alte Tabelle passte ab 11 nicht zur Doku. Echte
/// Fluege bestaetigen die Doku: 12 stieg im Mittel mit +1238 ft/min, 13 sank
/// mit -1964, 30/31 standen nur bei eingefangenem LOC, 32/33/34 bei 229/44/24
/// ft ueber Grund.
fn fbw_fma_vertical_label(n: i32) -> Option<String> {
    Some(match n {
        0 => return None,
        10 => "ALT".to_string(),
        11 => "ALT*".to_string(),
        12 => "OP CLB".to_string(),
        13 => "OP DES".to_string(),
        14 => "VS".to_string(),
        15 => "FPA".to_string(),
        20 => "ALT CST".to_string(),
        21 => "ALT CST*".to_string(),
        22 => "CLB".to_string(),
        23 => "DES".to_string(),
        24 => "FINAL".to_string(),
        30 => "G/S*".to_string(),
        31 => "G/S".to_string(),
        32 => "LAND".to_string(),
        33 => "FLARE".to_string(),
        34 => "ROLLOUT".to_string(),
        40 => "SRS".to_string(),
        41 => "SRS GA".to_string(),
        50 => "TCAS".to_string(),
        other => format!("#{other}"),
    })
}

/// Erstes Label, dessen Lampe leuchtet — MCP-Tasten → FMA-Spalte.
fn erste_lampe(lampen: &[(f64, &str)]) -> Option<String> {
    lampen.iter().find(|(v, _)| *v != 0.0).map(|(_, l)| l.to_string())
}

/// v0.17.x (#Premium, Aircraft-Scan): Contrail Falcon 50 EFIS-86C
/// FMA-Slot-Enums → Modus-Label. Werte hex-verifiziert aus
/// EADIConstants/Types.js. Unbekannte Werte (Enum-Lücken 6/8 vertikal,
/// noch nicht am Live-Flug beobachtet) fliessen als "#n" — Label-
/// Bestaetigung am ersten D-BETI-Flug (kein Raten). 0=NONE → None.
fn contrail_fma_lateral_label(n: i32) -> Option<String> {
    Some(match n {
        0 => return None,
        1 => "GA".to_string(),
        2 => "ROLL".to_string(),
        3 => "LOC".to_string(),
        4 => "HDG".to_string(),
        5 => "VOR".to_string(),
        6 => "FMS".to_string(),
        other => format!("#{other}"),
    })
}

fn contrail_fma_vertical_label(n: i32) -> Option<String> {
    Some(match n {
        0 => return None,
        1 => "GA".to_string(),
        2 => "ALT".to_string(),
        3 => "ALT SEL".to_string(),
        4 => "VS".to_string(),
        5 => "DES".to_string(),
        7 => "IAS".to_string(),
        9 => "GS".to_string(),
        10 => "PITCH".to_string(),
        11 => "VNAV".to_string(),
        other => format!("#{other}"),
    })
}

/// Kombiniert Active- + Armed-Slot zu einem FMA-Label: „HDG" bzw.
/// „HDG (arm LOC)" wenn ein Modus armed ist. (Bis 21.09.2026 „HDG (→LOC)":
/// Die Zeile landet im Aktivitaetsprotokoll in B612 Mono, der „→" fehlt.) `lateral` waehlt die
/// Decode-Tabelle. Beide Slots kommen als f64-Number-LVar.
fn contrail_fma_combined(active: f64, armed: f64, lateral: bool) -> Option<String> {
    let decode = |v: f64| {
        if lateral {
            contrail_fma_lateral_label(v.round() as i32)
        } else {
            contrail_fma_vertical_label(v.round() as i32)
        }
    };
    match (decode(active), decode(armed)) {
        (Some(a), Some(arm)) => Some(format!("{a} (arm {arm})")),
        (Some(a), None) => Some(a),
        (None, Some(arm)) => Some(format!("(arm {arm})")),
        (None, None) => None,
    }
}

/// FBW `A32NX_AUTOTHRUST_MODE` → FMA-Thrust-Label (FBW-Doku).
fn fbw_fma_thrust_label(n: i32) -> Option<String> {
    Some(match n {
        0 => return None,
        1 => "MAN TOGA".to_string(),
        2 => "MAN GA SOFT".to_string(),
        3 => "MAN FLX".to_string(),
        4 => "MAN DTO".to_string(),
        5 => "MAN MCT".to_string(),
        6 => "MAN THR".to_string(),
        7 => "SPEED".to_string(),
        8 => "MACH".to_string(),
        9 => "THR MCT".to_string(),
        10 => "THR CLB".to_string(),
        11 => "THR LVR".to_string(),
        12 => "THR IDLE".to_string(),
        13 => "A.FLOOR".to_string(),
        14 => "TOGA LK".to_string(),
        other => format!("#{other}"),
    })
}

/// A346 (ToLiss) `L:TLS_FLIGHT_PHASE` → Airbus-FWC-Phasenname.
///
/// Das klassische Airbus-FWC-Enum mit zehn Phasen. Jede Zeile ist an EINEM
/// vollstaendigen echten Flug verifiziert (DLH367, ToLiss A346, KCLT->EDDM,
/// 2026-07-13) — die Telemetrie zum Zeitpunkt des Wechsels steht daneben:
///
///   1  ELEC PWR                  am Gate, 0 kt
///   2  FIRST ENG STARTED         Triebwerksstart
///   3  FIRST ENG TO T/O POWER    16 kt, Schub gesetzt
///   4  80 KT (T/O)               83 kt am Boden
///   5  LIFT OFF                  34 ft AGL, gerade abgehoben
///   6  1500 FT                   1617 ft AGL, +2344 fpm
///   7  800 FT                    802 ft AGL, -835 fpm (Anflug)
///   8  TOUCHDOWN                 18 ft AGL, 129 kt, am Boden
///   9  80 KT (ROLLOUT)           79 kt am Boden
///  10  5 MIN AFTER               0 kt, acht Minuten nach dem Aufsetzen
///
/// Die 80-kt-Schwelle kommt zweimal vor (Start und Rollout) — Airbus
/// unterscheidet sie ueber den Kontext, wir haengen ihn an, damit im Log kein
/// Raetselraten entsteht.
///
/// Ein unbekannter Wert bleibt roh ("#{n}") statt geraten zu werden: sollte
/// ToLiss die Nummerierung je erweitern, faellt das im Log auf, statt still
/// falsch beschriftet zu werden.
fn a346_fwc_phase_label(n: i32) -> Option<String> {
    Some(match n {
        0 => return None,
        1 => "ELEC PWR".to_string(),
        2 => "FIRST ENG STARTED".to_string(),
        3 => "FIRST ENG TO T/O POWER".to_string(),
        4 => "80 KT (T/O)".to_string(),
        5 => "LIFT OFF".to_string(),
        6 => "1500 FT".to_string(),
        7 => "800 FT".to_string(),
        8 => "TOUCHDOWN".to_string(),
        9 => "80 KT (ROLLOUT)".to_string(),
        10 => "5 MIN AFTER".to_string(),
        other => format!("#{other}"),
    })
}

/// Synaptic A220 lateral FMA-Äquivalent aus den `L:A22X FG *`-Booleans
/// (kein Enum wie bei FBW/INI — jeder Modus ist ein eigenes Bool).
/// Priorität wie bei realen FMAs: APPR (LOC/APPR-Capture) vor LNAV vor
/// HDG. Reine Doku-Ableitung, noch kein Live-Flug — Priorität ggf.
/// anzupassen, sobald echte Kombinationen beobachtet wurden.
fn synaptic_a220_fma_lateral(lnav: f64, heading: f64, approach: f64) -> Option<String> {
    if approach != 0.0 {
        Some("APPR".to_string())
    } else if lnav != 0.0 {
        Some("LNAV".to_string())
    } else if heading != 0.0 {
        Some("HDG".to_string())
    } else {
        None
    }
}

/// Synaptic A220 vertical FMA-Äquivalent. Priorität: ALT (captured) vor
/// VNAV vor Flight-Level-Change vor VS vor FPA — analog zu gängigen
/// Airbus/Boeing-FMA-Konventionen, noch nicht am echten Flieger
/// verifiziert.
fn synaptic_a220_fma_vertical(
    altitude: f64,
    vnav: f64,
    vs: f64,
    fpa: f64,
    flight_level: f64,
) -> Option<String> {
    if altitude != 0.0 {
        Some("ALT".to_string())
    } else if vnav != 0.0 {
        Some("VNAV".to_string())
    } else if flight_level != 0.0 {
        Some("FLC".to_string())
    } else if vs != 0.0 {
        Some("VS".to_string())
    } else if fpa != 0.0 {
        Some("FPA".to_string())
    } else {
        None
    }
}

/// F7: Strom am COM1. Fenix: das RMP zeigt ohne Strom 0 oder -1, mit Strom
/// eine Frequenz. Sonst `CIRCUIT NAVCOM1 ON`; fehlt es, unbekannt.
fn com_strom(is_fenix: bool, rmp1_khz: Option<f64>, navcom1: Option<f64>) -> Option<bool> {
    if is_fenix {
        if let Some(khz) = rmp1_khz {
            return Some(khz > 0.0);
        }
    }
    navcom1.map(|v| v >= 0.5)
}

/// Fenix-RMP-Wert (kHz) als MHz; nur beim Fenix, nur im Flugfunkband.
fn fenix_rmp(is_fenix: bool, khz: Option<f64>) -> Option<f32> {
    let mhz = khz.filter(|_| is_fenix)? / 1000.0;
    (118.0..137.0).contains(&mhz).then_some(mhz as f32)
}

/// Welcher COM sendet: genau einer mit `COM TRANSMIT` an. Beide oder keiner
/// (oder unbekannt) ergibt `None`, damit das Funkfeld nichts behauptet.
fn com_sendet(com1: Option<f64>, com2: Option<f64>) -> Option<u8> {
    match (com1.map(|v| v > 0.5), com2.map(|v| v > 0.5)) {
        (Some(true), Some(false)) | (Some(true), None) => Some(1),
        (Some(false), Some(true)) | (None, Some(true)) => Some(2),
        _ => None,
    }
}

#[cfg(test)]
fn telemetry_to_snapshot(t: Telemetry, simulator: Simulator) -> SimSnapshot {
    telemetry_to_snapshot_mit_pfad(t, simulator, None)
}

fn telemetry_to_snapshot_mit_pfad(
    t: Telemetry,
    simulator: Simulator,
    cfg_pfad: Option<&str>,
) -> SimSnapshot {
    telemetry_to_snapshot_gesperrt(t, simulator, cfg_pfad, &mut StandardAnschnallSperre::offen())
}

fn telemetry_to_snapshot_gesperrt(
    t: Telemetry,
    simulator: Simulator,
    cfg_pfad: Option<&str>,
    anschnall_sperre: &mut StandardAnschnallSperre,
) -> SimSnapshot {
    let profile = AircraftProfile::detect_mit_pfad(&t.title, &t.atc_model, cfg_pfad);
    let is_fenix = profile.is_fenix();
    let is_fbw = matches!(profile, AircraftProfile::FbwA32nx);
    // v0.16.4: A346-Komfort-LVars (Signs, Anti-Ice, BAT, Autobrake,
    // Gear-Lever, A/THR) sind ausschliesslich unter diesem Gate
    // gemappt — Nicht-A346-Aircraft bleiben byte-fuer-byte auf dem
    // Status quo (siehe a346_full_profile_does_not_affect_other_
    // profiles-Test).
    let is_a346 = matches!(profile, AircraftProfile::AerosoftA346);
    let is_a350 = matches!(profile, AircraftProfile::IniA350);
    // v0.16.10 (#Premium): zusaetzliche Profile-Gates. Die INI_-LVars
    // teilen sich A350 und A340 (gleiche Namen laut Inventar), daher
    // das kombinierte `is_ini`-Gate fuer Gruppe C.
    let is_a340 = matches!(profile, AircraftProfile::IniA340);
    let is_md11 = matches!(profile, AircraftProfile::TfdiMd11);
    // v0.16.11: iFly 737 MAX 8 — `L:VC_*_VAL`-Annunciator-LVars
    // (WASM-strings + HubHop), strikt profile-gegated wie alle
    // Premium-Gruppen.
    let is_ifly = matches!(profile, AircraftProfile::IflyMax8);
    // v0.16.14: FSLabs A321 (ceo + neo) — HubHop-Output-Presets,
    // strikt profile-gegated. Master Caution/Warning, Reverser- und
    // Engine-LVars sind fuer FSL extern, nicht katalogisiert —
    // bleiben ehrlich None bzw. auf den Standard-SimVars + Kaskaden
    // (EX1/N1-Fallbacks greifen addon-agnostisch).
    let is_fsl = matches!(profile, AircraftProfile::FsLabsA321);
    // v0.17.x (#Premium, Aircraft-Scan): Contrail Falcon 50 — EFIS-86C
    // FMA-Slots (L:EFIS_C86C_FMA_SLOT_*), strikt profile-gegated. Der
    // Auto-File-Fix laeuft addon-agnostisch ueber die Phase-FSM
    // (Stillstands-Fallback), NICHT hier.
    let is_contrail_fa50 = matches!(profile, AircraftProfile::ContrailFa50);
    // Synaptic A220 — `L:A22X_*`-Zusatzschicht, strikt profile-gegated wie
    // alle Premium-Gruppen. Standard-SimVars (Triebwerk/Fahrwerk) bleiben
    // unangetastet. KORREKTUR 31.07.2026: die Annahme "Klappen bleiben
    // unangetastet, laut Vendor-Doku nativ" war falsch — Feldbefund
    // Thomas K.: reale Klappenhebel-Stufe 5 (voll), aufgezeichnet als
    // 40 % über die generische `FLAPS HANDLE PERCENT`-SimVar. Siehe
    // `L:A22X Flap Lever`-Override weiter unten.
    let is_synaptic_a220 = matches!(profile, AircraftProfile::SynapticA220);
    // Audit 26.09.2026: MSFS-2024-Profile, die erst ueber den aircraft.cfg-
    // Pfad bzw. neue Titel-Muster erkannt werden (siehe
    // `AircraftProfile::detect_mit_pfad`).
    let is_a380 = matches!(profile, AircraftProfile::IniA380);
    // iniBuilds A330 (MSFS 2024), Belegung gemessen 26.09.2026 — siehe
    // `AircraftProfile::IniA330`.
    let is_a330 = matches!(profile, AircraftProfile::IniA330);
    let is_pmdg737 = matches!(profile, AircraftProfile::Pmdg737);
    let is_pmdg777 = matches!(profile, AircraftProfile::Pmdg777);
    // Der FBW A380X teilt das Profil mit dem A32NX, aber nicht jede
    // Wertetabelle (Autobrake). A32NX-/Headwind-Titel enthalten nie "a380".
    // Runde 3: Liveries ohne Marker ("FBW Emirates (circa 2008) A6-EDA",
    // ICAO A388) kommen ueber ICAO A388 oder den Paketpfad dazu — sonst
    // bekaemen sie die A32NX-Autobrake-Tabelle. Der Pfad zaehlt nur, wenn
    // die ICAO nicht ausdruecklich etwas anderes meldet (Rest-Pfad vom
    // vorigen Flugzeug unter einem A32NX-Titel).
    let fbw_modell = sim_core::clean_atc_model(&t.atc_model);
    let is_fbw_a380x = is_fbw
        && (t.title.to_lowercase().contains("a380")
            || fbw_modell.as_deref() == Some("A388")
            || (cfg_pfad.is_some_and(sim_core::ist_fbw_a380_pfad)
                && fbw_modell.as_deref().is_none_or(|m| m == "A388")));
    // Runde 3: FSS E-Jets (`L:FSS_EXX_*`, siehe TELEMETRY_FIELDS).
    let is_fss = matches!(profile, AircraftProfile::FssEjet);
    // BlueBird 757 (`L:B757_*`, Hersteller-Liste, siehe TELEMETRY_FIELDS).
    let is_bbs757 = matches!(profile, AircraftProfile::BlueBird757);
    // Headwind A339 (FBW-Fork): Titel-Marker oder ICAO A339 — beides landet
    // auf `FbwA32nx` (siehe `AircraftProfile::detect`).
    let is_headwind_a339 = is_fbw
        && (t.title.to_lowercase().contains("headwind")
            || sim_core::clean_atc_model(&t.atc_model).as_deref() == Some("A339")
            // 17.10.2026: Liveries ohne Marker, ICAO A330 — am Ordner.
            || cfg_pfad.is_some_and(|p| p.to_lowercase().contains("headwind")));
    // Genau der am 28.09.2026 vermessene FBW A320neo (A32NX) — NICHT der
    // A380X und NICHT die Headwind-A339 (gleiches Profil, andere Codebasis,
    // nicht gemessen: kein Beleg, kein Override).
    let fbw_a32nx_gemessen = is_fbw && !is_fbw_a380x && !is_headwind_a339;
    let is_default_profile = matches!(profile, AircraftProfile::Default);
    // HDG/NAV bei iniBuilds: die Standard-SimVars gehen nicht mit. A350 aus
    // `L:INI_ROLL_MODE` (1 NAV, 2 HDG, 11 TRK — im Flug gemessen von
    // msfs-blind-assist, A350ButtonStates.cs), A330 und A320neo/A321LR aus
    // `L:INI_FCU_HDG_DASHED` wie am A380 gemessen. Eine tote LVar (0) hiesse
    // dort „HDG“ → erst gueltig, wenn sie einmal ungleich 0 war.
    let modell_a32x = matches!(
        sim_core::clean_atc_model(&t.atc_model).as_deref(),
        Some("A319" | "A19N" | "A320" | "A20N" | "A321" | "A21N")
    );
    let ini_hdg_nav_lebt = {
        let roh = if is_a350 {
            t.ini_roll_mode
        } else if is_a330 || (is_default_profile && modell_a32x) {
            t.ini_fcu_hdg_dashed
        } else {
            0.0
        };
        anschnall_sperre.ab_einmal_an(RIEGEL_INI_HDG_NAV, Some(roh != 0.0)).is_some()
    };
    let ini_ap_an = t.a350_ap1_on as i32 != 0 || t.a350_ap2_on as i32 != 0;
    // Microsoft/iniBuilds A320neo V2 und A321LR laufen als `Default`; die
    // `INI_`-LVars gibt es nur bei iniBuilds.
    let is_ini_a32x = is_default_profile && modell_a32x && ini_hdg_nav_lebt;
    // iniBuilds A300: Enteisung heisst wie am A330 (HubHop, Output-Lampen); alles
    // andere kommt aus `profile/msfs.json`, das Format kennt keine Enteisung.
    let is_ini_a300 = is_default_profile && t.title.to_lowercase().contains("a300");
    // Microsoft ATR: Modi/Schilder kommen aus `profile/msfs.json`; Warnlampen
    // kennt das Paketformat nicht, darum hier.
    let is_ms_atr = is_default_profile && {
        let titel = t.title.to_lowercase();
        titel.contains("atr 72-600") || titel.contains("atr 42-600")
    };
    // Runde 2 (Paketanalyse): welche Muster die Standard-SimVars
    // `CABIN SEATBELTS ALERT SWITCH` / `TRANSPONDER STATE:1` wirklich
    // bedienen. Nur dort dienen sie als Rueckfall.
    // Muster mit Profil, aber ohne eigene Quelle fuer Warnlampen, Rauchverbot
    // und Schubautomatik: dieselben Standard-SimVars wie ohne Profil, auch hier
    // erst ab einmal AN. Der iniBuilds A340 hat eigene Warnlampen (`INI_MASTER_*`,
    // in sechs Fluegen an und aus gesehen) und braucht hier nur die anderen beiden.
    let standard_lampen = is_default_profile
        || matches!(profile, AircraftProfile::FsrPhenom300e)
        || is_headwind_a339
        || is_a340;
    let standard_seatbelts_bedient = is_default_profile || is_fbw_a380x || is_headwind_a339;
    // FSS E-Jets: keine Transponder-LVar, `fss.wasm` enthaelt den String
    // `TRANSPONDER STATE` → Standard-Rueckfall erlaubt.
    // 26.09.2026 gemessen: iniBuilds A380 (STBY=1, AUTO am Boden=5) und
    // Synaptic A220 (STBY=1, ALT OFF=3, ALT ON/TA/TA-RA=4) bedienen
    // `TRANSPONDER STATE:1`. Den TCAS-Modus liefert die SimVar nicht — beim
    // A220 gibt es deshalb kein Label ueber ALT hinaus (kein erfundenes
    // TA/TA-RA); den A380-TCAS-Modus kann gemessen gar nichts lesen.
    // A330 gemessen: STBY=1, AUTO am Boden=5, ON=4 — Rueckfall, wenn die
    // Wahlschalter-LVars kein Label ergeben.
    let standard_transponder_bedient =
        is_default_profile
            || is_fbw_a380x
            || is_fss
            || is_a380
            || is_synaptic_a220
            || is_a330
            // 22.12.2026 aus den Fluegen: der Standard geht mit (Boden 1/5,
            // Luft 4), bisher blieb das Feld dort leer.
            || is_headwind_a339
            || is_a340
            || matches!(profile, AircraftProfile::FsrPhenom300e);
    // FSL-LED-Schwelle: die `_Brt_Lt`-LVars tragen LED-HELLIGKEIT,
    // kein 0/1-Flag — HubHop-Button-Presets pruefen ">50", wir werten
    // konservativer > 10 als "leuchtet" (faengt gedimmte Cockpits;
    // Live-Verifikation beim ersten FSL-Flug).
    //
    // BEWUSST KEINE Dual-Skala-Heuristik wie beim A220-Klappenhebel
    // (QS v1.6.1): ein Zwischenstand dieses Releases deutete Werte
    // unter 1.001 als 0-1-Skala — damit haette ein Rest-Glimmen von
    // 0.6-1.0 auf der 0-100-Skala den AP faelschlich als AN gemeldet.
    // Die 0-100-Annahme ist durch funktionierende HubHop-Presets
    // gestuetzt; im VPS-Korpus gibt es bisher KEINEN FSLabs-Flug zum
    // Gegenmessen (die A321-Fluege sind Fenix). Sollte der erste
    // FSL-Flug AP dauerhaft AUS zeigen, ist DIESE Schwelle der erste
    // Verdaechtige.
    let fsl_led_lit = |roh: f64| -> bool { roh > 10.0 };
    let is_ini = is_a350 || is_a340;
    // iFly: beim Lampentest leuchten alle MCP-Tasten. LVL CHG und V/S
    // schliessen sich im Betrieb aus — beide zugleich heisst Lampentest,
    // dann gilt keine Taste als Modus.
    let ifly_lampentest = t.ifly_lvl_chg_lampe != 0.0 && t.ifly_vs_lampe != 0.0;
    // v0.7.17 (F-001): Fenix-A32x extension LVARs are now ALWAYS applied
    // when the profile is Fenix — the v0.7.16 opt-in flag is removed
    // after a positive testing phase. The branch below is kept under
    // the same `fenix_beta` name to avoid touching every downstream
    // site; semantically it's now just "is a Fenix profile".
    let fenix_beta = is_fenix;

    // v0.13.13: FSR Phenom 300E nutzt den Engine-Knob-LVar statt
    // `GENERAL ENG COMBUSTION:N`. Hintergrund: der Standard-SimVar liefert
    // beim FSR-Phenom in Cold&Dark > 0 obwohl Engines aus — Auto-Start
    // scheiterte mit "Triebwerke sind an" (Pilot-Befund Michael 26.05.2026).
    // Knob-Werte: 0 = STOP, 1 = RUN, 2 = START. Beides >0 = Engine commanded
    // on. Real airborne Phase laeuft sowieso ueber knob=1 (RUN), also
    // konsistent mit dem GENERAL ENG COMBUSTION-Verhalten ueber den
    // ganzen Flug — nur Cold&Dark wird korrekt.
    let is_fsr_phenom = matches!(profile, AircraftProfile::FsrPhenom300e);
    // v0.16.20: FSLabs FAELSCHT `GENERAL ENG COMBUSTION` → der Standard-
    // Pfad las am Gate (Triebwerke aus) konstant 2 (Peters Log, 0.16.18).
    // Die echten Engine-Master-Schalter sind die wahre On/Off-Quelle.
    // Skript-Schwellen: `20 >=` = ON, `10 <=` = OFF → Stellung, kein 0/1;
    // Mitte (>= 15) trennt sauber. Master AUS = Shutdown = das echte
    // Ankunftssignal, das die Auto-End-FSM braucht.
    const FSL_MSTR_ON: f64 = 15.0;
    let engines_running = if is_fsl {
        (if t.fsl_eng1_mstr_switch >= FSL_MSTR_ON {
            1u8
        } else {
            0
        }) + (if t.fsl_eng2_mstr_switch >= FSL_MSTR_ON {
            1u8
        } else {
            0
        })
    } else if is_fsr_phenom {
        (if t.fsr_phenom_eng1_knob > 0.5 { 1u8 } else { 0 })
            + (if t.fsr_phenom_eng2_knob > 0.5 { 1u8 } else { 0 })
    } else {
        // 2026-06-10: per Engine plain Combustion ODER die EX1-Variante.
        // Die Aerosoft A346 (ToLiss-Port) treibt laut WASM-Strings-
        // Analyse NUR `GENERAL ENG COMBUSTION EX1:N` — die plain SimVar
        // bleibt 0 (Root Cause des v0.13.17-Befunds). EX1 liest auf
        // Addons, die sie nicht treiben, schlicht false → das ODER ist
        // addon-agnostisch sicher, kein Profile-Gate noetig.
        let combustion = ((t.eng1_firing || t.eng1_combustion_ex1) as u8)
            + ((t.eng2_firing || t.eng2_combustion_ex1) as u8)
            + ((t.eng3_firing || t.eng3_combustion_ex1) as u8)
            + ((t.eng4_firing || t.eng4_combustion_ex1) as u8);
        if combustion > 0 {
            combustion
        } else {
            // v0.13.17: `GENERAL ENG COMBUSTION` ist bei manchen Addons
            // (iniBuilds/Aerosoft A340-600, MSFS 2024) konstant 0 obwohl
            // die Triebwerke laufen → Phase-FSM blieb in Pushback haengen
            // (Live IRM1140/IBE778). Root Cause fuer die Aerosoft A346
            // ist inzwischen bestaetigt (EX1-Variante, siehe oben) und
            // nativ abgedeckt; der N1-Fallback bleibt als letzte Stufe
            // fuer Addons, die WEDER plain NOCH EX1 treiben (z. B. die
            // PC-12 mit eigener Triebwerkssimulation). Greift NUR wenn
            // COMBUSTION (incl. EX1) komplett 0 ist → kein Regress fuer
            // Flieger, deren COMBUSTION-Flag funktioniert.
            //
            // 16.09.2026: N1 wird so gelesen, wie SimConnect ihn liefert —
            // in Prozent (siehe TELEMETRY_FIELDS). Die fruehere Regel
            // "Werte <= 1,5 sind ein 0-1-Anteil, mal 100" hatte in der
            // SDK-Doku keine Grundlage und machte aus Windmuehlen-Drehung
            // "laeuft": PC-12 am Stand, Triebwerk aus, Kraftstofffluss 0,
            // N1 0,1-0,4 % je nach Wind → 10-42 % → engines_running=1,
            // BlocksOn wurde nie Arrived, kein Auto-File (Thorben, drei
            // Fluege; Pilot 23 mit derselben PC-12 bei 3-6 kt Wind lief
            // durch). Leerlauf-N1 liegt um 20 % und mehr, 15 % trennt.
            const N1_RUNNING_PCT: f64 = 15.0;
            [t.n1_pct_1, t.n1_pct_2, t.n1_pct_3, t.n1_pct_4]
                .iter()
                .filter(|&&pct| pct > N1_RUNNING_PCT)
                .count() as u8
        }
    };

    // Fuel pick order: FBW LVar (already in kg) > EX1 SimVar (SU2+,
    // works for modern fuel system) > legacy WEIGHT SimVar.
    let fuel_total_kg = if is_fbw && t.fbw_total_fuel_kg > 0.0 {
        t.fbw_total_fuel_kg as f32
    } else if t.fuel_total_lb_ex1 > 0.0 {
        (t.fuel_total_lb_ex1 * KG_PER_LB) as f32
    } else {
        (t.fuel_total_lb_legacy * KG_PER_LB) as f32
    };

    // Gross weight: TOTAL WEIGHT is documented as authoritative.
    let total_weight_kg = if t.total_weight_lb > 0.0 {
        Some((t.total_weight_lb * KG_PER_LB) as f32)
    } else {
        None
    };

    // ZFW = Zero Fuel Weight = gross weight minus current fuel.
    // Matches the value Airbus EFBs / FMCs display under "ZFW".
    // Only meaningful when both inputs are positive — otherwise the
    // arithmetic produces nonsense (e.g. GW=0 - fuel=4700 → -4700).
    let zfw_kg = match total_weight_kg {
        Some(gw) if gw > 0.0 && fuel_total_kg >= 0.0 && gw > fuel_total_kg => {
            Some(gw - fuel_total_kg)
        }
        _ => None,
    };

    // OEW (operating empty weight). Reject implausibly small values —
    // the Asobo A320neo default reports ~1422 kg which is clearly bogus
    // (real OEW is ~42 t). Smallest realistic transport-cat empty
    // weight is a King Air at ~3.5 t / 7700 lb, so we'd ideally clamp
    // there, but a fixed floor would also reject real GA addons (a
    // Cessna 172's true OEW is under 1 t), so we can't tell "bogus
    // default for THIS airframe" from "legit tiny aircraft" without
    // per-type reference data we don't have. What we CAN reject without
    // any such data: an OEW at or above the aircraft's own current
    // gross weight, which is a hard physical impossibility (gross =
    // empty + fuel + payload, all >= 0) rather than a merely-unusual
    // number — e.g. a unit-mixup bug reporting OEW in the wrong scale.
    let empty_weight_kg: Option<f32> = {
        let kg = (t.empty_weight_lb * KG_PER_LB) as f32;
        let physically_possible = match total_weight_kg {
            Some(gw) => kg < gw,
            None => true,
        };
        if kg > 0.0 && physically_possible {
            Some(kg)
        } else {
            None
        }
    };

    // Payload = ZFW − OEW. No MSFS SimVar exposes payload directly
    // (Fenix and most addons leave `PAYLOAD WEIGHT` unwired) but the
    // arithmetic is exact: ZFW = OEW + Payload by definition. Skip
    // when either input is missing or the result would be negative
    // (= bogus OEW > ZFW combination).
    let payload_kg: Option<f32> = match (zfw_kg, empty_weight_kg) {
        (Some(z), Some(o)) if z > o => Some(z - o),
        _ => None,
    };

    // Total fuel flow across all running engines, kg/h. Sum the
    // per-engine PPH SimVars and convert.
    //
    // 2026-06-10: Kaskade statt Single-Source. Die Aerosoft A346
    // (ToLiss-Port) treibt laut WASM-Strings-Analyse NUR die Variante
    // `TURB ENG CORRECTED FF:N` — `ENG FUEL FLOW PPH` bleibt 0 (Root
    // Cause der toten Fuel-Flow-Anzeige, wegen der v0.13.18 die FOB-
    // Ableitung einfuehrte). Reihenfolge: PPH-Summe > 0 gewinnt (kein
    // Regress), sonst CORRECTED-FF-Summe (gleiche pounds-per-hour-
    // Einheit, gleiche Konversion), sonst None — dann greift weiterhin
    // die v0.13.18-FOB-Ableitung im Position-Streamer als letzte Stufe.
    // Addon-agnostisch: Aircraft ohne CORRECTED FF lesen dort 0.
    let total_ff_pph = t.eng1_ff_pph + t.eng2_ff_pph + t.eng3_ff_pph + t.eng4_ff_pph;
    let total_ff_corrected_pph = t.eng1_ff_corrected_pph
        + t.eng2_ff_corrected_pph
        + t.eng3_ff_corrected_pph
        + t.eng4_ff_corrected_pph;
    let fuel_flow_kg_per_h = if total_ff_pph > 0.0 {
        Some((total_ff_pph * KG_PER_LB) as f32)
    } else if total_ff_corrected_pph > 0.0 {
        Some((total_ff_corrected_pph * KG_PER_LB) as f32)
    } else {
        None
    };

    // Transponder code: FBW writes a plain decimal LVar (e.g.
    // L:A32NX_TRANSPONDER_CODE = 2523 means squawk 2523), the
    // standard SimVar is BCD-encoded (0x1234 = squawk 1234).
    //
    // Fenix: Die Ausblendung aus v0.7.17 (B-002, damals blieb der SimVar
    // auf 2000) ist aufgehoben. Messung am Fenix A319 (MSFS 2024,
    // 09.12.2026): `TRANSPONDER CODE:1` folgt dem ATC-Panel (Cockpit 2345
    // -> 0x2345) und `XPNDR_SET` aus der VATSIM-Seite kommt im Cockpit an
    // (4521, Fenix-LVar `N_FREQ_XPDR_SELECTED` zieht nach). Ohne Anzeige
    // sah der Pilot seinen gesetzten Squawk nie.
    let transponder_code = if is_fbw && t.fbw_xpdr > 0.0 {
        Some(t.fbw_xpdr.round().clamp(0.0, 7777.0) as u16)
    } else if t.transponder_bcd > 0.0 {
        let raw = t.transponder_bcd.round() as u32;
        let d1 = (raw >> 12) & 0xF;
        let d2 = (raw >> 8) & 0xF;
        let d3 = (raw >> 4) & 0xF;
        let d4 = raw & 0xF;
        Some((d1 * 1000 + d2 * 100 + d3 * 10 + d4) as u16)
    } else {
        None
    };

    // Autopilot:
    //   * FBW: dedicated LVars (live mode state).
    //   * Fenix: the `L:S_FCU_*` button-state LVars from the AAO
    //     script. We treat AP1 OR AP2 active as "Master engaged".
    //     Heading / altitude / NAV button-state isn't directly the
    //     same as "mode is armed", but it's a closer signal than
    //     the I_FCU_* lamp LVars from the legacy session (those
    //     flickered with unrelated cockpit switches).
    //   * Aerosoft A346 (ToLiss port): `L:AB_AP_*_LIGHT_ON` annunciator
    //     LVars — per WASM strings analysis (2026-06-10) the ONLY AP
    //     state source on that aircraft, the standard SimVars stay dead.
    //   * Default + others: standard MSFS SimVars.
    let md11_nav = is_md11 && t.md11_ap_state > 0.5 && md11_striche(t.md11_afs_hdg);
    let (ap_master, ap_hdg, ap_alt, ap_nav, ap_appr) = if is_fbw {
        let fma_lat = t.fbw_fma_lateral.round() as i32;
        let fma_vert = t.fbw_fma_vertical.round() as i32;
        // Enum belegt fuer alle drei: A32NX (Doku + Fluege), A380X (gleiches
        // `autopilot.ts`), Headwind A339 (10 Fluege: 12 steigt mit +1002 ft/min,
        // 13 sinkt mit -2077, 32/33 bei 233/46 ft ueber Grund).
        let fbw_ap = t.fbw_ap_active != 0.0
            || t.fbw_ap1_active != 0.0
            || t.fbw_ap2_active != 0.0
            || t.ap_master;
        let fma_lebt = fbw_ap && (fma_lat != 0 || fma_vert != 0);
        (
            // v0.16.10 (#Premium): AP1/AP2 einzeln (FBW-Doku
            // `A32NX_AUTOPILOT_{1,2}_ACTIVE`) ODER der kombinierte
            // Active-LVar ODER der Standard-SimVar — jede Quelle
            // genuegt, keine Regression gegen den bisherigen Pfad.
            fbw_ap,
            // v0.16.10 QS (M4) Defense-in-Depth: Sub-Modes ebenfalls
            // ODER Standard-SimVar. Faengt einen marker-losen Nicht-
            // FBW-A339, der per ICAO-Fallback hier landet: dessen
            // A32NX_-LVars sind tot (0.0) — ohne das ODER waeren
            // HDG/ALT/NAV/APPR permanent false, obwohl die Standard-
            // SimVars die echten Modes liefern. Auf echten FBW kostet
            // das nichts (deren Standard-SimVars sind konsistent oder
            // tot-false — false veraendert ein ODER nie).
            //
            // 22.12.2026: die `A32NX_AUTOPILOT_*_MODE`-LVars blieben in echten
            // Fluegen fuer ALT/NAV/APPR immer 0, die FMA-Enums daneben lebten
            // (NAV, LOC, LAND, ALT, …). Darum zusaetzlich aus der FMA, nur mit
            // eingerastetem AP (die FMA zeigt Modi auch bei reinem FD).
            // Lebt die FMA, gilt nur sie: HDG stand sonst in 74 % der
            // Reisezeit auf an, waehrend die FMA NAV zeigte.
            if fma_lebt { matches!(fma_lat, 10 | 11) } else { t.fbw_ap_hdg != 0.0 || t.ap_heading },
            if fma_lebt { matches!(fma_vert, 10 | 11 | 20 | 21) } else { t.fbw_ap_alt != 0.0 || t.ap_altitude },
            if fma_lebt { fma_lat == 20 } else { t.fbw_ap_nav != 0.0 || t.ap_nav },
            if fma_lebt {
                matches!(fma_lat, 30..=34) || matches!(fma_vert, 30..=34)
            } else {
                t.fbw_ap_appr != 0.0 || t.ap_approach
            },
        )
    } else if is_md11 {
        // TFDi MD-11 (v0.16.10 #Premium, TFDi-Doku): `L:MD11_AP_STATE`
        // ist dokumentiert 0=Off, 1=AP1, 2=AP2, 3=both → jeder Wert
        // > 0 heisst Master engaged. Standard-SimVar gewinnt per ODER,
        // falls das Addon ihn doch treibt. HDG/ALT/APPR bleiben
        // konservativ auf den Standard-SimVars; NAV aus dem HDG-Fenster
        // (TFDi Systems Guide: leer, solange das FMS den Kurs fuehrt).
        (
            t.md11_ap_state > 0.5 || t.ap_master,
            t.ap_heading,
            t.ap_altitude,
            md11_nav || t.ap_nav,
            t.ap_approach,
        )
    } else if is_fenix {
        // v0.7.17 (B-008): `L:S_FCU_AP1` / `L:S_FCU_AP2` sind
        // **Button-Press-Pulse** — 0→1→0 bei jedem Klick — NICHT der
        // Engagement-State. Sie sind die ueberwaeltigende Mehrheit der
        // Zeit 0, auch wenn der A320-AP tatsaechlich aktiv ist. Wir
        // lasen sie als Master-Status und meldeten dadurch "AP off"
        // mitten im FL313-Cruise (Tester-Befund Thomas K CFG 2222).
        //
        // Fix: Standard `AUTOPILOT MASTER` SimVar wie fuer alle
        // anderen Modi (HDG/ALT/NAV) verwenden. Fenix's interner
        // FCU-State spiegelt sich gemaess SimConnect-Konventionen
        // im Standard-SimVar wider, solange das Aircraft korrekt
        // wired ist. Falls QS belegt dass auch der Standard bei
        // Fenix entkoppelt ist, brauchen wir Option C aus B-008
        // (Suppression via Option<bool>).
        //
        // Messung 29.09.2026 („Flugzeug vermessen", FenixA320 CFM WF,
        // Pilot 25, Reiseflug, Einreichung 2eef246e) widerlegt die Annahme
        // oben: die Standard-AP-SimVars gingen in KEINEM Schritt mit (auch
        // `AUTOPILOT MASTER` nicht) — darum „AP aus" in allen Fenix-Flug-
        // Logs (20 Tage: A319 0/12, A321 0/39 Fluege mit AP oberhalb FL200).
        // Die FCU-LAMPEN tragen den Zustand:
        //   * `L:I_FCU_AP1` 1/0/1 und `L:I_FCU_AP2` 0/1/0 (nur AP1 → nur
        //     AP2 → nur AP1); `L:I_FCU_AP2` 0/1/0/1 (ein AP → beide → ein
        //     AP → beide). Eine Lampe an = Master eingerastet.
        //   * `L:B_FCU_HEADING_DASHED` 1/0/1 (NAV → HDG → NAV) — wie beim
        //     A380 nur mit eingerastetem AP gedeutet.
        //   * `L:I_FCU_APPR` 0/1/0. Die fruehere Taste `L:S_FCU_APPR` ging
        //     nicht mit (Tastendruck) und faellt aus der Deutung.
        // Die „Flackern mit fremden Schaltern"-Sorge aus B-008 traf die
        // Lampen in der Messung nicht: keine AP-Lampe ging in den Schritten
        // HDG/NAV, ALT/V-S, A/THR, APPR oder Autobrake mit, die Ruhemessung
        // fand nur zwei unruhige Werte, und wiederholte Stellungen hatten
        // jeweils denselben Lampenwert (Treue-Pruefung).
        // ALT bleibt beim Standard: `L:B_FCU_VERTICALSPEED_DASHED` (1/0/1
        // ALT → V/S → ALT) heisst nur „nicht V/S“ — auch CLB/DES/OP CLB
        // zeigen das Fenster gestrichelt. Nicht belegt, nicht raten.
        // Fenix A319/A321: dieselbe FCU-Logik aus FenixSystem (ein
        // Programm fuer alle drei Muster, dieselben `*_FCU_*`-Namen wie die
        // uebrigen Fenix-Felder oben), darum familienweit — gemessen ist
        // nur der A320.
        let master = t.fnx_fcu_ap1_lampe >= 0.5 || t.fnx_fcu_ap2_lampe >= 0.5 || t.ap_master;
        let appr = t.fnx_fcu_appr_lampe >= 0.5 || t.ap_approach;
        (
            master,
            (master && t.fnx_fcu_hdg_dashed < 0.5) || t.ap_heading,
            t.ap_altitude,
            (master && !appr && t.fnx_fcu_hdg_dashed >= 0.5) || t.ap_nav,
            appr,
        )
    } else if is_a346 {
        // Aerosoft A346: AP1- oder AP2-Lampe an = Master engaged;
        // Approach-Mode aus APPR- oder LOC-Lampe (LOC = lateraler
        // Approach-Capture ohne Glideslope). Die Lampen-LVars sind
        // echte Annunciator-States (kein Button-Pulse wie Fenix
        // `S_FCU_*`). ALT bleibt auf der Standard-SimVar (lebt). Falls
        // der Standard doch mal wired ist, gewinnt er per ODER.
        //
        // 22.12.2026: HDG/NAV aus `L:TLS_FCU_HDG_MANAGED` (managed = NAV),
        // nur mit eingerastetem AP — wie Fenix/A380. In vier echten Fluegen
        // wechselte der Wert, die Standard-SimVars standen immer auf aus.
        let master = t.a346_ap1_light as i32 != 0 || t.a346_ap2_light as i32 != 0 || t.ap_master;
        let appr = t.a346_appr_light as i32 != 0 || t.a346_loc_light as i32 != 0 || t.ap_approach;
        let managed = t.a346_fcu_hdg_managed != 0.0;
        (
            master,
            (master && !appr && !managed) || t.ap_heading,
            t.ap_altitude,
            (master && !appr && managed) || t.ap_nav,
            appr,
        )
    } else if is_a350 {
        // iniBuilds A350 (v0.16.8): FCU-LED-LVars aus der HubHop-DB —
        // INI_ap1_on/INI_ap2_on sind die AP1/AP2-LEDs (engaged),
        // APPR/LOC analog zur A346-Semantik. Standard gewinnt per ODER.
        //
        // 22.12.2026: ALT nur aus der FCU-Lampe `L:INI_LEVEL_OFF_LIGHT`
        // (gemessen am A350-1000: ALT 1, V/S 0, ALT 1). Der Standard
        // `AUTOPILOT ALTITUDE LOCK` ist hier irrefuehrend: in 80 Fluegen
        // stand er bei 91 % des Horizontalflugs auf aus und war
        // ueberwiegend im Steigen und Sinken an.
        //
        // 23.12.2026: HDG/NAV aus `L:INI_ROLL_MODE`.
        let master = ini_ap_an || t.ap_master;
        let quer = t.ini_roll_mode.round() as i32;
        (
            master,
            (master && matches!(quer, 2 | 11)) || t.ap_heading,
            t.ini_level_off_lampe != 0.0,
            (master && quer == 1) || t.ap_nav,
            t.a350_appr_light as i32 != 0 || t.a350_loc_light as i32 != 0 || t.ap_approach,
        )
    } else if is_a380 {
        // iniBuilds A380, gemessen 28.09.2026 im Reiseflug (Thomas): dieselben
        // FCU-LEDs wie beim A350 gehen mit (`L:INI_ap1_on`/`ap2_on` 1/0/1,
        // APPR `L:INI_MCU_LAND_LIGHT` 0/1/0); die Standard-AP-SimVars
        // nicht — LiveMap zeigte bei 4/4 A380-Flügen „AP nie an“. NAV/HDG
        // aus `L:INI_FCU_HDG_DASHED` (1 = NAV, 0 = HDG), nur mit
        // eingerastetem AP. ALT: der Standard `AUTOPILOT ALTITUDE LOCK`
        // ging mit (1/0/1) und bleibt.
        let master = t.a350_ap1_on as i32 != 0 || t.a350_ap2_on as i32 != 0 || t.ap_master;
        let appr = t.a350_appr_light as i32 != 0 || t.a350_loc_light as i32 != 0 || t.ap_approach;
        (
            master,
            (master && t.ini_fcu_hdg_dashed < 0.5) || t.ap_heading,
            t.ap_altitude,
            (master && !appr && t.ini_fcu_hdg_dashed >= 0.5) || t.ap_nav,
            appr,
        )
    } else if is_ifly {
        // iFly 737 MAX 8 (v0.16.11): CMD-A-/CMD-B-LEDs am MCP
        // (`L:VC_CMD_{A,B}_SW_LIGHT_VAL`, HubHop-Output) — echte
        // Annunciator-States wie die PMDG-CMD-Lampen. Eine der beiden
        // an = Master engaged; Standard-SimVar gewinnt per ODER, falls
        // das Addon ihn doch treibt.
        //
        // 22.12.2026: HDG/ALT/NAV/APP aus den MCP-Tastenlampen (HubHop-
        // Output). Die Standard-SimVars standen in 21 echten iFly-Fluegen
        // durchgehend auf aus. VOR/LOC zaehlt als Anflug wie bei BlueBird,
        // FSLabs und A346.
        let an = |v: f64| !ifly_lampentest && v != 0.0;
        (
            an(t.ifly_cmd_a_light) || an(t.ifly_cmd_b_light) || t.ap_master,
            an(t.ifly_hdg_sel_lampe) || t.ap_heading,
            an(t.ifly_alt_hld_lampe) || t.ap_altitude,
            an(t.ifly_lnav_lampe) || t.ap_nav,
            an(t.ifly_app_lampe) || an(t.ifly_vor_loc_lampe) || t.ap_approach,
        )
    } else if is_pmdg737 {
        // PMDG 737 ohne aktives SDK: MCP-Lampen `L:ngx_MCP_*` (HubHop-
        // Output). Mit SDK kommt derselbe Zustand per ODER aus
        // `apply_pmdg_autoflight_override`.
        (
            t.pmdg737_cmd_a != 0.0 || t.pmdg737_cmd_b != 0.0 || t.ap_master,
            t.pmdg737_hdg_sel != 0.0 || t.ap_heading,
            t.pmdg737_alt_hold != 0.0 || t.ap_altitude,
            t.pmdg737_lnav != 0.0 || t.ap_nav,
            t.pmdg737_app != 0.0 || t.pmdg737_vor_loc != 0.0 || t.ap_approach,
        )
    } else if is_pmdg777 {
        // PMDG 777 ohne aktives SDK: MCP-Lampen `L:switch_*_a` (HubHop-
        // Output „Button Annunciator“).
        (
            t.pmdg777_ap_l != 0.0 || t.pmdg777_ap_r != 0.0 || t.ap_master,
            t.pmdg777_hdg_hold != 0.0 || t.ap_heading,
            t.pmdg777_alt_hold != 0.0 || t.ap_altitude,
            t.pmdg777_lnav != 0.0 || t.ap_nav,
            t.pmdg777_app != 0.0 || t.pmdg777_loc != 0.0 || t.ap_approach,
        )
    } else if is_a330 {
        // iniBuilds A330: AP1/AP2-Lampen heissen in der ganzen iniBuilds-
        // Familie gleich (A300/A320/A350 in HubHop, A380 gemessen). Per
        // ODER; am A330 selbst noch nicht bestaetigt. HDG/NAV/APPR ebenso.
        let master = ini_ap_an || t.ap_master;
        let appr = t.a350_appr_light as i32 != 0 || t.a350_loc_light as i32 != 0 || t.ap_approach;
        let nav = t.ini_fcu_hdg_dashed >= 0.5;
        (
            master,
            (master && ini_hdg_nav_lebt && !appr && !nav) || t.ap_heading,
            t.ap_altitude,
            (master && !appr && nav) || t.ap_nav,
            appr,
        )
    } else if is_default_profile && modell_a32x {
        // Microsoft/iniBuilds A320neo V2 und A321LR: FCU-Lampen aus HubHop
        // („IniBuilds A320“, Output). In fuenf Fluegen standen die Standard-
        // Modi durchgehend auf aus. Bei anderen A32x sind die LVars 0.
        let master = ini_ap_an || t.ap_master;
        let appr = t.ini_loc_taste != 0.0 || t.ini_appr_taste != 0.0 || t.ap_approach;
        let nav = t.ini_fcu_hdg_dashed >= 0.5;
        (
            master,
            (master && is_ini_a32x && !appr && !nav) || t.ap_heading,
            t.ap_altitude,
            (master && !appr && nav) || t.ap_nav,
            appr,
        )
    } else if is_fsl {
        // FSLabs A321 (v0.16.14): FCU-LED-Helligkeits-LVars
        // (`L:VC_GSLD_FCU_*_Brt_Lt`, HubHop-Output-Presets) — > 10
        // (FSL_LED_LIT) = LED leuchtet. AP1 ODER AP2 an = Master
        // engaged; APPR ODER LOC = Approach-Mode (LOC = lateraler
        // Approach-Capture ohne Glideslope, gleiche Semantik wie
        // A346/A350). Standard-SimVar gewinnt jeweils per ODER, falls
        // das Addon ihn doch treibt. ALT bleibt auf der Standard-SimVar:
        // `FSL_FCU_ALT_MANAGED` heisst nur „managed“, nicht „ALT haelt“.
        //
        // 22.12.2026: HDG/NAV aus `L:FSL_FCU_HDG_MANAGED` (managed = NAV),
        // nur mit eingerastetem AP. In sechs echten Fluegen wechselte der
        // Wert, die Standard-SimVars standen immer auf aus.
        let master = fsl_led_lit(t.fsl_ap1_light) || fsl_led_lit(t.fsl_ap2_light) || t.ap_master;
        let appr = fsl_led_lit(t.fsl_appr_light) || fsl_led_lit(t.fsl_loc_light) || t.ap_approach;
        let managed = t.fsl_fcu_hdg_managed != 0.0;
        (
            master,
            (master && !appr && !managed) || t.ap_heading,
            t.ap_altitude,
            (master && !appr && managed) || t.ap_nav,
            appr,
        )
    } else if is_synaptic_a220 {
        // Synaptic A220 (v1.3.5 #Premium, Feldbefund 31.07.2026): die
        // Standard-`AUTOPILOT MASTER`-SimVar las beim Testflug
        // durchgehend `false`, auch mitten im automatisch geflogenen
        // Anflug — dasselbe bekannte Muster wie bei den anderen Study-
        // Level-Addons oben. `L:A22X AP Master` ist laut Doku der echte
        // Engagement-State. Die Sub-Modes brauchen keine neuen LVars:
        // die FG-Booleans, die wir bereits fuer die FMA-Anzeige lesen
        // (siehe `synaptic_a220_fma_lateral/vertical`), sind dieselbe
        // Quelle wie HDG/ALT/NAV/APPR hier — ein Wert, zwei Verbraucher.
        // Standard-SimVar gewinnt weiterhin per ODER, falls doch wired.
        (
            t.syn_ap_master != 0.0 || t.ap_master,
            t.syn_fg_heading != 0.0 || t.ap_heading,
            t.syn_fg_altitude != 0.0 || t.ap_altitude,
            t.syn_fg_lnav != 0.0 || t.ap_nav,
            t.syn_fg_approach != 0.0 || t.ap_approach,
        )
    } else if is_fss {
        // FSS E-Jet (Entwurf 19.10.2026, Bestätigung durch Stephans
        // Messung steht aus): FGP-Lampen statt der toten Standard-SimVars.
        // Standard-SimVar gewinnt per ODER, falls doch verdrahtet.
        (
            t.fss_ap_lampe != 0.0 || t.ap_master,
            t.fss_hdg_lampe != 0.0 || t.ap_heading,
            t.fss_alt_lampe != 0.0 || t.ap_altitude,
            t.fss_nav_lampe != 0.0 || t.ap_nav,
            t.fss_app_lampe != 0.0 || t.ap_approach,
        )
    } else if is_bbs757 {
        // BlueBird 757: MCP-Lampen (Hersteller-Liste, „button light",
        // 0/1). CMD L/C/R = AP engaged, HOLD 1 = HDG HOLD, HOLD 2 = ALT
        // HOLD, LOC wie APP als Anflug (lateraler Capture, wie FSL/A346).
        // Die Messung vom 25.10. sah keine bewegte Standard-SimVar — die
        // bleibt per ODER, falls doch verdrahtet.
        (
            t.bbs_cmd_l_lampe != 0.0
                || t.bbs_cmd_c_lampe != 0.0
                || t.bbs_cmd_r_lampe != 0.0
                || t.ap_master,
            t.bbs_hdg_hold_lampe != 0.0 || t.ap_heading,
            t.bbs_alt_hold_lampe != 0.0 || t.ap_altitude,
            t.bbs_lnav_lampe != 0.0 || t.ap_nav,
            t.bbs_app_lampe != 0.0 || t.bbs_loc_lampe != 0.0 || t.ap_approach,
        )
    } else {
        (
            t.ap_master,
            t.ap_heading,
            t.ap_altitude,
            t.ap_nav,
            t.ap_approach,
        )
    };

    // Lights: Fenix uses overhead-LVars instead of the standard
    // SimVars, with selector positions (off / auto / on; nav-only /
    // nav+logo). Translate to bools for the binary pills, plus a
    // separate `strobe_state` carrying the full 0/1/2 enum so the
    // activity log can distinguish AUTO from ON (real pilots flip
    // between those at runway entry/exit, and we'd lose the event
    // if we collapsed everything to "Strobe lights ON").
    let (light_beacon, light_strobe, light_nav, light_logo) = if is_fenix {
        (
            t.fnx_beacon as i32 != 0,
            t.fnx_strobe as i32 != 0,
            t.fnx_nav_logo as i32 >= 1,
            t.fnx_nav_logo as i32 >= 2,
        )
    } else if is_fss {
        // FSS E-Jets: Overhead-Schalter-LVars, 0 = Off, sonst On (Paket
        // Overhead/PanelExtLight.xml). Logo hat keine belegte LVar →
        // Standard-SimVar.
        (
            t.fss_beacon_sw != 0.0,
            t.fss_strobe_sw != 0.0,
            t.fss_nav_sw != 0.0,
            t.light_logo,
        )
    } else if is_bbs757 {
        // BlueBird 757: Schalter-LVars 0/1 (`B757_OVHD_BEACON` ist das alte
        // NAV-Licht, nicht der Beacon). Standard-SimVar per ODER.
        (
            t.bbs_beacon_sw != 0.0 || t.light_beacon,
            t.bbs_strobe_sw != 0.0 || t.light_strobe,
            t.bbs_nav_sw != 0.0 || t.light_nav,
            t.bbs_logo_sw != 0.0 || t.light_logo,
        )
    } else if is_synaptic_a220 {
        // Synaptic A220 (MSFS 2024): Input-Event `AIRLINER_OVH_LTS_BEACON`
        // 0/1 — gemessen 26.09.2026, reagierte gleich wie die Standard-
        // SimVar. Darum nur als ODER, die SimVar bleibt die Hauptquelle.
        (
            t.light_beacon || b_wert(&t, "AIRLINER_OVH_LTS_BEACON").is_some_and(|v| v >= 0.5),
            t.light_strobe,
            t.light_nav,
            t.light_logo,
        )
    } else {
        (t.light_beacon, t.light_strobe, t.light_nav, t.light_logo)
    };
    let strobe_state = if is_fenix {
        Some(t.fnx_strobe.round().clamp(0.0, 2.0) as u8)
    } else if is_a346 {
        Some(t.a346_strobe_schalter.round().clamp(0.0, 2.0) as u8)
    } else if is_fsl {
        // FSLabs `L:VC_OVHD_EXTLT_Strobe_Switch` 0=OFF 10=AUTO 20=ON
        // (Paket-Template ANIM_LENGTH 20). Nur Werte auf einer Raste.
        lvar_raste_0_10_20(t.fsl_strobe_sw)
    } else if is_a350 {
        // iniBuilds A350 `L:INI_LIGHTS_STROBE` 0=ON 1=AUTO 2=OFF (Paket
        // v1.2.6 A350_Interior.behavior.xml:96718 + en-US.locPak; Schalter
        // 1:1 an AIRLINER_LIGHTS_EXT_STROBE gekoppelt, Airbus: ON oben) —
        // gespiegelt. WIDERSPRUCH: die iniBuilds-PDF "A350 LVARs-FEB2025"
        // sagt 0=OFF 1=AUTO 2=ON; das Paket gewinnt, der Rohwert laeuft
        // zur Gegenprobe weiter in `cockpit_rohwerte`.
        // `light_strobe` bleibt bewusst die Standard-SimVar.
        //
        // 26.09.2026: Input-Event `AIRLINER_LIGHTS_EXT_STROBE` (gemessen:
        // 0=ON 1=AUTO 2=OFF, dieselbe Richtung wie das Paket) hat Vorrang;
        // die LVar bleibt Rueckfall, wenn kein Event kommt (MSFS 2020).
        b_wert(&t, "AIRLINER_LIGHTS_EXT_STROBE")
            .and_then(ini_on_auto_off_gespiegelt)
            .or_else(|| ini_on_auto_off_gespiegelt(t.ini_lights_strobe))
    } else if is_a380 {
        // iniBuilds A380 (MSFS 2024): Input-Event `AIRLINER_LIGHTS_EXT_STROBE`
        // 0=ON 1=AUTO 2=OFF, gemessen 26.09.2026 durch Schalterbewegung —
        // gespiegelt auf 0=OFF 1=AUTO 2=ON. Ohne Event `L:INI_LIGHTS_STROBE`,
        // gleiche Raste (FlightFabric, am A380 gemessen; deckt sich mit
        // unseren Fluegen). Eine tote LVar (0) hiesse „ON“ → erst gueltig,
        // wenn der Schalter einmal nicht auf ON stand.
        b_wert(&t, "AIRLINER_LIGHTS_EXT_STROBE").and_then(ini_on_auto_off_gespiegelt).or_else(|| {
            anschnall_sperre
                .ab_einmal_an(RIEGEL_INI_STROBE, Some(t.ini_lights_strobe.round() != 0.0))
                .and_then(|_| ini_on_auto_off_gespiegelt(t.ini_lights_strobe))
        })
    } else if is_a330 {
        // iniBuilds A330 `L:INI_STROBE_LIGHT_SWITCH` 0=ON 1=AUTO 2=OFF
        // (gemessen 26.09.2026, gleich `B:AIRLINER_STROBE_TOGGLE`) —
        // gespiegelt auf 0=OFF 1=AUTO 2=ON.
        ini_on_auto_off_gespiegelt(t.ini_strobe_light_switch)
    } else if is_ini_a32x {
        // Dieselbe LVar (HubHop „IniBuilds A320“: 0=ON 1=AUTO 2=OFF); eine 0
        // gilt erst, wenn der Schalter einmal anders stand.
        anschnall_sperre
            .ab_einmal_an(RIEGEL_INI_STROBE, Some(t.ini_strobe_light_switch.round() != 0.0))
            .and_then(|_| ini_on_auto_off_gespiegelt(t.ini_strobe_light_switch))
    } else if is_synaptic_a220 {
        // `L:A22X Strobe Lights` 0/1 (docs.synapticsim.com/pilots/simvars);
        // in echten Fluegen in ueber 99 % der Zeilen gleich `LIGHT STROBE`.
        Some(if t.syn_strobe_lights >= 0.5 { 2 } else { 0 })
    } else if fbw_a32nx_gemessen {
        // FBW A32NX `L:LIGHTING_STROBE_0`, gemessen 28.09.2026: OFF/AUTO/ON →
        // 2/1/0 — dieselbe Richtung wie iniBuilds. Die Standard-SimVar
        // `LIGHT STROBE` zeigte AUTO wie ON (0/1/1).
        ini_on_auto_off_gespiegelt(t.fbw_strobe)
    } else {
        None
    };

    // v0.7.16 — additive Fenix-A32x lights/lever (only when
    // `fenix_beta_enabled` is set on the adapter). All LVAR names
    // verified against `SimObjects\Airplanes\FNX_32X\model\
    // FNX32X_Interior.xml` in the live Fenix install.
    //
    //   * `L:S_OH_EXT_LT_LANDING_L`/`_R` are 3-position selectors
    //     (0 = retracted, 1 = off, 2 = on). "Light landing" is true
    //     iff at least one side is in the "on" position (= 2). The
    //     stowed/off positions both count as off — pilots leave the
    //     lights retracted on the ground for life-cycle reasons, the
    //     PIREP shouldn't treat that as a "landing lights on" event.
    //   * `L:S_OH_EXT_LT_NOSE`: 0 = off, 1 = taxi, 2 = T.O. The
    //     standard `LIGHT TAXI` SimVar is binary; Fenix's switch is
    //     tri-state, with T.O. being the brighter (full-power) mode
    //     used during takeoff/landing. Either mode counts as "taxi
    //     light on" for the binary snapshot pill.
    //   * `L:S_OH_EXT_LT_WING`: 0/1. Standard MSFS doesn't expose a
    //     wing-inspection light SimVar; we surface it only when Fenix
    //     beta is on (otherwise stays `None`).
    let fenix_beta_light_landing = if fenix_beta {
        Some(t.fnx_ext_lt_landing_l as i32 == 2 || t.fnx_ext_lt_landing_r as i32 == 2)
    } else if is_fss {
        // FSS E-Jets: Landing L/R/Nose (Overhead/PanelExtLight.xml:10-50),
        // 0 = Off — irgendeiner an = Landelicht an.
        Some(t.fss_landing_l_sw != 0.0 || t.fss_landing_r_sw != 0.0 || t.fss_landing_nose_sw != 0.0)
    } else if is_bbs757 {
        // BlueBird 757: Landing L/R/Nose 0/1; die Standard-SimVar bewegte
        // sich im LTU-152-Start mit — per ODER.
        Some(
            t.bbs_landing_l_sw != 0.0
                || t.bbs_landing_r_sw != 0.0
                || t.bbs_landing_nose_sw != 0.0
                || t.light_landing,
        )
    } else if is_ifly {
        // iFly `L:VC_Landing_Light_{1,2}_SW_VAL` 0=aus 20=an. Der Standard
        // `LIGHT LANDING` stand in echten Fluegen dauernd auf an. Die Mitte
        // (10, Dreistellungs-Variante) ist unbelegt → unbekannt, siehe
        // `light_landing` im Snapshot (kein Rueckfall auf den Standard).
        match (lvar_raste_0_10_20(t.ifly_landing_light_1_sw), lvar_raste_0_10_20(t.ifly_landing_light_2_sw)) {
            (Some(2), _) | (_, Some(2)) => Some(true),
            (Some(0), Some(0)) => Some(false),
            _ => None,
        }
    } else {
        None
    };
    let fenix_beta_light_taxi = if fenix_beta {
        Some(t.fnx_ext_lt_nose as i32 >= 1)
    } else if is_fss {
        // FSS E-Jets: Taxi Nose/Side (Overhead/PanelExtLight.xml:165-185).
        Some(t.fss_taxi_nose_sw != 0.0 || t.fss_taxi_side_sw != 0.0)
    } else {
        None
    };
    // Runde 3: Standard-Landelicht = `LIGHT LANDING` ODER einer der
    // indizierten Kreise `LIGHT LANDING ON:1/:2` (Black Square schaltet
    // links/rechts getrennt ueber indizierte Kreise, `LIGHT LANDING` allein
    // sah dort fast nie ein Landelicht). Fehlt ein indizierter Wert im
    // Block (None), zaehlt er nicht — es wird nichts erfunden. Ein
    // Add-on-Wert (Fenix, FSS) hat weiter Vorrang.
    let standard_light_landing = t.light_landing
        || t.std_light_landing_on_1.is_some_and(|v| v != 0.0)
        || t.std_light_landing_on_2.is_some_and(|v| v != 0.0)
        // TFDi MD-11: der Standard bleibt per ODER dabei.
        || (is_md11 && t.md11_ldg.iter().flatten().any(|v| *v > 1.5));
    // Muster, deren Standard-Landelicht auf AN klebt: nur der Schalter zaehlt.
    // Mit PMDG-SDK ersetzt dessen Wert ihn spaeter.
    let landelicht_schalter = match profile {
        AircraftProfile::Pmdg737 => Some(
            [
                t.pmdg737_ldg_einfahr_l,
                t.pmdg737_ldg_einfahr_r,
                t.pmdg737_ldg_fest_l,
                t.pmdg737_ldg_fest_r,
            ]
            .iter()
            .any(|v| v.round() == 100.0),
        ),
        AircraftProfile::Pmdg777 => Some(
            t.pmdg777_ldg_l != 0.0 || t.pmdg777_ldg_bug != 0.0 || t.pmdg777_ldg_r != 0.0,
        ),
        AircraftProfile::AerosoftA346 => Some(t.a346_ldg_schalter != 0.0),
        _ => None,
    };
    let fenix_beta_light_wing = if fenix_beta {
        Some(t.fnx_ext_lt_wing as i32 != 0)
    } else if is_bbs757 {
        Some(t.bbs_wing_sw != 0.0)
    } else if is_ifly {
        // iFly `L:VC_Wing_Light_SW_VAL` 0=aus 10=an.
        Some(t.ifly_wing_light_sw >= 5.0)
    } else if is_a346 {
        Some(t.a346_wing_schalter != 0.0)
    } else if is_synaptic_a220 {
        // `L:A22X Wing Insp Lights` 0/1 (Hersteller-Doku).
        Some(t.syn_wing_insp >= 0.5)
    } else if is_fss {
        // Schalter 0/1 (HubHop, FlightFabric, YourControls).
        Some(t.fss_insp_sw != 0.0)
    } else if is_a350 {
        // `L:INI_LIGHTS_WING` 1 = an (acht Quellen gleich).
        anschnall_sperre.ab_einmal_an(OPT_LIGHT_WING, Some(t.ini_lights_wing.round() == 1.0))
    } else if is_a380 {
        // Dieselbe LVar, aber umgekehrt: 0 = an, 1 = aus (HubHop, FlightFabric).
        // Eine tote LVar (0) hiesse „an“ → erst gueltig, wenn sie einmal 1 war.
        anschnall_sperre
            .ab_einmal_an(OPT_LIGHT_WING, Some(t.ini_lights_wing.round() == 1.0))
            .map(|aus| !aus)
    } else if is_default_profile || is_fsr_phenom || is_fsl || is_fbw || is_a330 {
        // Standard-SimVar; der Phenom 300E schaltet sie laut HubHop ueber
        // `K:WING_LIGHTS_SET`. FSLabs bedient die Standard-Aussenlichter seit
        // v11.0.1.292 (Changelog), FBW samt Headwind und iniBuilds A330 laut
        // HubHop. A320neo V2/A321LR haben zusaetzlich den eigenen Schalter.
        anschnall_sperre.ab_einmal_an(
            OPT_LIGHT_WING,
            mit_lampe(t.std_light_wing, is_ini_a32x && t.ini_wing_light_sw.round() == 1.0),
        )
    } else {
        None
    };

    // Parking brake: Fenix routes through L:S_MIP_PARKING_BRAKE
    // (the MIP switch state) which is more reliable than the
    // standard SimVar on that aircraft.
    let parking_brake = if is_fenix {
        t.fnx_park_brake as i32 != 0
    } else if is_ifly {
        // v1.5.3: der Standard-SimVar luegt beim iFly in der Bodenphase
        // in BEIDE Richtungen (Systemstart-Kipp auf "geloest", Klemmer
        // auf "gesetzt" laut GSX-Forum) — der Hebel-LVar ist die
        // Wahrheit. Schwelle 0.5 statt !=0, damit sowohl 0/1- als auch
        // 0/100-Semantik richtig lesen. Thomas' Feldbefund 10.08.2026:
        // "nach Elektrik an: Parkbremse geloest" bei gesetztem Hebel.
        t.ifly_park_brake_sw >= 0.5
    } else if is_fsl {
        // v0.16.20: FSL faelscht den Standard-Parkbremsen-SimVar (Peters
        // Log: parking_brake=False bei real gesetzter Bremse). Skript
        // `(L:VC_PED_PARK_BRAKE_Switch) 0 == if{ released }` → !=0 = SET.
        t.fsl_park_brake_switch != 0.0
    } else if is_fss {
        // FSS E-Jets `L:FSS_EXX_PARKBRAKE_BV_LEVER` 0 = Off (Paket
        // Pedestal/Pedestal.xml:68-76) — der Hebel entscheidet.
        t.fss_parkbrake_lever != 0.0
    } else if is_fbw {
        // FBW A32NX, gemessen 28.09.2026 („Flugzeug vermessen“, Thorben):
        // gesetzt/geloest/gesetzt → Hebel-LVar 1/0/1, die Standard-SimVars
        // `BRAKE PARKING POSITION/INDICATOR` bewegten sich NICHT. Der Hebel
        // entscheidet.
        //
        // 17.10.2026: für die ganze Familie. Der FBW A380X führt dieselbe
        // Variable (Flugzeug-Scan `flybywire-aircraft-a380-842` auf live),
        // der Headwind A330neo ist ein FBW-Fork. Mit der Standard-SimVar
        // meldeten A380X und Headwind in 30 Tagen nie eine gesetzte Bremse
        // (BlocksOn übersprungen). Fehlte die Variable doch, läse sie 0 =
        // gelöst — genau das bisherige Verhalten.
        t.fbw_park_brake_lever >= 0.5
    } else {
        // A220: bewusst KEIN Override — siehe Begruendung an
        // `L:A22X Parking Brake` in TELEMETRY_FIELDS.
        t.parking_brake
    };

    // System switch overrides for Fenix (LVar names verified against
    // the Axis-and-Ohs script bundle). Each one falls back to the
    // standard SimVar if the LVar reads exactly 0 — that way the
    // override only takes over when Fenix is actually feeding values.
    let apu_switch = if is_fenix {
        t.fnx_apu_master as i32 != 0
    } else if is_bbs757 {
        // BlueBird 757 `L:B757_OVHD_APU_SWITCH` 0=OFF 1=ON 2=START (START
        // springt nach 1 s auf ON). Die Messung vom 25.10. sah keine
        // Standard-SimVar mitgehen — ersetzen.
        t.bbs_apu_sw >= 0.5
    } else if is_synaptic_a220 {
        // Synaptic A220 `L:A22X APU Switch` 0=Off 1=Run 2=Start (offiziell:
        // docs.synapticsim.com/pilots/simvars). ERSETZT die Standard-SimVar:
        // im Audit 26.09.2026 hing `APU SWITCH` beim A220 in 71 Fluegen
        // fest. Frueher fiel eine 0 auf die SimVar zurueck ("abgelehnt
        // oder Off") — genau dieser Rueckfall hielt den Haenger am Leben.
        t.syn_apu_switch >= 0.5
    } else if is_a350 || is_a380 || is_a330 || is_a340 || is_ini_a32x {
        // A320neo V2/A321LR: der Standard stand in fuenf Fluegen auf an.
        // A340: dieselbe LVar (HubHop); der Standard stand in beiden
        // Fluegen durchgehend auf an.
        // A330 (gemessen 26.09.2026): `L:INI_APU_MASTER_SWITCH` 0/1, gleich
        // `B:AIRLINER_APU_MASTER`.
        //
        // Audit 26.09.2026: die Standard-SimVar `APU SWITCH` stand bei der
        // iniBuilds A350 den ganzen Flug auf true (auch im Reiseflug) —
        // darum ERSETZEN, nicht ODERn. `L:INI_APU_MASTER_SWITCH` 0/1 ist
        // der Overhead-Schalter (HubHop A350 2020+2024, flight-fabric A380).
        //
        // 26.09.2026: beim A380 (MSFS 2024) hat das Input-Event
        // `AIRLINER_APU_MASTER_SWITCH` (gemessen 0=aus 1=an) Vorrang; die
        // LVar bleibt Rueckfall.
        match b_wert(&t, "AIRLINER_APU_MASTER_SWITCH").filter(|_| is_a380) {
            Some(v) => v >= 0.5,
            None => t.ini_apu_master_switch != 0.0,
        }
    } else if is_a346 {
        // Aerosoft A346 `L:AB_VC_OVH_APU_MASTER_ON` (HubHop-Output-Preset
        // "APU Master On": `0 >`).
        t.a346_apu_master_on > 0.0
    } else if is_fsl {
        // FSLabs: die Standard-SimVar `APU SWITCH` lieferte nur false.
        // `L:VC_OVHD_APU_Master_Button_BOT` > 70 = "ON"-Legende hell
        // (Paket …Common_Templates.xml) — ERSETZT die SimVar.
        t.fsl_apu_master_bot > 70.0
    } else if is_fss {
        // FSS E-Jets `L:FSS_EXX_OVHD_APU_MASTER` 0=Off 1=On 2=Start (Paket
        // Overhead/PanelAPUCtrl.xml:17-28) — ON und START zaehlen als an.
        t.fss_apu_master >= 0.5
    } else if fbw_a32nx_gemessen {
        // FBW A32NX, gemessen 28.09.2026: aus/an/aus → 0/1/0; die
        // Standard-SimVar `APU SWITCH` bewegte sich nicht — ERSETZEN.
        t.fbw_apu_master >= 0.5
    } else if is_contrail_fa50 {
        // Contrail FA50, gemessen 28.09.2026 (Michael K): am Gate ging nur
        // `B:CP_COSIDE_SYS_APU_BUTTON_MASTER` mit (0/1/0), `APU SWITCH` nicht.
        // Im Flug vom 12.07. stand die SimVar zeitweise auf an — deshalb
        // ODER, nicht ersetzen.
        t.apu_switch || b_wert(&t, "CP_COSIDE_SYS_APU_BUTTON_MASTER").is_some_and(|v| v >= 0.5)
    } else {
        t.apu_switch
    };
    // Fenix, PMDG und A220 bedienen `APU PCT RPM` nie (dauerhaft 0): erst
    // ein Wert ueber 0 belegt die Quelle, vorher unbekannt statt "0 %".
    let apu_dreht = anschnall_sperre
        .ab_einmal_an(RIEGEL_APU_DREHZAHL, Some(t.apu_pct_rpm > 0.0))
        .is_some();
    let apu_pct_rpm = if !apu_dreht
        || is_fsr_phenom
        // iniBuilds: die Drehzahl steht dauerhaft auf 100 — ohne
        // eingeschalteten Hauptschalter gilt sie nicht.
        || ((is_a350 || is_a380 || is_a330 || is_a340) && !apu_switch)
    {
        None
    } else {
        Some(t.apu_pct_rpm as f32)
    };
    let apu_running = if is_fsr_phenom {
        None
    } else if is_fenix {
        // Die Lampe leuchtet auch beim Lampentest: nur mit Hauptschalter.
        let avail = anschnall_sperre
            .ab_einmal_an(RIEGEL_APU_AVAIL, Some(apu_switch && t.fnx_apu_avail > 0.0));
        if apu_switch { avail } else { Some(false) }
    } else {
        sim_core::apu_laeuft(Some(apu_switch), apu_pct_rpm)
    };
    // v0.19.x FIX: `>= 0.0` is a tautology for a 0/1-valued LVar — both
    // AUTO (0) and ON (1) satisfy it, so this reported pitot heat as
    // unconditionally ON, even cold-and-dark with zero electrical power.
    // The comment's own stated semantics ("AUTO heats automatically once
    // engines are running") were never actually implemented — ON (1)
    // means heat is active regardless; AUTO (0) means heat is active only
    // when at least one engine is running (reusing `engines_running`,
    // already computed above for the arrival/shutdown FSM).
    let pitot_heat = if is_fenix {
        // L:S_OH_PROBE_HEAT: 0=AUTO, 1=ON.
        let probe_heat = t.fnx_probe_heat as i32;
        probe_heat == 1 || (probe_heat == 0 && engines_running > 0)
    } else if is_a346 {
        // A346 `L:AB_OVH_ANTIICE_PROBEWINDOW`: gleiche Airbus-Semantik
        // wie der Fenix PROBE/WINDOW-HEAT-Pushbutton (0=AUTO, 1=ON).
        let probewindow = t.a346_antiice_probewindow as i32;
        probewindow == 1 || (probewindow == 0 && engines_running > 0)
    } else if is_a350 {
        // iniBuilds A350 `L:INI_PROBE_WINDOW_HEAT1_STATE` (HubHop): dieselbe
        // Taste, 0=AUTO 1=ON.
        t.ini_probe_window_heat != 0.0 || engines_running > 0 || t.pitot_heat
    } else {
        t.pitot_heat
    };
    let battery_master = if is_fenix {
        // BAT 1 OR BAT 2 in AUTO/ON position counts as "battery on".
        // 0=OFF, 1=AUTO on real Airbus.
        t.fnx_bat1 as i32 != 0 || t.fnx_bat2 as i32 != 0
    } else if is_a346 {
        // INVERTIERT: `L:AB_VC_OVH_ELEC_BAT{1,2}_OFF` sind die weissen
        // "OFF"-ANNUNCIATOR-LAMPEN der BAT-Pushbuttons (WASM-Strings-
        // Block der *_OFF/*_FAULT-Lampen-Legends — die *_OFF_PB-
        // Schalter-LVars existieren separat, deren Wertesemantik ist
        // aber unbekannt). Lampe AN (1) = Batterie AUS; Lampe AUS (0)
        // = Batterie AN — wie beim realen Airbus, wo die OFF-Lampe
        // vom Battery-Hot-Bus selbst gespeist auch Cold&Dark leuchtet.
        // "Battery master on" im Fenix-Sinn (mind. eine Batterie an):
        // mindestens eine OFF-Lampe ist NICHT erleuchtet.
        // Caveat (Live-Flug-Verifikation aussteht): vor der WASM-
        // Initialisierung lesen beide LVars 0 → kurzzeitig "an"; das
        // Log latcht den ersten Wert still und loggt nur Transitionen.
        t.a346_bat1_off_light as i32 == 0 || t.a346_bat2_off_light as i32 == 0
    } else {
        t.battery_master
    };
    let engine_anti_ice = if is_fenix {
        t.fnx_eng1_anti_ice as i32 != 0 || t.fnx_eng2_anti_ice as i32 != 0
    } else if is_fsl {
        // v0.16.20: `VC_OVHD_AI_Eng_{1,2}_Anti_Ice_Button` — Skript
        // `0 !=`=an. Kombiniertes "irgendein Triebwerk Anti-Ice an".
        t.fsl_eng1_anti_ice != 0.0 || t.fsl_eng2_anti_ice != 0.0
    } else if is_a346 {
        // 4 Engine-Anti-Ice-Schalter (L1/L2/R1/R2). Der Snapshot
        // fuehrt nur das kombinierte "any engine anti-ice on" — wie
        // der Standard-SimVar-Pfad (eng1..eng4 geODERt), also alle
        // vier Schalter ODERn.
        t.a346_antiice_engl1 as i32 != 0
            || t.a346_antiice_engl2 as i32 != 0
            || t.a346_antiice_engr1 as i32 != 0
            || t.a346_antiice_engr2 as i32 != 0
    } else {
        // Add-on-Taste per ODER zum Standard (HubHop, 22.12.2026):
        // iniBuilds A350/A380 und A330, BlueBird 757, TFDi MD-11.
        let addon = if is_a350 || is_a380 {
            t.ini_eng_anti_ice1 != 0.0
                || t.ini_eng_anti_ice2 != 0.0
                || t.ini_eng_anti_ice3 != 0.0
                || t.ini_eng_anti_ice4 != 0.0
        } else if is_a330 || is_ini_a300 {
            t.ini_a330_eng1_anti_ice != 0.0 || t.ini_a330_eng2_anti_ice != 0.0
        } else if is_bbs757 {
            t.bbs_anti_ice_l != 0.0 || t.bbs_anti_ice_r != 0.0
        } else if is_md11 {
            t.md11_eng1_anti_ice != 0.0 || t.md11_eng2_anti_ice != 0.0 || t.md11_eng3_anti_ice != 0.0
        } else {
            false
        };
        addon || t.eng1_anti_ice || t.eng2_anti_ice || t.eng3_anti_ice || t.eng4_anti_ice
    };
    let wing_anti_ice = if is_fenix {
        t.fnx_wing_anti_ice as i32 != 0
    } else if is_a346 {
        t.a346_antiice_wing as i32 != 0
    } else if is_synaptic_a220 && t.syn_wing_anti_ice != 0.0 {
        // Doku-Enum: 0 = Off, 1 = Auto, 2 = On. AUTO zaehlt hier als
        // aktiv, weil der Enteiser dann selbsttaetig zuschaltet — das
        // ist dieselbe Lesart wie beim Pitot-Heat-Fix in v0.19.x.
        // Gate-Klammer wie beim APU-Schalter oben: 0 faellt auf den
        // Standard-SimVar zurueck statt ihn zu ueberschreiben.
        true
    } else {
        let addon = if is_a350 || is_a380 {
            t.ini_wing_anti_ice1 != 0.0
        } else if is_a330 || is_ini_a300 {
            t.ini_a330_wing_anti_ice != 0.0
        } else if is_bbs757 {
            t.bbs_anti_ice_wing != 0.0
        } else if is_md11 {
            t.md11_wing_anti_ice != 0.0
        } else {
            is_fsl && t.fsl_wing_anti_ice != 0.0
        };
        addon || t.structural_deice
    };

    // Cabin signs (Fenix only — no standard SimVar covers these).
    //
    // The AAO script reveals the value spaces are different between
    // the two signs:
    //   * `L:S_OH_SIGNS` (seat belts) is BINARY — its toggle uses
    //     the logical-NOT operator `! (>L:S_OH_SIGNS)`, which only
    //     makes sense for a 0/1 LVar. We clamp accordingly.
    //   * `L:S_OH_SIGNS_SMOKING` (no smoking) is 3-state — the toggle
    //     branches `0 == if{ 2 } els{ 0 }` and other scripts touch
    //     value 1, confirming OFF/AUTO/ON semantics.
    //
    // Keep both as `Option<u8>`; the activity-log helper picks the
    // right label set per field below.
    let seatbelts_sign = if is_fenix {
        // 0/1-Schalter auf den Feld-Kontrakt 0=OFF 2=ON abbilden — eine
        // rohe 1 hiesse sonst AUTO (Log/Monitor zeigten Fenix-ON als AUTO).
        Some(if t.fnx_signs_seatbelts >= 0.5 { 2 } else { 0 })
    } else if is_bbs757 {
        // BlueBird 757 `L:B757_OVHD_SEATBELTS_SWITCH` 0=OFF 1=AUTO 2=ON —
        // schon die Snapshot-Skala. Die Standard-SimVar steht hier immer
        // auf 0 (LTU 152 / ICE 520, 26.10.2026). Auch hier durch die
        // Sperre: die LVar ist am Flugzeug noch nicht gemessen — liefe sie
        // ins Leere (0), kaeme sonst genau dieser Fehler zurueck.
        anschnall_sperre.filtern(bbs757_schild(t.bbs_seatbelts_sw))
    } else if is_a346 {
        // `L:AB_OVH_SEATBELT`: Overhead-Schalterposition. Der reale
        // A340-Schalter ist 3-stufig (OFF/AUTO/ON) — wir clampen auf
        // den Feld-Kontrakt 0..=2 (deckt auch einen binaeren 0/1-LVar
        // identisch ab). Das Log wertet jede Nicht-Null als "ON";
        // exakter Wertebereich braucht Live-Flug-Verifikation.
        Some(t.a346_seatbelt_sw.round().clamp(0.0, 2.0) as u8)
    } else if is_synaptic_a220 {
        // Synaptic A220 (v1.3.5 #Premium): `L:A22X Seat Belt Lights`
        // 0=Off 1=Auto 2=On (offiziell: docs.synapticsim.com/pilots/simvars,
        // deckt sich 1:1 mit der Snapshot-Konvention), auf 0..=2
        // geclamped — Feldbefund 31.07.2026: Standardwert blieb den
        // ganzen Flug `None`, das Addon treibt die generische SimVar nicht.
        Some(t.syn_seatbelt_sign.round().clamp(0.0, 2.0) as u8)
    } else if is_a350 || is_a380 {
        // iniBuilds `L:INI_SEATBELTS_SWITCH` 0=ON 1=AUTO 2=OFF — A380
        // (flight-fabric + HubHop), A350 (Paket v1.2.6 A350_Interior.
        // behavior.xml:99290: Wert 0 → Tooltip "ON", 2 → "OFF", en-US.locPak;
        // 1:1 an AIRLINER_SIGNS_SEAT_BELTS gekoppelt). WIDERSPRUCH: die
        // iniBuilds-PDF "A350 LVARs-FEB2025" sagt 0=OFF — das Paket gewinnt,
        // der A350-Rohwert laeuft zur Gegenprobe weiter mit. Umgekehrt zur
        // Snapshot-Konvention 0=OFF 1=AUTO 2=ON, darum gespiegelt.
        //
        // 26.09.2026: Input-Event `AIRLINER_SIGNS_SEAT_BELTS` (gemessen an
        // A380 und A350: 0=ON 1=AUTO 2=OFF) hat Vorrang; die LVar bleibt
        // Rueckfall. `CABIN SEATBELTS ALERT SWITCH` bedient der A380
        // gemessen NICHT — er steht deshalb nicht in
        // `standard_seatbelts_bedient` und wird hier nie gelesen.
        b_wert(&t, "AIRLINER_SIGNS_SEAT_BELTS")
            .and_then(ini_on_auto_off_gespiegelt)
            .or_else(|| ini_on_auto_off_gespiegelt(t.ini_seatbelts_switch))
    } else if is_a330 {
        // iniBuilds A330 `L:INI_SEATBELTS_SWITCH` — gemessen 26.09.2026 nur
        // ZWEI Stellungen, 0=OFF 1=ON, also ANDERS herum als A350/A380
        // (dort 0=ON). ON → Snapshot 2, OFF → 0; alles andere None.
        match t.ini_seatbelts_switch.round() as i64 {
            0 if t.ini_seatbelts_switch.abs() < 0.25 => Some(0),
            1 if (t.ini_seatbelts_switch - 1.0).abs() < 0.25 => Some(2),
            _ => None,
        }
    } else if is_fsl {
        // FSLabs `L:VC_OVHD_SIGNS_SeatBelts_Switch` 0=OFF 10=AUTO 20=ON.
        lvar_raste_0_10_20(t.fsl_seatbelts_sw)
    } else if is_ifly {
        // iFly `L:VC_Fasten_Belts_SW_VAL` 0=OFF 10=AUTO 20=ON (SDK:77).
        lvar_raste_0_10_20(t.ifly_fasten_belts_sw)
    } else if is_md11 {
        // TFDi MD-11 `L:MD11_OVHD_LTS_SEAT_BELTS_SW` 0=Off 1=Auto 2=On
        // (Paket Overhead.xml:1521).
        match t.md11_seat_belts_sw.round() as i64 {
            n @ 0..=2 if (t.md11_seat_belts_sw - n as f64).abs() < 0.25 => Some(n as u8),
            _ => None,
        }
    } else if is_fsr_phenom {
        // FSReborn Phenom `L:FSR_300E_PAX_SWITCH_SETTING` (HubHop):
        // 0 = Signs OFF, 1 = Signs ON/Outlet ON, 2 = Signs ON/Outlet OFF.
        // Das Schild ist bei 1 und 2 an → Snapshot 2 (ON).
        Some(if t.fsr_pax_switch.round() as i64 >= 1 {
            2
        } else {
            0
        })
    } else if is_pmdg737 {
        // PMDG ohne SDK: `L:switch_104_73X` 0/50/100 = OFF/AUTO/ON. Kommt
        // ein SDK-Block, ersetzt `apply_pmdg_premium_override` den Wert.
        pmdg_lvar_raste(t.pmdg737_fasten_belts_sw, 50.0).filter(|n| *n <= 2)
    } else if is_pmdg777 {
        // PMDG 777 ohne SDK: `L:switch_30_a` 0/50/100 = OFF/AUTO/ON.
        pmdg_lvar_raste(t.pmdg777_seat_belts_sw, 50.0).filter(|n| *n <= 2)
    } else if is_fss {
        // FSS E-Jets `L:FSS_EXX_OVHD_PSGR_FSTN_BELT_SWITCH` 0 = Off, sonst
        // On (Paket Overhead/PanelPsgrSigns.xml:104-111) — zweistufig wie
        // der Standard-Rueckfall: an = ON (2), aus = OFF (0).
        Some(if t.fss_fasten_belt_sw != 0.0 { 2 } else { 0 })
    } else if is_contrail_fa50 {
        // Contrail FA50, gemessen 28.09.2026: `B:OVHD_INT_LT_BELTS` 0/1 (und
        // `L:CTL_FA50_LIGHT_INT_SEATBELT_VALUE`); der Standard bewegte sich
        // nicht, im Flug stand das Feld immer auf None. Zwei Stufen.
        b_wert(&t, "OVHD_INT_LT_BELTS").map(|v| if v >= 0.5 { 2 } else { 0 })
    } else if standard_seatbelts_bedient {
        // Rueckfall Standard-SimVar `CABIN SEATBELTS ALERT SWITCH` (Bool,
        // "True if the Seatbelts switch is on") — nur fuer Muster, deren
        // Paket sie laut Paketanalyse bedient (Asobo AirlinerCommon, FBW
        // A380X, Headwind A339). FSL, Fenix, PMDG, iFly, iniBuilds A350
        // und A220 bedienen sie NICHT. Zwei Stufen: an = ON, aus = OFF.
        // Fehlt die SimVar im Block (abgelehnt), bleibt es None.
        // Erst nach einmal stabil AN gueltig, siehe `StandardAnschnallSperre`.
        anschnall_sperre.filtern(
            t.std_cabin_seatbelts_alert
                .map(|v| if v != 0.0 { 2 } else { 0 }),
        )
    } else {
        None
    };
    let no_smoking_sign = if is_fenix {
        Some(t.fnx_signs_smoking.round().clamp(0.0, 2.0) as u8)
    } else if is_bbs757 {
        // BlueBird 757 `L:B757_OVHD_NO_SMOKING_SWITCH` 0=OFF 1=AUTO 2=ON.
        bbs757_schild(t.bbs_no_smoking_sw)
    } else if is_a346 {
        // `L:AB_OVH_NO_SMOKING`: wie Fenix' SMOKING-Sign auf 0..=2
        // geclamped (OFF/AUTO/ON-Labels im Activity-Log).
        Some(t.a346_no_smoking_sw.round().clamp(0.0, 2.0) as u8)
    } else if is_synaptic_a220 {
        // `L:A22X No PED Lights` — gleiche 3-Stufen-Semantik wie oben.
        Some(t.syn_no_smoking_sign.round().clamp(0.0, 2.0) as u8)
    } else if is_ifly {
        // iFly `L:VC_No_Smoking_SW_VAL` 0=OFF 10=AUTO 20=ON, wie der
        // Gurtschalter daneben.
        lvar_raste_0_10_20(t.ifly_no_smoking_sw)
    } else if is_fsl {
        // FSLabs 0=OFF 10=AUTO 20=ON (Rowsfire-Profil, papro), wie der Gurt.
        lvar_raste_0_10_20(t.fsl_no_smoking_sw)
    } else if is_pmdg737 {
        // Ohne SDK, 0/50/100 = OFF/AUTO/ON (HubHop); mit SDK ersetzt
        // `apply_pmdg_premium_override` den Wert.
        pmdg_lvar_raste(t.pmdg737_no_smoking_sw, 50.0).filter(|n| *n <= 2)
    } else if is_pmdg777 {
        pmdg_lvar_raste(t.pmdg777_no_smoking_sw, 50.0).filter(|n| *n <= 2)
    } else if is_a350 || is_a380 {
        // iniBuilds `L:INI_NO_SMOKING_SWITCH` 0=ON 1=AUTO 2=OFF (HubHop, A350).
        // Dieselbe Richtung wie der Nachbar `L:INI_SEATBELTS_SWITCH`, gemessen
        // am 28.09.2026 an A350-1000 (MSFS 2024) und A380. Der eine Gegen-
        // Eintrag in HubHop dreht auch den gemessenen Gurtschalter um. Eine
        // tote LVar (0) waere „ON" → erst gueltig, wenn der Schalter einmal
        // nicht auf ON stand.
        anschnall_sperre
            .ab_einmal_an(OPT_NO_SMOKING, Some(t.ini_no_smoking_sw.round() != 0.0))
            .and_then(|_| ini_on_auto_off_gespiegelt(t.ini_no_smoking_sw))
    } else if is_fbw && !is_headwind_a339 {
        // FBW-Doku: 0=ON 1=AUTO 2=OFF. Nicht fuer die Headwind A339 (und
        // damit auch nicht fuer markerlose Fremd-A339): dort unbelegt, eine
        // tote LVar (0) hiesse faelschlich ON.
        ini_on_auto_off_gespiegelt(t.fbw_no_smoking_sw)
    } else if is_md11 {
        // TFDi MD-11 `L:MD11_CAB_NOSMOKE_LT`: das Schild in der Kabine,
        // zweistufig (leuchtet = ON).
        Some(if t.md11_no_smoking_schild != 0.0 { 2 } else { 0 })
    } else if is_fss {
        // FSS E-Jets: Schildlampe in der Kabine, zweistufig; erst ab einmal AN.
        anschnall_sperre
            .ab_einmal_an(OPT_NO_SMOKING, Some(t.fss_nosmoking_schild != 0.0))
            .map(|an| if an { 2 } else { 0 })
    } else if standard_lampen {
        // Standard-SimVar (Bool): an = ON (2), aus = OFF (0).
        anschnall_sperre
            .ab_einmal_an(OPT_NO_SMOKING, t.std_no_smoking)
            .map(|an| if an { 2 } else { 0 })
    } else {
        None
    };

    // FCU selected values — currently only Fenix exposes them via
    // dedicated LVars. Default-aircraft AP target SimVars (e.g.
    // AUTOPILOT ALTITUDE LOCK VAR) exist but aren't subscribed yet,
    // so for now FCU values stay None outside Fenix.
    let (fcu_alt, fcu_hdg, fcu_spd, fcu_vs) = if is_fenix {
        // Gestricheltes Fenster (gefuehrt) = kein gewaehlter Wert. Die Hoehe
        // hat keine Striche und ist nie 0: 0 = Bedienfeld ohne Strom.
        // Fahrt unter 100 ist Mach, V/S im FPA-Modus der Winkel mal 1000
        // (HubHop „A320 FCU VERTICAL SPEED“) — beides sind keine kt bzw. ft/min.
        let an = t.fnx_fcu_alt >= 1.0;
        let wert = |v: f64, gilt: bool| (an && gilt).then(|| v.round() as i32);
        (
            wert(t.fnx_fcu_alt, true),
            wert(t.fnx_fcu_hdg, t.fnx_fcu_hdg_dashed < 0.5 && (0.0..=360.0).contains(&t.fnx_fcu_hdg)),
            wert(t.fnx_fcu_spd, t.fnx_fcu_spd_managed < 0.5 && t.fnx_fcu_spd >= 100.0),
            wert(t.fnx_fcu_vs, t.fnx_fcu_vs_dashed < 0.5 && t.fnx_fcu_track_fpa < 0.5),
        )
    } else if is_md11 {
        // TFDi MD-11 (v0.16.10 #Premium): AFS-Glareshield-Targets aus
        // `L:MD11_AFS_*`. Dash-Sentinels laut Doku: SPD/HDG zeigen
        // -999 wenn das Fenster "---" (dashed/managed) anzeigt, V/S
        // -9999. Wir filtern <= Sentinel-Schwelle (faengt auch noch
        // negativere Varianten ab). ALT kennt kein Dash — nur > 0 ist
        // plausibel (0 = LVar uninitialisiert).
        (
            if t.md11_afs_alt > 0.0 {
                Some(t.md11_afs_alt.round() as i32)
            } else {
                None
            },
            // v0.16.10 QS (Minor 8): zusaetzlich Plausibilitaets-Gates —
            // ein uninitialisierter LVar liest 0.0 und liegt damit
            // ZWISCHEN den Dash-Sentinels und echten Werten. HDG-Fenster
            // zeigt 1-360, SPD-Fenster nie unter ~100 kt → HDG nur in
            // 1..=360, SPD nur >= 80 mappen.
            {
                let hdg = t.md11_afs_hdg.round() as i32;
                if t.md11_afs_hdg <= -998.0 || !(1..=360).contains(&hdg) {
                    None
                } else {
                    Some(hdg)
                }
            },
            {
                let spd = t.md11_afs_spd.round() as i32;
                if t.md11_afs_spd <= -998.0 || spd < 80 {
                    None
                } else {
                    Some(spd)
                }
            },
            if t.md11_afs_vs <= -9998.0 {
                None
            } else {
                Some(t.md11_afs_vs.round() as i32)
            },
        )
    } else if is_fsl {
        // FSLabs A321 (v0.16.14): FCU-Fenster-Werte aus `L:FSL_FCU_*`
        // (HubHop). SPD/HDG haben dokumentierte `*_DASHED`-Flags:
        // Fenster zeigt "---" (managed) → None statt eines gestalten
        // Restwerts. ALT kennt kein Dash — nur > 0 ist plausibel
        // (0 = LVar uninitialisiert). `FSL_FCU_VS` traegt je nach
        // FCU-Modus V/S (fpm) ODER FPA (Grad, `FSL_FCU_TRKFPA`) —
        // nur V/S ist hier ein Wert, gestrichelt (`FSL_FCU_VS_DASHED`)
        // keiner. 0 bleibt None (Level-off/uninitialisiert, besser ehrlich
        // None als ein Phantom-"V/S 0").
        (
            if t.fsl_fcu_alt > 0.0 {
                Some(t.fsl_fcu_alt.round() as i32)
            } else {
                None
            },
            if t.fsl_fcu_hdg_dashed == 0.0 && t.fsl_fcu_hdg > 0.0 {
                Some(t.fsl_fcu_hdg.round() as i32)
            } else {
                None
            },
            // Unter 100 zeigt das Fenster Mach, keine Knoten.
            if t.fsl_fcu_spd_dashed == 0.0 && t.fsl_fcu_spd >= 100.0 {
                Some(t.fsl_fcu_spd.round() as i32)
            } else {
                None
            },
            if t.fsl_fcu_vs != 0.0 && t.fsl_fcu_vs_dashed < 0.5 && t.fsl_fcu_track_fpa < 0.5 {
                Some(t.fsl_fcu_vs.round() as i32)
            } else {
                None
            },
        )
    } else {
        (None, None, None, None)
    };

    // Autobrake setting — derived from the three indicator-lamp
    // LVars (LO/MED/MAX). Only one of them is illuminated at a
    // time. Fenix exposes these as `L:I_MIP_AUTOBRAKE_*_L`.
    let autobrake = if is_bbs757 {
        // BlueBird 757 `L:BBS_AUTOBRAKE_KNOB` 0=RTO 1=OFF 2=DISARM 3..6 =
        // 1..4 7=MAX AUTO — dieselben Beschriftungen wie die FF757 unter
        // X-Plane. Die Messung vom 25.10. sah keine Standard-SimVar.
        enum_label_mit_null(t.bbs_autobrake_knob, BBS757_AUTOBRAKE)
    } else if is_default_profile
        && (t.title.contains("787")
            || sim_core::normalize_icao_type(&t.atc_model).is_some_and(|i| i.starts_with("B78")))
    {
        enum_label_mit_null(t.roh_std_autobrake_switch_cb, B787_AUTOBRAKE)
    } else if is_fenix {
        if t.fnx_autobrake_max as i32 != 0 {
            Some("MAX".to_string())
        } else if t.fnx_autobrake_med as i32 != 0 {
            Some("MED".to_string())
        } else if t.fnx_autobrake_lo as i32 != 0 {
            Some("LO".to_string())
        } else {
            Some("OFF".to_string())
        }
    } else if is_a346 {
        // `L:AB_AutoBrake_Mode` ist ein Modus-Enum (ein LVar statt der
        // drei Fenix-Lampen). Konservative Annahme entlang der realen
        // A340-Stufen: 0=OFF, 1=LO, 2=MED, 3=MAX — auf dieselben
        // Labels gemappt wie beim Fenix. Werte ausserhalb 0..=3 →
        // None ("wissen wir nicht"), damit kein erfundenes Label im
        // Log landet. Enum-Belegung braucht Live-Flug-Verifikation.
        match t.a346_autobrake_mode.round() as i32 {
            0 => Some("OFF".to_string()),
            1 => Some("LO".to_string()),
            2 => Some("MED".to_string()),
            3 => Some("MAX".to_string()),
            _ => None,
        }
    } else if is_fbw_a380x {
        // Audit 26.09.2026: der FBW A380X belegt dieselbe LVar anders als
        // der A32NX (siehe FBW_A380X_AUTOBRAKE). Vorher lief die A320-
        // Tabelle: BTV las "LO", LOW las "MED", L2 las "MAX". DISARM ist
        // hier eine echte Stellung — der A380X wird nur ueber seinen
        // Titel-Marker, ICAO A388 oder Paketpfad erkannt (Runde 3) — in
        // allen Faellen ist es das FBW-Paket, die LVar existiert also.
        enum_label_mit_null(t.fbw_autobrake_armed_mode, FBW_A380X_AUTOBRAKE)
    } else if is_fbw {
        // v0.16.10 (#Premium): FBW `A32NX_AUTOBRAKES_ARMED_MODE`
        // (FBW-Doku): 0=DIS, 1=LO, 2=MED, 3=MAX. 0 behaelt die
        // bisherige None-Semantik des Profils (kein erfundenes
        // "OFF"-Label); unbekannte Werte ebenfalls None.
        match t.fbw_autobrake_armed_mode.round() as i32 {
            1 => Some("LO".to_string()),
            2 => Some("MED".to_string()),
            3 => Some("MAX".to_string()),
            _ => None,
        }
    } else if is_a350 {
        // iniBuilds A350: belegt ist nur die ARMED-Leuchte der Taste
        // "LDG AUTO BRK" (`L:INI_AUTOBRAKE_ARMED`, Paket
        // A350_Interior.behavior.xml:98473). Die Stufe liegt im WASM
        // (`INI_AUTOBRAKE_LEVEL`, Belegung unbekannt) → kein Stufen-Label.
        //
        // 26.09.2026: Input-Event `AIRLINER_LDG_AUTO_BRK` (gemessen 1 =
        // ARMED, 0 = OFF) hat Vorrang vor `L:INI_AUTOBRAKE_ARMED`.
        let b = b_wert(&t, "AIRLINER_LDG_AUTO_BRK").and_then(|v| match v.round() as i64 {
            0 if v.abs() < 0.25 => Some(false),
            1 if (v - 1.0).abs() < 0.25 => Some(true),
            _ => None,
        });
        // Die Leuchte traegt einen Helligkeitsfaktor (Paket: > 0 = leuchtet,
        // siehe TELEMETRY_FIELDS) — eine gedimmte Leuchte ist trotzdem an.
        Some(
            if b.unwrap_or(t.ini_autobrake_armed > 0.0) {
                "ARMED"
            } else {
                "OFF"
            }
            .to_string(),
        )
    } else if is_a380 {
        // iniBuilds A380: `L:INI_AUTOBRAKE_LEVEL` ist der echte Zustand
        // (gemessen 28.09.2026, siehe `a380_autobrake`); Knopf + RTO-Taste
        // (Input-Events) bleiben Rueckfall. Frueher hiess es hier, die
        // LVars seien beim A380 unbelegt — die Messungen zeigen das Gegenteil.
        a380_autobrake(
            t.ini_autobrake_level,
            b_wert(&t, "AIRLINER_MIP_LG_ABRK_KNOB"),
            b_wert(&t, "AIRLINER_MIP_LG_ABRK_RTO"),
        )
    } else if is_a330 {
        // iniBuilds A330: nicht lesbar. `B:AIRLINER_AUTOBRK_LO/MED/HI` sind
        // gemessen (26.09.2026) nur Kippzustaende je Tastendruck — zwei
        // Durchgaenge lieferten genau spiegelverkehrte Werte. Daraus laesst
        // sich keine Stufe ablesen → None statt eines Ratewerts.
        None
    } else if is_a340 {
        // v0.16.10 (#Premium): iniBuilds A340 `L:INI_AUTOBRAKE_LEVEL`
        // — Selector-Enum laut HubHop: 3=MED, 4=MAX, 5=LO. 0 =
        // uninitialisiert/aus → None; andere Werte als "#{n}"
        // durchreichen (Decode beim ersten Live-Flug, vermutlich
        // 1/2 = OFF/DISARM-Stellungen).
        match t.ini_autobrake_level.round() as i32 {
            0 => None,
            3 => Some("MED".to_string()),
            4 => Some("MAX".to_string()),
            5 => Some("LO".to_string()),
            n => Some(format!("#{n}")),
        }
    } else if is_md11 {
        // TFDi MD-11 `L:MD11_CTR_AUTOBRAKE_SW` — Belegung aus den HubHop-
        // Output-Presets (Audit 26.09.2026): 0=T.O. 1=OFF 2=MIN 3=MED
        // 4=MAX, bestaetigt durch das Paket (FootPedestalUpper.xml:1493). Vorher `raw_enum_label`, das die 0 verwarf: die T.O.-
        // Stellung (RTO) kam nie im Bordbuch an.
        enum_label_mit_null(t.md11_autobrake_sw, MD11_AUTOBRAKE)
    } else if is_ifly {
        // v1.5.3 (#ifly-audit): Enum geknackt — nicht per Live-Flug,
        // sondern ueber die HubHop-INPUT-Presets des iFly (die schreiben
        // exakt diese Werte in den Selektor): 0=RTO, 10=OFF, 20=1,
        // 30=2, 40=3, 50=MAX. Unbekannte Zwischenwerte laufen weiter
        // als "#{n}" durch, damit ein kuenftiges iFly-Update auffaellt
        // statt falsch beschriftet zu werden.
        match t.ifly_autobrake_sw.round() as i32 {
            0 => Some("RTO".to_string()),
            10 => Some("OFF".to_string()),
            20 => Some("1".to_string()),
            30 => Some("2".to_string()),
            40 => Some("3".to_string()),
            50 => Some("MAX".to_string()),
            n => Some(format!("#{n}")),
        }
    } else if is_fsl {
        // FSLabs A321: die drei AUTO-BRK-Tasten-LVars
        // (`L:VC_MIP_BRAKES_AUTOBRK_{LO,MED,MAX}_Button_BOT`,
        // BOT = untere Tastenhaelfte = Mode selected). Review-Fund
        // v0.16.20: das FSLabsA3x_Scripts.xml behandelt sie als STATE
        // (`(L:...) 0 != if{ ... selected }`), NICHT als Helligkeit —
        // also `!= 0` statt der frueheren `>50`-Schwelle (gleiches
        // Idiom wie Parkbremse / Anti-Ice / Master-Caution beim FSL).
        // Real leuchtet genau eine; sollten (theoretisch) mehrere
        // gleichzeitig lesen, gewinnt die erste (LO → MED → MAX).
        // Keine selektiert → None ("wissen wir nicht"), kein erfundenes
        // OFF-Label.
        if t.fsl_autobrake_lo_light != 0.0 {
            Some("LO".to_string())
        } else if t.fsl_autobrake_med_light != 0.0 {
            Some("MED".to_string())
        } else if t.fsl_autobrake_max_light != 0.0 {
            Some("MAX".to_string())
        } else {
            None
        }
    } else if is_synaptic_a220 {
        // Synaptic A220 `L:A22X Autobrake` — Doku listet die Stufen
        // "RTO, OFF, LO, MED, HI" nur als Namensliste OHNE explizite
        // Index-Zuordnung (anders als z.B. "Bus Isolation Mode: 0=Main,
        // 1=Auto, 2=Ess", das die Doku sehr wohl nummeriert). Roh-Wert
        // "#{n}" wie bei MD-11/iFly — Decode beim ersten Live-Flug.
        //
        // Audit 26.09.2026: Belegung 0=RTO 1=OFF 2=LO 3=MED 4=HI, offiziell
        // durch docs.synapticsim.com/pilots/simvars bestaetigt (zuerst aus
        // den HubHop-Output-Presets). `raw_enum_label` verwarf die 0 —
        // die RTO-Stellung vor dem Start fehlte in jedem A220-Bordbuch.
        enum_label_mit_null(t.syn_autobrake, A220_AUTOBRAKE)
    } else if is_fss {
        // FSS E-Jets `L:FSS_EXX_AUTOBRAKE` 0=RTO 1=OFF 2=LO 3=MED 4=HI
        // (Paket Front/Front.xml:217-241).
        enum_label_mit_null(t.fss_autobrake, FSS_EJET_AUTOBRAKE)
    } else if is_pmdg737 {
        // PMDG 737 ohne SDK: `L:switch_460_73X` 0/10/20/30/40/50 =
        // RTO/OFF/1/2/3/MAX (HubHop) — dieselbe Reihenfolge wie das SDK-
        // Byte `MAIN_AutobrakeSelector`, also dieselben Labels. Mit SDK
        // ersetzt der Adapter-Merge den Wert.
        pmdg_lvar_raste(t.pmdg737_autobrake_sw, 10.0)
            .filter(|n| *n <= 5)
            .map(|n| {
                crate::pmdg::ng3::Pmdg738Autobrake::from_byte(n)
                    .label()
                    .to_string()
            })
    } else {
        None
    };

    // Pushback state — value 3 means MSFS reports the tug has
    // disconnected (or there was never a tug). Anything else is
    // an active push. Stored as Option<u8> so consumers can tell
    // "not wired" from "no pushback (=3)".
    let pushback_state = {
        let raw = t.pushback_state.round() as i32;
        if (0..=3).contains(&raw) {
            Some(raw as u8)
        } else {
            None
        }
    };

    // Gear: nur die A346 leitet aus dem Selector-Lever ab (die
    // Standard-SimVar klemmt dort auf "down", v0.13.17-Befund) —
    // alle anderen Profile bleiben auf `GEAR POSITION`. Siehe
    // `a346_gear_position_from_lever` fuer Richtungs-Annahme und
    // Konsumenten-Audit.
    let gear_position = if is_a346 {
        a346_gear_position_from_lever(t.a346_gear_lever)
    } else {
        t.gear_position as f32
    };

    // Klappen: Synaptic A220 `L:A22X Flap Lever` (Doku: 0-5, sechs Rasten
    // 0=hochgefahren .. 5=FULL) statt der generischen `FLAPS HANDLE
    // PERCENT`, die fuer dieses Addon nicht die reale Hebelposition
    // widerspiegelt (Feldbefund 31.07.2026: Hebel auf Stufe 5, generisches
    // SimVar zeigte 40 % statt ~100 %). Linear normalisiert (Lever/5) —
    // die Doku nennt keine krummen Rasten-Prozentsaetze, und der bisherige
    // Stable-Approach-/PIREP-Schwellwert (>=0.70 = "konfiguriert") passt
    // damit sauber zu Stufe 4 (0.8) und 5 (1.0) als vollkonfiguriert.
    // SKALEN-BEFUND 12.08.2026 (Flug ITY 4532, EDDB→LICC, Thomas K.):
    // Die Doku nennt fuer `L:A22X Flap Lever` "0-5, one of the 6 detents" —
    // aufgezeichnet wurden aber ueber den GANZEN Flug nur Werte bis 0.2,
    // in exakten 0.04er-Stufen (= Hebel/25): die LVar liefert real 0-1
    // (Hebelstufe x 0.2), und die Division durch 5 normalisierte doppelt.
    // Ergebnis war "LANDING CONFIG: INCOMPLETE" bei voller Landestellung.
    // Empirie schlaegt Doku: Werte ueber 1 gelten als Doku-Skala (0-5),
    // Werte bis 1 als bereits normalisiert. Restrisiko: ein exaktes 1.0
    // ist auf der Doku-Skala Stufe 1 — auf der beobachteten Skala FULL;
    // wir folgen der BEOBACHTETEN, denn sie stammt aus echten Fluegen.
    let flaps_position = if is_synaptic_a220 {
        let roh = t.syn_flap_lever;
        let normalisiert = if roh > 1.001 { roh / 5.0 } else { roh };
        normalisiert.clamp(0.0, 1.0) as f32
    } else {
        t.flaps_position as f32
    };

    // v1.5.3 (#ifly-audit): Rasterindex/-anzahl nur durchreichen, wenn
    // sie plausibel sind — 0 Rasten heisst "SimVar nicht gefuellt"
    // (Menue, alter Sim), und ein Index jenseits der Rastenzahl ist
    // Muell. Dann None -> die Prozent-Heuristik uebernimmt wie bisher.
    let flap_num = t.flap_num_positions.round() as i64;
    let flap_idx = t.flap_handle_index.round() as i64;
    let (flap_handle_index, flap_num_positions) =
        if (1..=12).contains(&flap_num) && (0..=flap_num).contains(&flap_idx) {
            (Some(flap_idx as u8), Some(flap_num as u8))
        } else {
            (None, None)
        };

    // v1.9.17 (DLH 2248, BCS3, 01.10.2026; Inventur 02.10.2026): Beim Synaptic
    // A220 las der Hebel-LVar den GANZEN Flug 0.0, waehrend die Raste
    // (FLAPS HANDLE INDEX) 0 → 5 lief. Die Landekonfiguration galt damit als
    // „nicht bewertbar" (Klappenkanal bewegt sich nie) — das Fahrwerk war
    // korrekt gelesen. Die Raste liefert bei allen 49 inventarisierten
    // MSFS-Typen Werte, deshalb gilt der Rueckgriff fuer ALLE Muster, nicht
    // nur den A220: Liefert der Klappenwert nichts, obwohl die Raste gesetzt
    // ist, zaehlt die Raste — Stufe geteilt durch Rastenzahl, dieselbe Skala
    // wie der LVar (Stufe 5 von 5 = 1.0). Ein lesender Wert hat Vorrang.
    let flaps_position = match (flap_handle_index, flap_num_positions) {
        (Some(idx), Some(num)) if flaps_position < 0.001 && idx > 0 => {
            (idx as f32 / num as f32).clamp(0.0, 1.0)
        }
        _ => flaps_position,
    };

    // A/THR (v0.16.4): nur Profile mit verifizierter State-Quelle.
    //   * A346: `L:AB_AP_ATHR_LIGHT_ON` — FCU-Annunciator-Lampe,
    //     echter Engagement-State (seit v0.16.3 subscribed, bislang
    //     ungemappt).
    //   * Fenix: `L:I_FCU_ATHR` — FCU-Lampe, gemessen 29.09.2026. Die
    //     fruehere Quelle `L:S_FCU_ATHR` ist wie S_FCU_AP1/AP2 (B-008)
    //     nur ein Tastendruck. Der A/THR-Log-Eintrag bleibt wie der
    //     AP-Master debounced (AP_DEBOUNCE_SECS).
    //   * Alle anderen (+ X-Plane): None → kein Log-Eintrag.
    let autothrottle_on = if is_a346 {
        Some(t.a346_athr_light as i32 != 0)
    } else if is_a350 {
        // iniBuilds A350: A/THR-LED (INI_ATHR_LIGHT, HubHop-Output-Preset).
        Some(t.a350_athr_light as i32 != 0)
    } else if is_a380 || is_a330 {
        // A/THR-Lampe der iniBuilds-Familie (HubHop A320/A350; am A380 steht
        // der Name in der LVar-Liste). „Aus“ gilt erst, wenn sie in dieser
        // Sitzung einmal geleuchtet hat, sonst unbekannt.
        anschnall_sperre.ab_einmal_an(OPT_AT_ARM, Some(t.a350_athr_light as i32 != 0))
    } else if is_fenix {
        // Gemessen 29.09.2026 (FenixA320 CFM WF, Pilot 25): A/THR-Lampe
        // `L:I_FCU_ATHR` 1/0/1 (an → aus → an). Die Taste `L:S_FCU_ATHR`
        // ging nicht mit (Tastendruck) — vorher las der Fenix A/THR darum
        // praktisch immer „aus".
        Some(t.fnx_fcu_athr_lampe >= 0.5)
    } else if is_fbw {
        // v0.16.10 (#Premium): FBW `A32NX_AUTOTHRUST_STATUS` (FBW-Doku):
        // 0=off, 1=armed, 2=active. "On" heisst hier AKTIV (>= 2) —
        // armed (1) ist der TOGA-Takeoff-Zustand, in dem die Lever
        // noch manuell stehen; den als "A/THR on" zu loggen waere
        // irrefuehrend.
        //
        // v0.16.10 QS (M4) Defense-in-Depth: Status 0 → None statt
        // Some(false). Auf einem marker-losen Nicht-FBW-A339 (ICAO-
        // Fallback) ist der LVar tot (liest permanent 0.0) — ein
        // hartes Some(false) waere dort ein Phantom-"A/THR OFF" den
        // ganzen Flug. Trade-off: ein echter FBW mit wirklich
        // abgeschaltetem A/THR meldet ebenfalls None (kein OFF-Log) —
        // akzeptiert, None erzeugt nie Spam.
        if t.fbw_athr_status > 0.5 {
            Some(t.fbw_athr_status >= 2.0)
        } else {
            None
        }
    } else if is_md11 {
        // v0.16.10 (#Premium): TFDi MD-11 `L:MD11_ATS_STATE` — Enum
        // undokumentiert, > 0 = ATS engaged (TFDi-Doku-Konvention).
        Some(t.md11_ats_state > 0.5)
    } else if is_ifly {
        // v0.16.11: iFly 737 MAX 8 `L:VC_AT_ARM_LIGHT_VAL` — die
        // A/T-ARM-Lampe am MCP. 737-Semantik (dokumentiert identisch
        // zum PMDG-NG3-AT-ARM, den der pmdg-Mapper als `at_armed`
        // fuehrt): Lampe an = A/T armed ODER engaged, geht nach
        // Disconnect aus. "Armed" als "on" zu werten ist hier die
        // 737-Konvention — anders als beim FBW-AUTOTHRUST_STATUS gibt
        // es keine getrennte Engaged-Quelle.
        Some(t.ifly_at_arm_light != 0.0)
    } else if is_fsl {
        // FSLabs A321 (v0.16.14): A/THR-LED am FCU
        // (`L:VC_GSLD_FCU_ATHR_Brt_Lt`, HubHop-Output) — Helligkeits-
        // LVar, > 10 (FSL_LED_LIT) = leuchtet. Airbus-FCU-Semantik:
        // LED an = A/THR armed ODER active (wie die echte ATHR-Taste);
        // eine getrennte Engaged-Quelle ist nicht katalogisiert.
        Some(fsl_led_lit(t.fsl_athr_light))
    } else if is_contrail_fa50 {
        // Contrail FA50 (v0.17.x Phase 2b): `L:CTL_FA50_AUTOTHROTTLE_ACTIVE`
        // — sauberes 0/1-Flag (Systemseite treibt es echt an/aus).
        Some(t.contrail_autothrottle_active != 0.0)
    } else if is_synaptic_a220 {
        // Synaptic A220 (v1.3.5 #Premium, Feldbefund 31.07.2026): der
        // Standardwert blieb den kompletten Testflug `None` (nie ein
        // einziges Mal gesetzt) — das Addon treibt die generische
        // Autothrottle-SimVar ueberhaupt nicht. `L:A22X AT Master` ist
        // laut Doku der echte Engagement-State, sauberes Bool.
        Some(t.syn_at_master != 0.0)
    } else if is_pmdg737 {
        // Ohne SDK: A/T-ARM-Lampe, wie `at_armed` aus dem SDK.
        Some(t.pmdg737_at_arm != 0.0)
    } else if is_pmdg777 {
        Some(t.pmdg777_at != 0.0)
    } else if is_fss {
        // FSS E-Jet: A/T-Lampe neben den belegten AP-Lampen (Name aus dem
        // Paket, gleiches Schema `FSS_EXX_FGC_LT_*`).
        Some(t.fss_at_lampe != 0.0)
    } else if is_bbs757 {
        // BlueBird 757 `L:BBS_AUTO_THROTTLE` 1 = scharf, 0 = aus
        // (msfs-blind-assist: die Beschriftung folgt ihr, nicht dem Schalter).
        anschnall_sperre.ab_einmal_an(OPT_AT_ARM, Some(t.bbs_auto_throttle != 0.0))
    } else if standard_lampen {
        // Standard-SimVar: A/T scharf, kein Engagement (siehe
        // `autothrottle_is_arm`).
        anschnall_sperre.ab_einmal_an(
            OPT_AT_ARM,
            // iniBuilds A320neo V2/A321LR: A/THR-Lampe (HubHop).
            mit_lampe(t.std_at_arm, is_ini_a32x && t.a350_athr_light != 0.0),
        )
    } else {
        None
    };

    // ALT, Abgleich mit echten Fluegen 22.12.2026 (AP an, ueber 5000 ft):
    // Der Standard `AUTOPILOT ALTITUDE LOCK` fuehrt bei A380 (Horizontalflug
    // 19 % an, Steigen/Sinken 80 %) und A346 (Steigen/Sinken 82 %) in die
    // Irre → deren eigene FCU-Lampe. Fenix (0 % in 359 Fluegen) und FSLabs
    // setzen ihn nie, der MD-11 keinen der vier Modi. Alles gueltig erst ab
    // einmal AN, vorher unbekannt statt „AUS".
    let mut ap_modus = |i: usize, an: bool, riegel: bool| {
        if riegel {
            anschnall_sperre.ab_einmal_an(RIEGEL_MODI + i, Some(an))
        } else {
            Some(an)
        }
    };
    let alt_quelle = if is_a380 {
        t.ini_level_off_lampe != 0.0
    } else if is_a346 {
        t.a346_alt_lampe != 0.0
    } else {
        ap_alt
    };
    // Solange die iniBuilds-Quelle nie etwas gemeldet hat: unbekannt statt aus.
    // A320neo V2/A321LR verraten sich am eigenen AP-Knopf (`INI_ap*_on`).
    let ini_hdg_nav_tot =
        (is_a350 || is_a330 || (is_default_profile && modell_a32x && ini_ap_an)) && !ini_hdg_nav_lebt;
    let autopilot_heading = ap_modus(0, ap_hdg, is_md11).filter(|an| *an || !ini_hdg_nav_tot);
    let autopilot_altitude = ap_modus(1, alt_quelle, is_a380 || is_a346 || is_fenix || is_fsl || is_md11);
    let autopilot_nav = ap_modus(2, ap_nav, is_md11).filter(|an| *an || !ini_hdg_nav_tot);
    let autopilot_approach = ap_modus(3, ap_appr, is_md11);

    // ================================================================
    // v0.16.10 (#Premium): Cockpit-Tiefendaten-Mappings.
    // Alle Zweige strikt profile-gegated — tote LVars lesen auf
    // fremden Aircraft 0.0, ohne Gate entstuenden Phantom-Werte
    // (siehe premium_lvars_do_not_affect_default_profile-Test).
    // PMDG-Premium fliesst NICHT hier, sondern ueber den `pmdg`-
    // Struct-Merge in sim-core (`apply_pmdg_premium_override`).
    // ================================================================

    // FMA-Spalten. FBW: dokumentierte Enums → PFD-Labels. INI: Enum-
    // Belegung unbekannt → Roh-Wert "#{n}" (Decode beim Live-Flug).
    let ini_quer = || fcu_quer(ap_master, ap_appr, t.ini_fcu_hdg_dashed != 0.0, t.ini_track_fpa != 0.0);
    // Fenix und FSLabs: (Kurs gestrichelt, V/S gestrichelt, TRK/FPA, Anflug).
    // Beide Fenster zaehlen erst, wenn sie einmal gestrichelt waren.
    let fcu = if is_fenix {
        Some((t.fnx_fcu_hdg_dashed, t.fnx_fcu_vs_dashed, t.fnx_fcu_track_fpa, ap_appr || t.fnx_fcu_loc_lampe >= 0.5))
    } else if is_fsl {
        Some((t.fsl_fcu_hdg_dashed, t.fsl_fcu_vs_dashed, t.fsl_fcu_track_fpa, ap_appr))
    } else {
        None
    };
    let (fcu_lateral, fcu_vertical) = fcu.map_or((None, None), |(kurs, vs, trk, anflug)| {
        let trk = trk != 0.0;
        (
            anschnall_sperre
                .ab_einmal_an(RIEGEL_FCU_HDG, Some(kurs != 0.0))
                .and_then(|strich| fcu_quer(ap_master, anflug, strich, trk)),
            anschnall_sperre
                .ab_einmal_an(RIEGEL_FCU_VS, Some(vs != 0.0))
                .and_then(|strich| fcu_senkrecht(ap_master, strich, trk)),
        )
    });
    let fma_lateral_mode = if is_fbw {
        fbw_fma_lateral_label(t.fbw_fma_lateral.round() as i32)
    } else if is_a350 {
        ini_a350_label(t.ini_roll_mode, &[(1, "NAV"), (2, "HDG"), (6, "LOC"), (11, "TRK")])
    } else if is_a330 {
        // 2 am A330-200 gemessen (DougMissionControl); die uebrigen Zahlen roh.
        // HDG, TRK und NAV auch aus der FCU, sobald deren Anzeige lebt.
        ini_a350_label(t.ini_roll_mode, &[(2, "HDG")])
            .or_else(|| ini_hdg_nav_lebt.then(ini_quer).flatten())
    } else if is_a380 || is_ini_a32x {
        ini_quer()
    } else if fcu.is_some() {
        fcu_lateral
    } else if is_md11 {
        // Das HDG-Fenster zeigt Striche, sobald das FMS den Kurs fuehrt.
        md11_nav.then(|| "NAV".to_string())
    } else if is_ini {
        raw_enum_label(t.ini_roll_mode)
    } else if is_contrail_fa50 {
        contrail_fma_combined(t.contrail_fma_lat_active, t.contrail_fma_lat_armed, true)
    } else if is_synaptic_a220 {
        synaptic_a220_fma_lateral(t.syn_fg_lnav, t.syn_fg_heading, t.syn_fg_approach)
    } else if is_ifly && !ifly_lampentest {
        // Rangfolge und Woerter wie beim PMDG 737 (`ng3_to_pmdg_state`).
        erste_lampe(&[
            (t.ifly_lnav_lampe, "LNAV"),
            (t.ifly_vor_loc_lampe, "VOR/LOC"),
            (t.ifly_app_lampe, "APP"),
            (t.ifly_hdg_sel_lampe, "HDG SEL"),
        ])
    } else if is_pmdg737 {
        erste_lampe(&[
            (t.pmdg737_lnav, "LNAV"),
            (t.pmdg737_vor_loc, "VOR/LOC"),
            (t.pmdg737_app, "APP"),
            (t.pmdg737_hdg_sel, "HDG SEL"),
        ])
    } else if is_pmdg777 {
        // Rangfolge wie `x777_to_pmdg_state`.
        erste_lampe(&[
            (t.pmdg777_app, "APP"),
            (t.pmdg777_loc, "LOC"),
            (t.pmdg777_lnav, "LNAV"),
            (t.pmdg777_hdg_hold, "HDG HOLD"),
        ])
    } else if is_bbs757 {
        erste_lampe(&[
            (t.bbs_app_lampe, "APP"),
            (t.bbs_loc_lampe, "LOC"),
            (t.bbs_lnav_lampe, "LNAV"),
            (t.bbs_hdg_hold_lampe, "HDG HOLD"),
        ])
    } else {
        None
    };
    let fma_vertical_mode = if is_fbw {
        fbw_fma_vertical_label(t.fbw_fma_vertical.round() as i32)
    } else if is_a350 {
        ini_a350_label(
            t.ini_pitch_mode,
            &[
                (2, "OP CLB"),
                (3, "CLB"),
                (4, "OP DES"),
                (5, "DES"),
                (6, "ALT"),
                (8, "V/S"),
                (9, "ALT*"),
                (11, "FPA"),
                (12, "ALT"),
                (22, "ALT CRZ*"),
            ],
        )
    } else if is_a330 {
        // Circuit Avionics (A330), DougMissionControl.
        ini_a350_label(
            t.ini_fmgs_senkrecht,
            &[(10, "ALT"), (11, "ALT"), (12, "LVL CHG"), (13, "LVL CHG"), (14, "V/S"), (15, "V/S")],
        )
    } else if is_a380 {
        // Beides zusammen, sonst nichts: Bei gefuehrtem V/S strichelt das
        // Fenster, waehrend der Standard an bleibt (Mode-S-Plugin, live).
        fcu_senkrecht(ap_master && t.std_vertical_hold != 0.0, t.ini_fcu_vs_dashed != 0.0, t.ini_track_fpa != 0.0)
    } else if fcu.is_some() {
        fcu_vertical
    } else if is_md11 {
        // Das V/S-Fenster ist nur bei V/S oder FPA beschriftet; 0 kann auch
        // eine noch nicht geschriebene LVar sein.
        (ap_master && t.md11_afs_vs.abs() < 9000.0 && t.md11_afs_vs != 0.0).then(|| "V/S".to_string())
    } else if is_ini {
        raw_enum_label(t.ini_pitch_mode)
    } else if is_contrail_fa50 {
        contrail_fma_combined(
            t.contrail_fma_vert_active,
            t.contrail_fma_vert_armed1,
            false,
        )
    } else if is_synaptic_a220 {
        synaptic_a220_fma_vertical(
            t.syn_fg_altitude,
            t.syn_fg_vnav,
            t.syn_fg_vs,
            t.syn_fg_fpa,
            t.syn_fg_flight_level,
        )
    } else if is_ifly && !ifly_lampentest {
        erste_lampe(&[
            (t.ifly_vnav_lampe, "VNAV"),
            (t.ifly_lvl_chg_lampe, "LVL CHG"),
            (t.ifly_alt_hld_lampe, "ALT HOLD"),
            (t.ifly_vs_lampe, "V/S"),
            (t.ifly_app_lampe, "G/S"),
        ])
    } else if is_pmdg737 {
        // V/S-Lampe: OpenTakeoff (`switch_3951_73X`), nicht in HubHop.
        erste_lampe(&[
            (t.pmdg737_vnav, "VNAV"),
            (t.pmdg737_lvl_chg, "LVL CHG"),
            (t.pmdg737_alt_hold, "ALT HOLD"),
            (t.pmdg737_vs, "V/S"),
        ])
    } else if is_pmdg777 {
        erste_lampe(&[(t.pmdg777_alt_hold, "ALT HOLD")])
    } else if is_bbs757 {
        erste_lampe(&[
            (t.bbs_vnav_lampe, "VNAV"),
            (t.bbs_flch_lampe, "FLCH"),
            (t.bbs_alt_hold_lampe, "ALT HOLD"),
            (t.bbs_vs_lampe, "V/S"),
        ])
    } else {
        None
    };
    let fma_thrust_mode = if is_fbw {
        fbw_fma_thrust_label(t.fbw_athr_mode.round() as i32)
    } else if is_ini {
        raw_enum_label(t.ini_throttle_mode)
    } else if is_md11 {
        (t.md11_ats_state > 0.5 && md11_striche(t.md11_afs_spd)).then(|| "FMS SPD".to_string())
    } else if is_ifly && !ifly_lampentest {
        erste_lampe(&[(t.ifly_n1_lampe, "N1"), (t.ifly_speed_lampe, "SPD")])
    } else if is_bbs757 {
        erste_lampe(&[(t.bbs_thr_lampe, "THR"), (t.bbs_spd_lampe, "SPD")])
    } else {
        None
    };

    // Aircraft-eigene Flugphase. FBW: FWC-Enum dokumentiert. A346:
    // FMGC-Phase-Enum, Decode beim ersten Live-Flug → "#{n}".
    // v0.19.4: die flugzeug-eigene FWC-Phase — NUR fuer die A346 (ToLiss), und
    // nur, weil ihre Nummerierung an einem vollstaendigen echten Flug belegt ist
    // (DLH367 KCLT->EDDM, 2026-07-13).
    //
    // Die FBW A32NX bleibt bewusst stumm: sie meldet je nach Addon-Version ZEHN
    // oder ZWOELF Werte, und unsere alte Tabelle war deshalb ab Wert 3 um eine
    // Position verschoben — "APPROACH" stand 65 Minuten lang im Reiseflug,
    // "TOUCHDOWN" erschien in 800 ft Hoehe. Eine falsche Beschriftung ist
    // schlechter als gar keine.
    let flight_phase_aircraft = if is_a346 {
        a346_fwc_phase_label(t.a346_flight_phase.round() as i32)
    } else if is_synaptic_a220 {
        // `L:A22X Flight Stage` — Doku listet die Werte "Hangar, Taxi,
        // Apron, Runway, Climb, Cruise, Approach, Final" nur als
        // Namensliste OHNE Indizes (gleiche Unsicherheit wie beim
        // Autobrake oben). Roh-Wert "#{n}" statt geraten — anders als
        // FBW oben (die bewusst ganz stumm bleibt, weil sie schon
        // FALSCH BESCHRIFTETE Werte auslieferte) haben wir hier noch
        // gar kein Label geraten, also ist Rohwert-Durchreichen sicher
        // (info-only, treibt nie unsere Phasen-FSM). Decode beim
        // ersten Live-Flug.
        raw_enum_label(t.syn_flight_stage)
    } else {
        None
    };

    // V-Speeds + FLEX: 0 = noch nicht im FMS eingegeben → None.
    let v1_kt = if is_fenix {
        positive_f64_or_none(t.fnx_perf_v1)
    } else if is_ini {
        positive_f64_or_none(t.ini_v1)
    } else if is_md11 {
        positive_f64_or_none(t.md11_v1)
    } else {
        None
    };
    let vr_kt = if is_fenix {
        positive_f64_or_none(t.fnx_perf_vr)
    } else if is_ini {
        positive_f64_or_none(t.ini_vr)
    } else if is_md11 {
        positive_f64_or_none(t.md11_vr)
    } else if is_synaptic_a220 {
        // v1.7.x: `L:FMS_VR_PERF` fuellt das EFB beim "Send to PERF".
        // Nutzt der Pilot die Uebergabe nicht, bleibt der Wert 0 und
        // `positive_f64_or_none` macht daraus ehrlich None.
        positive_f64_or_none(t.syn_vr)
    } else {
        None
    };
    let v2_kt = if is_fenix {
        positive_f64_or_none(t.fnx_perf_v2)
    } else if is_fbw {
        positive_f64_or_none(t.fbw_vspeeds_v2)
    } else if is_ini {
        positive_f64_or_none(t.ini_v2)
    } else if is_md11 {
        positive_f64_or_none(t.md11_v2)
    } else {
        None
    };
    let vapp_kt = if is_fbw {
        positive_f64_or_none(t.fbw_vspeeds_vapp)
    } else if is_ini {
        positive_f64_or_none(t.ini_vapp)
    } else if is_synaptic_a220 {
        // v1.7.x (#a220-vollausbau): der A220 teilt mit den echten
        // iniBuilds-Mustern nur die EFB-Codebasis — und aus der genau
        // diese eine Variable. Sie schliesst die Luecke, wegen der
        // `landing_vref_deviation_kt` bei ALLEN BCS3-Fluegen leer blieb
        // (Flottenauswertung 16.08.2026, 38 Fluege).
        positive_f64_or_none(t.syn_vapp)
    } else {
        None
    };
    let vls_kt = if is_fbw {
        positive_f64_or_none(t.fbw_vspeeds_vls)
    } else if is_ini {
        positive_f64_or_none(t.ini_vls)
    } else {
        None
    };
    // VREF: INI-Familie (beim A350 gemessen gleich der VLS der aktuellen
    // Klappen — Airbus-Bezug) inkl. A380, dessen `INI_`-LVars dieselbe
    // Familie sind (06.10.2026: 16 Fluege ohne Wert, weil `is_ini` ihn
    // ausschloss); FSS E-Jets ueber die PFD-Marke. PMDG via pmdg-Merge.
    let vref_kt = if is_ini || is_a380 {
        positive_f64_or_none(t.ini_vref)
    } else if is_fss {
        positive_f64_or_none(t.fss_vref)
    } else {
        None
    };
    let flex_temp_c = if is_fenix {
        // > 0 heisst FLEX eingegeben; das Gate-Label (thrust_gate)
        // bleibt beim Fenix trotzdem None — nur die INI-Familie
        // liefert die Lever-Gate-Flags.
        positive_f64_or_none(t.fnx_perf_flex)
    } else if is_ini {
        positive_f64_or_none(t.ini_flex_temp)
    } else if is_synaptic_a220 {
        positive_f64_or_none(t.syn_flex_temp)
    } else {
        None
    };

    // Thrust-Lever-Gate (nur INI): Prioritaet TOGA > FLX/MCT > CL —
    // bei (theoretisch) mehreren gesetzten Flags gewinnt das hoechste.
    let thrust_gate = if is_ini {
        if t.ini_lever_toga != 0.0 {
            Some("TOGA".to_string())
        } else if t.ini_lever_flex_mct != 0.0 {
            Some("FLX/MCT".to_string())
        } else if t.ini_lever_cl != 0.0 {
            Some("CL".to_string())
        } else {
            None
        }
    } else {
        None
    };

    // Master Caution / Warning — echte Annunciator-Lampen-LVars.
    // (Fenix-Engine-Fire ist subscribed, aber bewusst ungemappt: ein
    // Fire zieht ohnehin das Master Warning.)
    let master_caution = if is_fenix {
        Some(t.fnx_master_caution != 0.0)
    } else if is_ini || is_a380 {
        // A380: derselbe Name im Paket (22.12.2026).
        Some(t.ini_master_caution != 0.0)
    } else if is_fbw && !is_headwind_a339 {
        // FBW-Doku `A32NX_MASTER_CAUTION` 0/1.
        Some(t.fbw_master_caution != 0.0)
    } else if is_md11 {
        Some(t.md11_master_caution != 0.0)
    } else if is_ms_atr {
        // Titel allein ist kein Beleg fuer genau dieses Add-on → erst ab einmal AN.
        anschnall_sperre.ab_einmal_an(OPT_MASTER_CAUTION, Some(t.msatr_master_caution != 0.0))
    } else if is_a330 {
        // Lampenname der iniBuilds-Familie (HubHop A320); am A330 nicht
        // gemessen → erst ab einmal AN. Ebenso BlueBird 757 und FSS.
        anschnall_sperre.ab_einmal_an(OPT_MASTER_CAUTION, Some(t.ini_master_caution != 0.0))
    } else if is_bbs757 {
        anschnall_sperre.ab_einmal_an(OPT_MASTER_CAUTION, Some(t.bbs_master_caution != 0.0))
    } else if is_fss {
        anschnall_sperre.ab_einmal_an(OPT_MASTER_CAUTION, Some(t.fss_master_caut != 0.0))
    } else if is_pmdg737 {
        Some(t.pmdg737_master_caution != 0.0)
    } else if is_pmdg777 {
        Some(t.pmdg777_master_caution != 0.0)
    } else if is_a346 {
        Some(t.a346_master_caution_light != 0.0)
    } else if is_ifly {
        // v1.5.4: iFly `L:VC_Master_Caution_Light_1_LIGHT_VAL` (Capt-Lampe, EMISSIVE).
        Some(t.ifly_master_caution_light != 0.0)
    } else if is_fsl {
        // v0.16.20: `VC_GSLD_CP_Caution_Button_BOT` — Skript `0 !=`=aktiv.
        Some(t.fsl_master_caution != 0.0)
    } else if is_synaptic_a220 {
        // `L:A22X Caution PBA` — sauberes Bool laut Doku ("whether the
        // master caution annunciator is illuminated").
        Some(t.syn_caution_pba != 0.0)
    } else if standard_lampen {
        anschnall_sperre
            .ab_einmal_an(OPT_MASTER_CAUTION, mit_lampe(t.std_master_caution, is_ini_a32x && t.ini_master_caution != 0.0))
    } else {
        None
    };
    let master_warning = if is_fenix {
        Some(t.fnx_master_warning != 0.0)
    } else if is_ini || is_a380 {
        // A380: derselbe Name im Paket (22.12.2026).
        Some(t.ini_master_warning != 0.0)
    } else if is_fbw && !is_headwind_a339 {
        // FBW-Doku `A32NX_MASTER_WARNING` 0/1.
        Some(t.fbw_master_warning != 0.0)
    } else if is_md11 {
        Some(t.md11_master_warning != 0.0)
    } else if is_ms_atr {
        anschnall_sperre.ab_einmal_an(OPT_MASTER_WARNING, Some(t.msatr_master_warning != 0.0))
    } else if is_a330 {
        // Lampenname der iniBuilds-Familie (HubHop A320); am A330 nicht
        // gemessen → erst ab einmal AN. Ebenso BlueBird 757 und FSS.
        anschnall_sperre.ab_einmal_an(OPT_MASTER_WARNING, Some(t.ini_master_warning != 0.0))
    } else if is_bbs757 {
        anschnall_sperre.ab_einmal_an(OPT_MASTER_WARNING, Some(t.bbs_master_warning != 0.0))
    } else if is_fss {
        anschnall_sperre.ab_einmal_an(OPT_MASTER_WARNING, Some(t.fss_master_warn != 0.0))
    } else if is_pmdg737 {
        Some(t.pmdg737_fire_warn != 0.0)
    } else if is_pmdg777 {
        Some(t.pmdg777_master_warning != 0.0)
    } else if is_a346 {
        Some(t.a346_master_warning_light != 0.0)
    } else if is_ifly {
        // v0.16.11: die 737 hat KEINE MASTER-WARNING-Lampe — die rote
        // Master-Klasse ist die FIRE-WARN-Lampe (`L:VC_Fire_Warning_
        // Light_1_VAL`, Capt-Seite). Gleiche Konvention wie der
        // PMDG-Mapper (dort speist fire_warn → master_warning).
        Some(t.ifly_fire_warning_light != 0.0)
    } else if is_fsl {
        // v0.16.20: `VC_GSLD_CP_Warning_Button_BOT` (rote Master-Lampe,
        // Skript `0 !=`=aktiv) ODER eine Triebwerks-Feuer-Lampe
        // (`VC_PED_ENGFIRE_{1,2}_LT_TOP` — Feuer ist eine rote
        // Master-Klasse-Bedingung).
        Some(t.fsl_master_warning != 0.0 || t.fsl_engfire1_lt != 0.0 || t.fsl_engfire2_lt != 0.0)
    } else if is_contrail_fa50 {
        // Contrail FA50 (v0.17.x Phase 2b): die 3 Triebwerks-Feuerlampen
        // (`L:CTL_FA50_LIGHT_WARN_FIRE_ENG{1,2,3}`) sind die rote
        // Master-Warning-Klasse (Trijet — 3 Triebwerke). Konvention wie
        // iFly/FSLabs/PMDG (Fire → master_warning). Eine separate amber
        // Master-CAUTION-Quelle ist nicht eindeutig als einzelne LVar
        // identifiziert → master_caution bleibt None (kein Raten).
        Some(
            t.contrail_fire_eng1 != 0.0
                || t.contrail_fire_eng2 != 0.0
                || t.contrail_fire_eng3 != 0.0,
        )
    } else if is_synaptic_a220 {
        // `L:A22X Warning PBA` — sauberes Bool laut Doku ("whether the
        // master warning annunciator is illuminated").
        Some(t.syn_warning_pba != 0.0)
    } else if standard_lampen {
        anschnall_sperre
            .ab_einmal_an(OPT_MASTER_WARNING, mit_lampe(t.std_master_warning, is_ini_a32x && t.ini_master_warning != 0.0))
    } else {
        None
    };

    // Kabinenhoehen-Warnung: hier liefert sie nur das iFly-Profil
    // nativ (`L:VC_WARNING_LIGHT_CABIN_ALTITUDE_L_LIGHT_VAL`, linke Lampe, EMISSIVE);
    // PMDG kommt weiter ueber den pmdg-Struct-Merge.
    let cabin_altitude_warning = if is_ifly {
        Some(t.ifly_cabin_alt_warning_light != 0.0)
    } else {
        None
    };

    // FCU-managed-Dots. A346-Besonderheit: die FCU hat kein eigenes
    // ALT-Dot — `TLS_FCU_VS_MANAGED` (V/S-Fenster managed = FMGC
    // fuehrt das vertikale Profil) ist die naechstliegende
    // APPROXIMATION fuer managed_altitude.
    let managed_speed = if is_fenix {
        Some(t.fnx_fcu_spd_managed != 0.0)
    } else if is_fbw {
        Some(t.fbw_fcu_spd_dot != 0.0)
    } else if is_a346 {
        Some(t.a346_fcu_spd_managed != 0.0)
    } else if is_fsl {
        // FSLabs A321 (v0.16.14): `L:FSL_FCU_*_MANAGED` (HubHop) —
        // echte managed-Dot-Flags der FCU-Fenster (hier hat FSL,
        // anders als die A346, auch ein dediziertes ALT-Flag).
        Some(t.fsl_fcu_spd_managed != 0.0)
    } else {
        None
    };
    let managed_heading = if is_fenix {
        Some(t.fnx_fcu_hdg_managed != 0.0)
    } else if is_fbw {
        Some(t.fbw_fcu_hdg_dot != 0.0)
    } else if is_a346 {
        Some(t.a346_fcu_hdg_managed != 0.0)
    } else if is_fsl {
        Some(t.fsl_fcu_hdg_managed != 0.0)
    } else {
        None
    };
    let managed_altitude = if is_fenix {
        Some(t.fnx_fcu_alt_managed != 0.0)
    } else if is_fbw {
        Some(t.fbw_fcu_alt_managed != 0.0)
    } else if is_a346 {
        Some(t.a346_fcu_vs_managed != 0.0)
    } else if is_fsl {
        Some(t.fsl_fcu_alt_managed != 0.0)
    } else {
        None
    };

    // Reverser: A346 + iFly liefern Ratio-/Animations-LVars (PMDG via
    // pmdg-Merge). > 0.05 filtert Idle-Jitter der 4 A346-Ratios.
    let reverser_deployed = if is_a346 {
        Some(
            t.a346_eng1_rev_ratio > 0.05
                || t.a346_eng2_rev_ratio > 0.05
                || t.a346_eng3_rev_ratio > 0.05
                || t.a346_eng4_rev_ratio > 0.05,
        )
    } else if is_ifly {
        // v0.16.11: iFly `L:Animation_Engine_{1,2}_Reverser_VAL` —
        // analoge 0..1-Reverser-Stellung (Animations-LVar). > 0.1
        // filtert Stowed-Jitter und zaehlt erst echtes Ausfahren.
        Some(t.ifly_eng1_reverser > 0.1 || t.ifly_eng2_reverser > 0.1)
    } else if is_synaptic_a220 {
        // v1.7.x: `L:A22X Engine {1,2} Reverser` — 0..1-Stellung, im
        // Paket ueber die Animation `ENG_#SIDE#_REV` (ANIM_LENGTH 100)
        // belegt. Gleiche Jitter-Schwelle wie beim iFly.
        Some(t.syn_eng1_reverser > 0.1 || t.syn_eng2_reverser > 0.1)
    } else {
        // Standardprofil: Stellung laut Flugmodell, ab 10 % ausgefahren.
        t.std_umkehrschub
            .iter()
            .flatten()
            .map(|v| *v > 10.0)
            .reduce(|a, b| a || b)
    };

    // v1.7.x (#a220-vollausbau): Startkonfigurations-Alarm des A220.
    // Das Muster hat keinen Sammel-SimVar dafuer — der Warnrechner ruft
    // stattdessen je Ursache ein eigenes Aural aus (Doku: Bool, "aural
    // is currently playing"). Fuer uns zaehlt nur, DASS einer laeuft.
    // Bewusst ohne Ursachen-Aufschluesselung: `takeoff_config_warning`
    // ist ein Bool, und eine erfundene Rangfolge waere nicht belegbar.
    //
    // WARUM `Some(true)` ODER `None` — und NIE `Some(false)` (QS-Befund
    // des unabhaengigen Reviews): ein Aural-LVar ist nur im Moment des
    // Rufs 1. Liest er 0, heisst das ENTWEDER "kein Alarm" ODER
    // "SimConnect hat den Kanal abgelehnt" (aeltere Paketversion) — der
    // Parser laesst ein fehlendes Feld auf seinem Default 0.0 stehen,
    // beide Faelle sehen identisch aus. `Some(false)` waere damit eine
    // belegte Entwarnung fuer einen Zustand, den wir nicht kennen; bei
    // einem Warnfeld ist das die falsche Richtung zu irren. `None`
    // heisst ehrlich "wir wissen es nicht".
    //
    // Das kostet nachweislich nichts: der Client loggt nur den Wechsel
    // NACH true ("TAKEOFF CONFIG warning"); das Zuruecknehmen ist dort
    // ausdruecklich kein Logeintrag ("pilot fixed it" doesn't warrant a
    // log line). Zeigt der erste echte A220-Flug, dass die Kanaele
    // ankommen, kann man auf `Some(bool)` hochstufen — dann ist das
    // belegt statt angenommen.
    let takeoff_config_warning = if is_synaptic_a220
        && (t.syn_aural_cfg_flaps != 0.0
            || t.syn_aural_cfg_spoilers != 0.0
            || t.syn_aural_cfg_trim != 0.0
            || t.syn_aural_cfg_brakes != 0.0
            || t.syn_aural_cfg_thrust_lever != 0.0
            || t.syn_aural_cfg_sidestick != 0.0
            || t.syn_aural_cfg_autopilot != 0.0
            || t.syn_aural_cfg_autothrottle != 0.0)
    {
        Some(true)
    } else {
        None
    };

    // v1.7.x: TAWS-Gleitwegabweichung. Der A220 meldet sie als
    // laufenden "GLIDESLOPE"-Ruf — semantisch dasselbe, was PMDG als
    // `below_gs_alert` liefert. Gleiche Some(true)/None-Regel wie beim
    // Startkonfigurations-Alarm darueber, aus demselben Grund.
    let below_gs_alert = if is_synaptic_a220 && t.syn_aural_glideslope != 0.0 {
        Some(true)
    } else {
        None
    };

    // Ground-Spoiler aktiv (FBW + INI + iFly; A346 hat keinen direkten
    // Active-Flag — nur den Lever, der bleibt ungemappt).
    let ground_spoilers_active = if is_fbw {
        Some(t.fbw_ground_spoilers_active != 0.0)
    } else if is_ini {
        Some(t.ini_ground_spoilers != 0.0)
    } else if is_ifly {
        // v1.5.4: iFly `L:VC_FLTCTRL_LIGHT_SPEEDBRAKES_EXTENDED_LIGHT_VAL`
        // — die Lampe leuchtet bei JEDER ausgefahrenen Speedbrake,
        // auch in der Luft (dort ist das Flight-Spoiler, kein Ground-
        // Spoiler). Deshalb NUR am Boden als "Ground-Spoiler aktiv"
        // werten; in der Luft bleibt das Feld ehrlich false.
        Some(t.on_ground && t.ifly_speedbrakes_extended_light != 0.0)
    } else {
        // A220: bewusst KEINE Ableitung aus dem Hebel — siehe
        // Begruendung an `L:A22X Spoiler Lever` in TELEMETRY_FIELDS.
        None
    };

    // Spoilers HANDLE: KEIN FSL-Override (Review-Fund v0.16.20).
    // Frueher ueberschrieb das FSL-Profil `spoilers_handle_position`
    // mit einer aus `VC_PED_SPD_BRK_LEVER` erfundenen `/50`-Skala. Das
    // war FALSCH und ein Rollout-Scoring-Regress: FSL TREIBT die
    // Standard-SimVar `SPOILERS HANDLE POSITION` KORREKT (Peters Log:
    // 0.0 im Final → 1.0 beim Touchdown-Rollout). Der LVar kennt nur
    // 0=eingefahren / 10=armed (KEINEN deployed-Bereich), taugt also
    // nicht als Handle-Quelle. Also: Standard-SimVar unveraendert
    // durchreichen wie bei jedem anderen Aircraft.
    let spoilers_handle_position = t.spoilers_handle_position as f32;
    // Spoilers ARMED: Standard-SimVar ODER Profil-LVar — jede Quelle
    // genuegt, kein Regress fuer Aircraft mit funktionierendem
    // Standard.
    //
    // v0.16.21: FSLabs hat KEINEN Lever-basierten Override mehr. Der
    // v0.16.20-Versuch las `VC_PED_SPD_BRK_LEVER` 5..=15 als armed —
    // dieses Fenster faengt aber die NEUTRALE Lever-Stellung, sodass
    // `spoilers_armed` den GANZEN Flug True las (Live-Befund: 985/985
    // airborne-Samples). Kosmetisch (kein FSM/Scoring-Einfluss), aber
    // falsch — also faellt FSL auf die Standard-SimVar zurueck wie
    // jedes andere Aircraft ohne eigenes ARMED-LVar.
    //
    // Audit 26.09.2026: `Option` statt `bool` — Muster OHNE armierbare
    // Spoiler bzw. ohne dokumentierten ARM-Zustand liefern None, damit das
    // Bordbuch "nicht messbar" statt "aus" zeigt (Phenom: hat keine;
    // Synaptic A220: die Doku kennt keinen ARM-Zustand).
    // FSS E-Jets: keine ARMED-LVar im Paket → None.
    let spoilers_armed: Option<bool> = if is_synaptic_a220 || is_fsr_phenom || is_fss {
        None
    } else if is_fbw {
        Some(t.spoilers_armed || t.fbw_spoilers_armed != 0.0)
    } else if is_a346 {
        Some(t.spoilers_armed || t.a346_spoiler_lever_armed != 0.0)
    } else if is_fenix {
        // Fenix `L:A_FC_SPEEDBRAKE` (HubHop + StableApproach + flight-
        // fabric uebereinstimmend): 0=ARMED 1=RET 2=1/2 3=FULL, stufenlos
        // dazwischen. Die Standard-SimVar war auf allen 76 Fenix-Anfluegen
        // des Audits false.
        Some(t.spoilers_armed || t.fnx_speedbrake_handle < 0.5)
    } else if is_a350 || is_a330 || is_a380 {
        // iniBuilds `L:INI_SPOILERS_ARMED` 1 = armiert (A330 gemessen
        // 26.09.2026: 0/1). A380: am 28.09.2026 mit „Flugzeug vermessen"
        // bestätigt (Hebel ein/ARMED/ein → 0/1/0). Am 26.09. schien er
        // unlesbar, weil das damalige Werkzeug L:-Variablen nur über die
        // MobiFlight-Liste sah, in der die iniBuilds-Namen fehlen; Input-Event
        // und Standard-SimVar bleiben beim A380 tatsächlich stumm.
        Some(t.spoilers_armed || t.ini_spoilers_armed != 0.0)
    } else if is_pmdg737 {
        // PMDG 737 ohne SDK: `L:switch_343_73X` > 0 = ARMED (HubHop-
        // Output "Speedbrake Armed"). Mit SDK ersetzt der Adapter-Merge.
        Some(t.spoilers_armed || t.pmdg737_speedbrake_arm_sw > 0.0)
    } else if is_pmdg777 {
        // PMDG 777 ohne SDK: `L:switch_498_a` 0=RET, 200=ARMED, darueber
        // ausgefahren (HubHop-Input "Spoiler Arm Toggle" prueft `200 !=`).
        Some(t.spoilers_armed || (t.pmdg777_speedbrake_lever_sw - 200.0).abs() < 5.0)
    } else if is_ifly {
        // iFly `L:VC_Spoiler_Lever_VAL` 0..224: 0=DOWN, 35=ARMED (SDK:537
        // "0: DOWN 35: ARMED", Paket :21546). ARMED = Hebel in der Raste
        // 30..=40, darueber ist die Bremse ausgefahren.
        Some(t.spoilers_armed || (30.0..=40.0).contains(&t.ifly_spoiler_lever))
    } else if is_md11 {
        // TFDi MD-11 (Paket FootPedestalLower.xml:53): `L:MD11_SPDBRK_HANDLE`
        // 1 und `L:MD11_SPDBRK_RNG` 0 = ARMED; HANDLE 2 = ausgefahren.
        let handle = t.md11_spdbrk_handle.round();
        let armed = (t.md11_spdbrk_handle - 1.0).abs() < 0.25 && t.md11_spdbrk_rng.abs() < 0.01;
        Some(armed || (t.spoilers_armed && handle != 2.0))
    } else {
        Some(t.spoilers_armed)
    };

    // v0.16.20: FSL-Transponder-Modus. `VC_PED_ATCXPDR_MODE_SWITCH` —
    // Skript `/10` → 0=STBY, 1=TA, 2=TARA (Rohwert 0/10/20). Auf das
    // Panel-Label gemappt (None, wenn kein FSL-Profil).
    // Review-Fund v0.16.20: gegated auf den XPDR-ON/OFF-Schalter
    // (`VC_PED_ATCXPDR_ON_OFF_Switch`, Skript `/10` → 0=OFF, 1=AUTO,
    // 2=ON). Bei OFF (Rohwert 0) liefert der MODE-Switch kein
    // sinnvolles Label → None statt eines erfundenen STBY.
    // Audit 26.09.2026: weitere Muster mit belegtem Transponder-Wahlschalter,
    // Vokabular jeweils das von `pmdg_xpdr_mode_label`.
    let xpdr_mode_label = if is_bbs757 {
        // BlueBird 757 `L:B757_PED_TCAS_MODE_KNOB` 0=STBY 1=ALT RPTG OFF
        // 2=XPNDR 3=TA ONLY 4=TA/RA — Beschriftung wie beim 737-Knopf.
        match t.bbs_tcas_mode_knob.round() as i64 {
            0 => Some("STBY".to_string()),
            1 => Some("ALT-OFF".to_string()),
            2 => Some("XPNDR".to_string()),
            3 => Some("TA".to_string()),
            4 => Some("TA-RA".to_string()),
            _ => None,
        }
    } else if is_fenix {
        airbus_xpdr_mode_label(t.fnx_xpdr_operation, t.fnx_xpdr_mode)
    } else if is_a346 {
        airbus_xpdr_mode_label(t.a346_xpdr_stby_auto_on, t.a346_xpdr_tcas_mode)
    } else if is_md11 {
        // `L:md11_ped_xpndr_mode_kb` 0=STBY 1=XPNDR 2=TA ONLY 3=TA/RA —
        // HubHop, bestaetigt durch das Paket (AftFootPedestal.xml:2015).
        match t.md11_xpdr_mode_kb.round() as i64 {
            0 => Some("STBY".to_string()),
            1 => Some("XPNDR".to_string()),
            2 => Some("TA".to_string()),
            3 => Some("TA-RA".to_string()),
            _ => None,
        }
    } else if is_a330 {
        // iniBuilds A330, gemessen 26.09.2026: ATC-Wahlschalter
        // `L:INI_TCAS_STBY_STATE` 0=STBY 1=AUTO 2=ON und TCAS
        // `L:INI_tcas_mode_pedestal` 0=STBY 1=TA 2=TA-RA — ANDERS als bei der
        // A350 (dort 2=TA/RA 3=TA). Genau die Belegung von
        // `airbus_xpdr_mode_label`. Unbekannte Werte → Standard-Rueckfall.
        airbus_xpdr_mode_label(t.ini_tcas_stby_state, t.ini_tcas_mode)
    } else if is_a350 {
        // `L:INI_tcas_mode_pedestal` 3=TA ONLY 2=TA/RA (Paket
        // A350_Interior.behavior.xml). Gemessen 28.09.2026 mit „Flugzeug
        // vermessen“ (A350-1000, Pilot Thorben2406): die 0 steht bei STBY
        // UND bei ALT/XPNDR ohne TCAS — frueher hiess 0 immer „STBY“, ein
        // Start mit ALT ohne TCAS lief so als „Transponder STBY“. Der
        // Standard `TRANSPONDER STATE:1` trennt beides (gemessen STBY=1,
        // an=5). Ohne ihn keine Aussage statt eines geratenen STBY.
        match t.ini_tcas_mode.round() as i64 {
            0 => match t.std_transponder_state.map(|v| v.round() as i64) {
                Some(0) | Some(1) => Some("STBY".to_string()),
                Some(_) => Some("ALT".to_string()),
                None => None,
            },
            2 => Some("TA-RA".to_string()),
            3 => Some("TA".to_string()),
            _ => None,
        }
    } else if is_pmdg737 || is_pmdg777 {
        // PMDG ohne SDK: 0/10/20/30/40 = SDK-Byte `XPDR_ModeSel` × 10
        // (HubHop). Mit SDK ersetzt der Adapter-Merge.
        let roh = if is_pmdg737 {
            t.pmdg737_xpdr_mode_sw
        } else {
            t.pmdg777_xpdr_mode_sw
        };
        pmdg_lvar_raste(roh, 10.0)
            .map(crate::pmdg::pmdg_xpdr_mode_label)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
    } else if is_fsl {
        let on_off = (t.fsl_xpdr_on_off_switch / 10.0).round() as i32;
        if on_off == 0 {
            None // Transponder AUS → kein Modus-Label
        } else {
            let mode = (t.fsl_xpdr_mode_switch / 10.0).round() as i32;
            Some(
                match mode {
                    0 => "STBY",
                    1 => "TA",
                    2 => "TA-RA",
                    _ => "STBY",
                }
                .to_string(),
            )
        }
    } else if is_ifly {
        // iFly `L:VC_Transponder_Mode_SW_VAL` 0=ALT OFF 10=XPNDR 20=TA ONLY
        // 30=TA/RA (SDK_Defines.h:718, Paket iFly737Max_INTERIOR.xml:19898).
        match lvar_raste_zehner(t.ifly_xpdr_mode_sw) {
            Some(0) => Some("ALT-OFF".to_string()),
            Some(1) => Some("XPNDR".to_string()),
            Some(2) => Some("TA".to_string()),
            Some(3) => Some("TA-RA".to_string()),
            _ => None,
        }
    } else if is_contrail_fa50 {
        // Contrail FA50, gemessen 28.09.2026 (Michael K, eine Messung): der
        // Standard `TRANSPONDER STATE:1` trennt STBY (1) und ALT (4), TCAS
        // steht nur im Drehknopf `B:PDSTL_KNOB_MODE_SELECTOR` —
        // STBY=0, TA/RA=1, TA=2, ALT=3.
        match t.std_transponder_state.map(|v| v.round() as i64) {
            None => None,
            Some(0) => Some("OFF".to_string()),
            Some(1) => Some("STBY".to_string()),
            Some(z) => match b_wert(&t, "PDSTL_KNOB_MODE_SELECTOR").map(|v| v.round() as i64) {
                Some(1) => Some("TA-RA".to_string()),
                Some(2) => Some("TA".to_string()),
                _ => match z {
                    3 => Some("ON".to_string()),
                    4 => Some("ALT".to_string()),
                    5 => Some("GND".to_string()),
                    _ => None,
                },
            },
        }
    } else if fbw_a32nx_gemessen {
        // FBW A32NX, gemessen 28.09.2026 (Thorben): der Standard
        // `TRANSPONDER STATE:1` geht mit (STBY=1, ALT=4, AUTO am Boden=5),
        // TCAS steht nur in `L:A32NX_SWITCH_TCAS_POSITION` (0=STBY 1=TA
        // 2=TA/RA). Frueher bekam der A32NX gar kein Label (Rueckfall nur
        // fuer Default-Profil und A380X).
        match t.std_transponder_state.map(|v| v.round() as i64) {
            None => None,
            Some(0) => Some("OFF".to_string()),
            Some(1) => Some("STBY".to_string()),
            Some(z) => match t.fbw_tcas_position.round() as i64 {
                1 => Some("TA".to_string()),
                2 => Some("TA-RA".to_string()),
                _ => match z {
                    3 => Some("ON".to_string()),
                    4 => Some("ALT".to_string()),
                    5 => Some("GND".to_string()),
                    _ => None,
                },
            },
        }
    } else {
        None
    }
    .or_else(|| {
        // Rueckfall Standard-SimVar `TRANSPONDER STATE:1` (SDK-Enum 0=Off
        // 1=Standby 2=Test 3=On 4=Alt 5=Ground) — nur Default-Profil und
        // FBW A380X, und nur ohne Add-on-Label.
        if !standard_transponder_bedient {
            return None;
        }
        let v = t.std_transponder_state?;
        let label = match v.round() as i64 {
            0 => "OFF",
            1 => "STBY",
            2 => "TEST",
            // SDK: 3 = "On" = sendet OHNE Hoehe (Mode A). Nicht „XPNDR" — das
            // heisst bei PMDG/Airbus/iFly „mit Hoehe" (Bordbuch, 26.09.2026).
            3 => "ON",
            4 => "ALT",
            5 => "GND",
            _ => return None,
        };
        Some(label.to_string())
    });

    // Baro STD (Fenix: EFIS1-Schalterstellung; FSL v0.16.20:
    // `FSL_EFIS_CPT_BARO_STD` !=0 = STD-Fenster gewaehlt).
    let baro_std = if is_fenix {
        Some(t.fnx_baro_std != 0.0)
    } else if is_fsl {
        Some(t.fsl_baro_std != 0.0)
    } else if is_default_profile {
        anschnall_sperre.ab_einmal_an(RIEGEL_BARO_STD, Some(t.asobo_baro_std != 0.0))
    } else {
        None
    };

    // eng_n1_pct: generisches N1-Array ueber die Standard-SimVars
    // `TURB ENG N1:1..4` (alle Aircraft). Engine-Count-Heuristik:
    // hoechster Index, dessen Combustion (plain ODER EX1) an ist
    // ODER dessen normalisiertes N1 > 5 % liegt — das Praefix 1..k
    // bleibt positionserhaltend (Single-Engine-Taxi auf Engine 2
    // liefert [0, n1_2], nicht [n1_2]). Alles aus → None. N1 kommt
    // in Prozent (angeforderte Einheit, siehe TELEMETRY_FIELDS).
    // MD-11-Ausnahme: display-exakte `MD11_ENG1..3_N1`-LVars
    // bevorzugen, sobald irgendeine > 0 liest; sonst Standard-Pfad.
    // v0.16.10 QS (Minor 9): zusaetzlich max(N1) >= 5 % verlangt —
    // Addons mit toten N1-SimVars aber lebenden Combustion-Bits
    // lieferten sonst ein Bogus-Array aus Nullen ([0.0, 0.0]).
    // Idle-N1 liegt bei ~20 %, das Gate kostet keine echten Werte.
    let eng_n1_pct: Option<Vec<f64>> = {
        let alive = |n1: &[f64]| n1.iter().cloned().fold(0.0_f64, f64::max) >= 5.0;
        let md11_n1 = if is_md11 {
            let n1 = [t.md11_eng1_n1, t.md11_eng2_n1, t.md11_eng3_n1];
            if alive(&n1) {
                Some(n1.to_vec())
            } else {
                None
            }
        } else {
            None
        };
        md11_n1.or_else(|| {
            let n1 = [t.n1_pct_1, t.n1_pct_2, t.n1_pct_3, t.n1_pct_4];
            let combustion = [
                t.eng1_firing || t.eng1_combustion_ex1,
                t.eng2_firing || t.eng2_combustion_ex1,
                t.eng3_firing || t.eng3_combustion_ex1,
                t.eng4_firing || t.eng4_combustion_ex1,
            ];
            let k = (0..4)
                .filter(|&i| combustion[i] || n1[i] > 5.0)
                .map(|i| i + 1)
                .max()
                .unwrap_or(0);
            if k == 0 || !alive(&n1[..k]) {
                None
            } else {
                Some(n1[..k].to_vec())
            }
        })
    };

    // Audit 26.09.2026, Teil B: Rohwerte unklar belegter Schalter je Profil
    // plus die drei Standard-SimVars und der aircraft.cfg-Pfad. Nicht
    // gedeutet — nur fuers Flug-Log, damit echte Fluege die Belegung
    // klaeren. Der Streamer schreibt sie nur bei Aenderung
    // (`SimSnapshot::cockpit_rohwerte_nur_bei_aenderung`).
    let cockpit_rohwerte = {
        let mut werte = std::collections::BTreeMap::new();
        let mut roh = |name: &str, v: f64| {
            werte.insert(name.to_string(), v);
        };
        roh("AUTO BRAKE SWITCH CB", t.roh_std_autobrake_switch_cb);
        // Die beiden Rueckfall-SimVars nur, wenn sie im Block standen.
        if let Some(v) = t.std_cabin_seatbelts_alert {
            roh("CABIN SEATBELTS ALERT SWITCH", v);
        }
        if let Some(v) = t.std_transponder_state {
            roh("TRANSPONDER STATE:1", v);
        }
        // Runde 3: indizierte Landelichter zur Gegenprobe am echten Flug.
        if let Some(v) = t.std_light_landing_on_1 {
            roh("LIGHT LANDING ON:1", v);
        }
        if let Some(v) = t.std_light_landing_on_2 {
            roh("LIGHT LANDING ON:2", v);
        }
        // Runde 2: FSL (Strobe/Belts/APU), iFly (Transponder/Belts) und
        // MD-11 (Belts) sowie A350-Belts/-Strobe werden jetzt ausgewertet
        // und stehen nicht mehr hier. Offen bleiben:
        if is_default_profile {
            // Standardprofil, Stufe 2: erst echte Fluege entscheiden. 0 bleibt
            // weg — die meisten Muster kennen nur wenige davon.
            for (name, v) in [
                ("L:XMLVAR_Baro1_ForcedToSTD", t.asobo_baro_std),
                ("L:LIGHTING_LANDING_1", t.asobo_landing_1),
                ("L:LIGHTING_LANDING_2", t.asobo_landing_2),
                ("L:LIGHTING_TAXI_1", t.asobo_taxi_1),
                ("L:LIGHTING_STROBE_1", t.asobo_strobe_1),
                ("L:LIGHTING_BEACON_1", t.asobo_beacon_1),
                ("L:LIGHTING_NAV_1", t.asobo_nav_1),
                ("L:LIGHTING_LOGO_1", t.asobo_logo_1),
                ("L:LIGHTING_WING_1", t.asobo_wing_1),
                ("L:DEICE_Pitot_1", t.asobo_pitot_1),
                ("L:XMLVAR_Autopilot_1_Status", t.asobo_ap1_status),
            ] {
                if v != 0.0 {
                    roh(name, v);
                }
            }
            if let Some(v) = t.std_fcu_roh[0] {
                roh("AUTOPILOT ALTITUDE LOCK VAR", v.round());
            }
            if let Some(v) = t.std_fcu_roh[1] {
                roh("AUTOPILOT HEADING LOCK DIR", v.round());
            }
        }
        if is_bbs757 {
            // BlueBird 757: Schalter und Kabinenlampe zur Gegenprobe am
            // Kontrollflug (AUTO-Logik der Lampe noch nicht ausgewertet).
            roh("L:B757_OVHD_SEATBELTS_SWITCH", t.bbs_seatbelts_sw);
            roh("L:BBS757_PASS_SEAT_BELT_SIGNS_CABIN", t.bbs_gurt_lampe_kabine);
            roh("L:AT_ARM_SWITCH", t.bbs_at_arm_switch);
        }
        if is_ini_a32x || is_a330 {
            // Richtung der Schilder widerspricht sich in der Familie (A330
            // Gurt 0=OFF, A350/A380 0=ON) → am A320/A321 nur roh, am A330
            // nur das Rauchverbot.
            if is_ini_a32x {
                roh("L:INI_SEATBELTS_SWITCH", t.ini_seatbelts_switch);
            }
            roh("L:INI_NO_SMOKING_SWITCH", t.ini_no_smoking_sw);
            roh("L:INI_FCU_HDG_DASHED", t.ini_fcu_hdg_dashed);
        }
        if is_fss {
            // Namen aus Paket/HubHop, Bedeutung am Flugzeug unbestaetigt
            // (die Enteisungstasten koennen auch „AUTO“ heissen).
            roh("L:FSS_EXX_OVHD_HEATING_ICE_ENG1_BTN", t.fss_eng1_ice_btn);
            roh("L:FSS_EXX_OVHD_HEATING_ICE_ENG2_BTN", t.fss_eng2_ice_btn);
            roh("L:FSS_EXX_MASTER_CAUT", t.fss_master_caut);
            roh("L:FSS_EXX_MASTER_WARN", t.fss_master_warn);
            roh("L:FSS_EXX_SIGNLIGHT_NOSMOKING", t.fss_nosmoking_schild);
            // FMA und Sonden: Namen aus YourControls, Zahlen unbekannt.
            roh("L:FSS_EXX_PFD_GV_FMA_LATERAL_FD_MODE_1", t.fss_fma_quer);
            roh("L:FSS_EXX_PFD_GV_FMA_LATERAL_FD_MODE_ARM_1", t.fss_fma_quer_arm);
            roh("L:FSS_EXX_PFD_GV_FMA_VERTICAL_FD_MODE_1", t.fss_fma_senkrecht);
            roh("L:FSS_EXX_PFD_GV_FMA_VERTICAL_FD_MODE_ARM_1", t.fss_fma_senkrecht_arm);
            roh("L:FSS_EXX_PFD_GV_FMA_AT_STATUS", t.fss_fma_at_status);
            roh("L:FSS_EXX_PFD_GV_FMA_AT_ACTIVE", t.fss_fma_at_aktiv);
            roh("L:FSS_EXX_PFD_GV_FMA_AT_ARMED", t.fss_fma_at_scharf);
            roh("L:FSS_EXX_ADS_HEATER", t.fss_ads_heater);
        }
        if is_ifly {
            // 10 = Mittelstellung nur bei einer Variante; echte Fluege
            // sollen zeigen, welche Werte vorkommen.
            roh("L:VC_Landing_Light_1_SW_VAL", t.ifly_landing_light_1_sw);
            roh("L:VC_Landing_Light_2_SW_VAL", t.ifly_landing_light_2_sw);
        }
        if is_a350 || is_a380 {
            // Ausgewertet, laeuft zur Gegenprobe der Richtung weiter mit.
            roh("L:INI_LIGHTS_WING", t.ini_lights_wing);
            roh("L:INI_NO_SMOKING_SWITCH", t.ini_no_smoking_sw);
            // Am A380 noch nicht gemessen (Name aus dem AAO-Profil) → Gegenprobe.
            roh("L:INI_LEVEL_OFF_LIGHT", t.ini_level_off_lampe);
        }
        if is_synaptic_a220 {
            // Synaptic A220: eigene Licht-/Transponder-LVars neben den
            // ausgewerteten Standard-SimVars, damit echte Fluege zeigen,
            // ob beide uebereinstimmen (Thomas 27.10.2026).
            roh("L:A22X Nav Lights", t.syn_nav_lights);
            roh("L:A22X Beacon Lights", t.syn_beacon_lights);
            roh("L:A22X APU RPM", t.syn_apu_rpm.round());
            roh("L:A22X Strobe Lights", t.syn_strobe_lights);
            roh("L:A22X Logo Lights", t.syn_logo_lights);
            roh("L:A22X Taxi Lights", t.syn_taxi_lights);
            roh("L:A22X L Landing Lights", t.syn_landing_l_lights);
            roh("L:A22X R Landing Lights", t.syn_landing_r_lights);
            roh("L:A22X Nose Landing Lights", t.syn_landing_nose_lights);
            roh("L:A22X Transponder Mode", t.syn_transponder_mode);
        }
        if is_a380 || is_a330 || is_a340 || is_ini_a32x {
            // FMA der uebrigen iniBuilds-Muster: Zahlen nur am A350 bekannt.
            roh("L:INI_ROLL_MODE", t.ini_roll_mode);
            roh("L:INI_PITCH_MODE", t.ini_pitch_mode);
            if !is_a380 {
                // Steht nicht in der LVar-Liste des A380.
                roh("L:FMGS_vertical_mode", t.ini_fmgs_senkrecht);
            }
        }
        if is_a340 {
            // Namen aus YourControls/fsc-editor; ob sie am A340 leben, ist offen.
            roh("L:INI_STROBE_LIGHT_SWITCH", t.ini_strobe_light_switch);
            roh("L:INI_WING_LIGHT_SWITCH", t.ini_wing_light_sw);
            roh("L:INI_SEATBELTS_SWITCH", t.ini_seatbelts_switch);
            roh("L:INI_NO_SMOKING_SWITCH", t.ini_no_smoking_sw);
            roh("L:INI_AUTOTHROTTLE_ARMED", t.ini_athr_scharf);
            roh("L:INI_MCU_HDG_SEL_LIGHT", t.ini_mcu_hdg_lampe);
            roh("L:INI_MCU_NAV_LIGHT", t.ini_mcu_nav_lampe);
        }
        if is_a350 {
            // Belts/Strobe werden ausgewertet (Paket v1.2.6), laufen aber
            // zur Gegenprobe weiter roh mit — die iniBuilds-LVar-PDF
            // "A350 LVARs-FEB2025" nennt die umgekehrte Richtung (0=OFF).
            roh("L:INI_SEATBELTS_SWITCH", t.ini_seatbelts_switch);
            roh("L:INI_ROLL_MODE", t.ini_roll_mode);
            roh("L:INI_PITCH_MODE", t.ini_pitch_mode);
            roh("L:INI_FCU_HDG_DASHED", t.ini_fcu_hdg_dashed);
            roh("L:INI_LIGHTS_STROBE", t.ini_lights_strobe);
            // Stufe und Zusatzzustaende der Autobrake: Namen belegt (WASM-
            // Strings), Werte unbekannt.
            roh("L:INI_AUTOBRAKE_LEVEL", t.ini_autobrake_level);
            roh("L:INI_AUTOBRAKE_ENGAGED", t.ini_autobrake_engaged);
            roh("L:INI_AUTOBRAKE_DISCONNECTED", t.ini_autobrake_disconnected);
            roh("L:INI_BTV_EXIT_SELECTED", t.ini_btv_exit_selected);
        }
        if is_a380 {
            roh("L:INI_LIGHTS_STROBE", t.ini_lights_strobe);
            // Der A380 hat ueber Kopf „NO MOBILE“ 0=ON 1=AUTO 2=OFF
            // (FlightFabric); ob es das Rauchverbot ersetzt, zeigt ein Flug.
            roh("L:INI_SIGNS_NO_MOBILE", t.ini_no_mobile_sw);
            roh("L:INI_AUTOTHROTTLE_ARMED", t.ini_athr_scharf);
            // VERSUCHSWEISE, UNBELEGT: Namen vom A350-Geschwister, das
            // A380-Paket ist verschluesselt. Kein Label daraus.
            roh("L:INI_AUTOBRAKE_LEVEL", t.ini_autobrake_level);
            roh("L:INI_AUTOBRAKE_ARMED", t.ini_autobrake_armed);
            roh("L:INI_BTV_EXIT_SELECTED", t.ini_btv_exit_selected);
        }
        // 26.09.2026: Rohwerte der abonnierten Input-Events (nur
        // Positivliste), Schluessel "B:<Name>" — unabhaengig vom Profil,
        // damit echte Fluege die Deutung gegenpruefen.
        for (name, v) in &t.eingaben {
            if crate::eingabe_events::POSITIVLISTE.contains(&name.as_str()) {
                roh(&format!("B:{name}"), *v);
            }
        }
        Some(CockpitRohwerte {
            werte,
            cfg_pfad: cfg_pfad.map(str::to_string),
        })
    };

    SimSnapshot {
        timestamp: sim_core::uhr::jetzt(),
        lat: t.lat,
        lon: t.lon,
        altitude_msl_ft: t.altitude_msl_ft,
        altitude_agl_ft: t.altitude_agl_ft,
        // v0.7.17 (B-003): Indicated + Pressure altitude side-by-side
        // mit `altitude_msl_ft` (geometric MSL). Wenn ein SimVar
        // nicht gesetzt wurde (0.0), liefern wir `None` damit
        // Downstream zwischen "nicht gemessen" und "0 ft" unterscheiden
        // kann.
        altitude_indicated_ft: if t.altitude_indicated_ft.abs() > f64::EPSILON {
            Some(t.altitude_indicated_ft)
        } else {
            None
        },
        altitude_pressure_ft: if t.altitude_pressure_ft.abs() > f64::EPSILON {
            Some(t.altitude_pressure_ft)
        } else {
            None
        },
        // `PLANE ALTITUDE` oben ist schon die wahre Höhe.
        altitude_true_ft: None,
        heading_deg_true: t.heading_true_deg as f32,
        heading_deg_magnetic: t.heading_magnetic_deg as f32,
        // v0.5.24: MSFS-SimConnect convention is INVERTED — `PLANE PITCH
        // DEGREES` reports positive values when the nose is BELOW horizon.
        // We negate here so downstream code (FSM phase transitions,
        // tail-strike check, sampler capture, PIREP custom fields,
        // analytics) sees the universal aviation convention: positive
        // pitch = nose UP, like X-Plane reports natively.
        // Without this, every MSFS PIREP had inverted pitch (e.g. an
        // A321 rotation showed as -11.2° instead of +11.2°), which made
        // tail-strike checks rely on abs() to mask the bug, but
        // confused pilots reading the raw value in their PIREP detail.
        pitch_deg: -(t.pitch_deg as f32),
        bank_deg: t.bank_deg as f32,
        vertical_speed_fpm: t.vertical_speed_fpm as f32,
        // MSFS `VERTICAL SPEED` is true earth-frame + responsive — no separate
        // raw signal needed; the touchdown path falls back to vertical_speed_fpm.
        vertical_speed_raw_fpm: None,
        velocity_body_x_fps: Some(t.velocity_body_x_fps as f32),
        velocity_body_z_fps: Some(t.velocity_body_z_fps as f32),
        groundspeed_kt: t.groundspeed_kt as f32,
        // Clamp small negative readings to zero — MSFS pitot simulation
        // (especially with study-level addons) sometimes reports a few
        // negative knots while parked. Mirrors the X-Plane adapter's
        // identical clamp; pilots reasonably treat "−10 kt" as a bug.
        indicated_airspeed_kt: (t.indicated_airspeed_kt as f32).max(0.0),
        true_airspeed_kt: (t.true_airspeed_kt as f32).max(0.0),
        // Vorzeichen gedreht — siehe Befund am SimVar oben. Der Snapshot
        // fuehrt „Seitenwind von rechts" positiv, MSFS liefert „weht nach
        // rechts".
        aircraft_wind_x_kt: Some(-t.aircraft_wind_x_kt as f32),
        aircraft_wind_z_kt: Some(t.aircraft_wind_z_kt as f32),
        g_force: t.g_force as f32,
        g_semibody: t.semibody_loadfactor_y.map(|g| g as f32),
        on_ground: t.on_ground,
        // v0.7.19: crashed/crash_source kommen NICHT aus dem Telemetry-
        // Tick sondern aus dem SimConnect-System-Event `Crashed`. Der
        // Adapter latcht das in seinem Shared-State und der Caller
        // (build_snapshot in adapter.rs) mergt den Wert ein. Telemetry-
        // Default ist false/None — wird ggf. ueberschrieben.
        crashed: false,
        crash_source: None,
        // MSFS-Adapter liefert keinen Gear-Normal-Force-Wert; das
        // X-Plane-Pendant (sampler-side touchdown edge) ist hier
        // nicht aktiv — MSFS hat eh den separaten
        // PLANE TOUCHDOWN NORMAL VELOCITY-SimVar als Primary-Quelle.
        gear_normal_force_n: None,
        parking_brake,
        flap_handle_index,
        flap_num_positions,
        stall_warning: t.stall_warning,
        overspeed_warning: t.overspeed_warning,
        paused: false,
        // v1.6.12: endlich aus dem Simulator statt fest verdrahtet. `paused`
        // bleibt hier false — das kommt korrekt aus dem Pause_EX1-Ereignis
        // und wird in adapter.rs nachtraeglich gesetzt.
        slew_mode: t.slew_active,
        // Ein Sim, der die Variable nicht liefert, meldet 0.0. Das waere als
        // "Zeit steht" gelesen worden; 0 gilt deshalb als unbekannt und wird
        // auf Echtzeit gehoben.
        simulation_rate: if t.simulation_rate > 0.0 {
            t.simulation_rate as f32
        } else {
            1.0
        },
        // Kommt aus dem `Frame`-Ereignis, nicht aus den SimVars — der
        // Adapter setzt sie nach dem Lesen (`bildrate_aus_bits`).
        sim_bildrate_hz: None,
        gear_position,
        flaps_position,
        engines_running,
        fuel_total_kg,
        fuel_used_kg: 0.0,
        zfw_kg,
        payload_kg,
        total_weight_kg,
        // Touchdown sample: not yet wired in raw mode; stays None
        // until we add a second data definition for them. The legacy
        // adapter also kept these None.
        touchdown_vs_fpm: None,
        touchdown_pitch_deg: None,
        touchdown_bank_deg: None,
        touchdown_heading_mag_deg: None,
        touchdown_lat: None,
        touchdown_lon: None,
        wind_direction_deg: Some(t.wind_direction_deg as f32),
        wind_speed_kt: Some(t.wind_speed_kt as f32),
        qnh_hpa: Some(t.qnh_hpa as f32),
        outside_air_temp_c: Some(t.oat_c as f32),
        total_air_temp_c: Some(t.tat_c as f32),
        mach: Some(t.mach as f32),
        empty_weight_kg,
        aircraft_title: Some(t.title).filter(|s| !s.is_empty()),
        aircraft_ui_name: None,
        // v0.7.17 (B-001): Bei Profilen wie Fenix kommt `ATC MODEL`
        // oft leer aus dem Sim — Pilot sah dann „Type ?" im Activity-
        // Log. Fallback auf einen Profile-eigenen kanonischen ICAO
        // (`AircraftProfile::icao_fallback()`), wenn der SimVar nichts
        // liefert. Profile ohne eindeutige Variante (FBW, Default)
        // behalten None und bleiben „?".
        //
        // v0.12.10 / v0.17.x: `normalize_icao_type` statt des rohen
        // `t.atc_model` — sonst landet ein Token wie `ATCCOM.AC_MODEL
        // C208.0.text` (BlackSquare Caravan) oder ein Marketing-Name
        // (`A350-900`, `PHENOM 300E`, `HA420`) ungereinigt in
        // `aircraft_icao` (Health-Report: 42 % der Logs betroffen →
        // Kategorie-FSM + Profil-Matching liefen blind). normalize_icao_type
        // reinigt ATCCOM/Vendor-Tags, mappt bekannte Modellnamen auf ICAO
        // und validiert gegen das ICAO-Muster; bei Junk `None`, dann greift
        // der Profile-Fallback.
        // Profil-Vorrang (29.09.2026): Wo das Add-on die ATC-Stimme falsch
        // belegt (iFly MAX 8 meldet B738), gilt die ICAO des Profils.
        aircraft_icao: profile
            .icao_vorrang()
            .map(str::to_string)
            .or_else(|| sim_core::normalize_icao_type(&t.atc_model))
            .or_else(|| profile.icao_fallback().map(str::to_string)),
        aircraft_registration: Some(t.atc_id).filter(|s| !s.is_empty()),
        simulator,
        sim_version: None,
        // Avionics: standard SimVars. Under the legacy Rust crate we
        // had to force None for Fenix because the memory layout shifted
        // and we'd read QNH-bleed garbage (e.g. "COM1 1024 MHz"). Raw
        // FFI parses each field at a fixed offset so the noise is gone
        // — emit whatever the SimVar reports. The activity-log change
        // detector skips entries that don't actually change, so an
        // aircraft that genuinely doesn't wire these just leaves them
        // at their default (0 → no log entries) without spamming.
        transponder_code,
        // F6: beim Fenix zaehlt das RMP; ohne Strom/Wert gilt die SimVar.
        com1_mhz: fenix_rmp(is_fenix, t.fenix_rmp1_aktiv_khz).or_else(|| positive_or_none(t.com1_mhz as f32)),
        com2_mhz: fenix_rmp(is_fenix, t.fenix_rmp2_aktiv_khz).or_else(|| positive_or_none(t.com2_mhz as f32)),
        com1_standby_mhz: fenix_rmp(is_fenix, t.fenix_rmp1_standby_khz)
            .or_else(|| t.com1_standby_mhz.and_then(|v| positive_or_none(v as f32))),
        com2_standby_mhz: fenix_rmp(is_fenix, t.fenix_rmp2_standby_khz)
            .or_else(|| t.com2_standby_mhz.and_then(|v| positive_or_none(v as f32))),
        com_sendet: com_sendet(t.com1_transmit, t.com2_transmit),
        com1_hoert: t.com1_receive.map(|v| v > 0.5),
        com2_hoert: t.com2_receive.map(|v| v > 0.5),
        nav1_mhz: positive_or_none(t.nav1_mhz as f32),
        nav2_mhz: positive_or_none(t.nav2_mhz as f32),
        // v0.7.16: Fenix beta overrides landing/taxi via verified
        // overhead LVARs. Stable behavior (beta off) is `Some(t.light_*)`.
        light_landing: if is_ifly {
            fenix_beta_light_landing
        } else if let Some(an) = landelicht_schalter {
            anschnall_sperre.ab_einmal_an(RIEGEL_LANDELICHT, Some(an))
        } else {
            fenix_beta_light_landing.or(Some(standard_light_landing))
        },
        light_beacon: Some(light_beacon),
        light_strobe: Some(light_strobe),
        light_taxi: fenix_beta_light_taxi.or(Some(t.light_taxi)),
        light_nav: Some(light_nav),
        light_logo: Some(light_logo),
        strobe_state,
        autopilot_master: Some(ap_master),
        autopilot_heading,
        autopilot_altitude,
        autopilot_nav,
        autopilot_approach,
        autothrottle_on,
        // iFly: die Quelle ist der A/T-ARM-Schalter, kein Engagement —
        // die Logzeile textet dann "ARMED" (Thomas' Protokoll 11.08.).
        // Gleiches gilt fuer die Standard-SimVar `AUTOPILOT THROTTLE ARM`.
        autothrottle_is_arm: is_ifly || is_bbs757 || (standard_lampen && !is_headwind_a339 && autothrottle_on.is_some()),
        fuel_flow_kg_per_h,
        // Spoilers-Handle: bleibt fuer ALLE Profile die analoge
        // Standard-SimVar — auch beim Fenix (dessen `L:A_FC_SPEEDBRAKE`
        // ist nur als Override-Kandidat subscribed, s. Tabellen-
        // Kommentar Gruppe A) und beim FSL (Review-Fund v0.16.20: FSL
        // treibt die Standard-SimVar korrekt, 0→1 beim Rollout — der
        // SPD_BRK_LEVER-Override war ein Rollout-Scoring-Regress).
        spoilers_handle_position: Some(spoilers_handle_position),
        // v0.16.10 (#Premium): Standard ODER Profil-LVar (FBW/A346/FSL).
        spoilers_armed,
        pushback_state,
        // Audit 26.09.2026: die Phenom 300E hat keine APU — None statt eines
        // gemessenen "aus", damit das Bordbuch "nicht messbar" zeigt.
        apu_switch: if is_fsr_phenom {
            None
        } else {
            Some(apu_switch)
        },
        apu_pct_rpm,
        apu_running,
        battery_master: Some(battery_master),
        avionics_master: Some(t.avionics_master),
        com_strom: com_strom(is_fenix, t.fenix_rmp1_aktiv_khz, t.std_navcom1_strom),
        pitot_heat: Some(pitot_heat),
        engine_anti_ice: Some(engine_anti_ice),
        wing_anti_ice: Some(wing_anti_ice),
        // v0.3.0: filled by the PMDG snapshot()-merge layer when a
        // PMDG aircraft is loaded. v0.7.16 also surfaces Fenix's
        // `L:S_OH_EXT_LT_WING` (no standard SimVar covers it). Stays
        // `None` for non-PMDG / non-Fenix-beta aircraft.
        light_wing: fenix_beta_light_wing,
        // iFly `L:VC_Wheel_Well_Light_SW_VAL` 0=aus 10=an.
        light_wheel_well: is_ifly.then_some(t.ifly_wheel_well_light_sw >= 5.0),
        // v0.16.20: FSL liefert den XPDR-Modus ueber den MODE-Switch
        // (STBY/TA/TA-RA); sonst None.
        xpdr_mode_label,
        takeoff_config_warning,
        seatbelts_sign,
        no_smoking_sign,
        fcu_selected_altitude_ft: fcu_alt,
        fcu_selected_heading_deg: fcu_hdg,
        fcu_selected_speed_kt: fcu_spd,
        fcu_selected_vs_fpm: fcu_vs,
        autobrake,
        parking_name: None,
        parking_number: None,
        selected_runway: None,
        sim_zeit_utc: sim_zeit_aus(t.zulu_jahr, t.zulu_tag_im_jahr, t.zulu_time_s),
        aircraft_profile: profile,
        // PMDG SDK data is filled in MsfsAdapter::snapshot() by
        // merging the latest ClientData block — not here in the
        // standard SimVar parse path.
        pmdg: None,
        // Category-aware landing: the live MSFS gear-type SimVars
        // (IS GEAR SKIDS/FLOATS/WHEELS, CONTACT POINT IS ON GROUND,
        // GEAR WATER DEPTH, WATER RUDDER HANDLE POSITION) are intentionally
        // NOT wired here. Adding SimVars is a 4-point lockstep change to the
        // fixed-offset SimConnect data definition (F:: list ↔ from_block ↔
        // Telemetry struct ↔ here) that cannot be verified without a running
        // sim, on the core telemetry path every MSFS pilot depends on. For
        // now the aircraft CATEGORY is derived from the ICAO type (covers all
        // current GSG rotorcraft + flying-boat seaplanes) and water/vertical
        // touchdowns are detected via the sim-agnostic AGL + descent-arrest
        // heuristic. Wiring these SimVars — for MSFS dual-use floatplane
        // (C208/DHC2 on floats) auto-detection — is a tracked future
        // robustness enhancement that needs in-sim verification.
        gear_is_skid: None,
        gear_is_floats: None,
        gear_is_wheels: None,
        contact_point_on_ground: None,
        gear_water_depth_m: None,
        water_rudder_present: None,
        // v0.16.10 (#Premium): Cockpit-Tiefendaten — profile-gegated
        // aus den LVar-Gruppen A-E gemappt (siehe Premium-Block oben).
        // PMDG-Premium fliesst zusaetzlich ueber den `pmdg`-Struct-
        // Merge in sim-core (`apply_pmdg_premium_override`).
        fma_lateral_mode,
        fma_vertical_mode,
        fma_thrust_mode,
        flight_phase_aircraft,
        v1_kt,
        vr_kt,
        v2_kt,
        vapp_kt,
        vls_kt,
        vref_kt,
        design_vs0_kt: t.design_vs0.filter(|v| *v > 0.0),
        flex_temp_c,
        thrust_gate,
        master_caution,
        master_warning,
        managed_speed,
        managed_heading,
        managed_altitude,
        reverser_deployed,
        ground_spoilers_active,
        eng_n1_pct,
        baro_std,
        // Per-Tank-Fuel: bewusst None — die INI-Tank-Liste ist gross,
        // die generische fuel_total-Quelle reicht (PMDG via Merge).
        fuel_per_tank_kg: None,
        // Die folgenden drei liefert nur der PMDG-SDK-Pfad (Merge);
        // cabin_altitude_warning zusaetzlich nativ vom iFly-Profil
        // (v0.16.11, siehe Mapping oben).
        below_gs_alert,
        cabin_altitude_warning,
        stab_out_of_trim: None,
        minimums_baro_ft: None,
        // v0.16.12 (#phase-v2): Schatten-Felder stempelt NUR der
        // Streamer (post-Engine) — Adapter liefern immer None.
        shadow_phase: None,
        shadow_segment: None,
        engine_signals: Some(EngineSignals {
            general_combustion: vec![t.eng1_firing, t.eng2_firing, t.eng3_firing, t.eng4_firing],
            combustion_ex1: vec![
                t.eng1_combustion_ex1,
                t.eng2_combustion_ex1,
                t.eng3_combustion_ex1,
                t.eng4_combustion_ex1,
            ],
            eng_combustion: vec![
                t.eng1_combustion_state,
                t.eng2_combustion_state,
                t.eng3_combustion_state,
                t.eng4_combustion_state,
            ],
            n1_pct: vec![t.n1_pct_1, t.n1_pct_2, t.n1_pct_3, t.n1_pct_4],
            // Pruefbericht 26.09.2026: je Triebwerk dieselbe Kaskade wie die
            // Summe `fuel_flow_kg_per_h` — bei der A346 bleibt `ENG FUEL
            // FLOW PPH` 0, nur `TURB ENG CORRECTED FF` lebt.
            fuel_flow_pph: if total_ff_pph <= 0.0 && total_ff_corrected_pph > 0.0 {
                vec![
                    t.eng1_ff_corrected_pph,
                    t.eng2_ff_corrected_pph,
                    t.eng3_ff_corrected_pph,
                    t.eng4_ff_corrected_pph,
                ]
            } else {
                vec![t.eng1_ff_pph, t.eng2_ff_pph, t.eng3_ff_pph, t.eng4_ff_pph]
            },
        }),
        cockpit_rohwerte,
        freie_anzeigen: None,
        regelstand: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a minimal Fenix-profile Telemetry with the standard
    /// SimVars showing "all lights off" and a specific set of Fenix
    /// extension LVAR values. Used by the beta-mapping tests below.
    fn fenix_telemetry(landing_l: f64, landing_r: f64, nose: f64, wing: f64) -> Telemetry {
        let mut t = Telemetry::default();
        t.title = "FenixA320 CFM SL".into();
        t.atc_model = "A320".into();
        // Standard SimVars stay false so any positive in the snapshot
        // is unambiguously sourced from the Fenix LVARs.
        t.light_landing = false;
        t.light_taxi = false;
        t.fnx_ext_lt_landing_l = landing_l;
        t.fnx_ext_lt_landing_r = landing_r;
        t.fnx_ext_lt_nose = nose;
        t.fnx_ext_lt_wing = wing;
        t
    }

    #[test]
    fn fenix_maps_landing_from_lvar_l_or_r_equals_2() {
        // v0.7.17 (F-001): Fenix-Profil immer default-on. Either
        // side at position 2 ("on") counts as landing-on. The
        // 0/1 positions (retracted/off) both stay off.
        let snap_l_only =
            telemetry_to_snapshot(fenix_telemetry(2.0, 0.0, 0.0, 0.0), Simulator::Msfs2024);
        assert_eq!(snap_l_only.light_landing, Some(true));

        let snap_r_only =
            telemetry_to_snapshot(fenix_telemetry(0.0, 2.0, 0.0, 0.0), Simulator::Msfs2024);
        assert_eq!(snap_r_only.light_landing, Some(true));

        let snap_off_with_off_position =
            telemetry_to_snapshot(fenix_telemetry(1.0, 1.0, 0.0, 0.0), Simulator::Msfs2024);
        // Position 1 = "off" (not retracted), still no landing light.
        assert_eq!(snap_off_with_off_position.light_landing, Some(false));

        let snap_retracted =
            telemetry_to_snapshot(fenix_telemetry(0.0, 0.0, 0.0, 0.0), Simulator::Msfs2024);
        assert_eq!(snap_retracted.light_landing, Some(false));
    }

    #[test]
    fn fenix_maps_taxi_from_nose_lvar() {
        // 0 = off, 1 = taxi, 2 = T.O. — both 1 and 2 count as on
        // for the binary taxi-light snapshot pill.
        let snap_off =
            telemetry_to_snapshot(fenix_telemetry(0.0, 0.0, 0.0, 0.0), Simulator::Msfs2024);
        assert_eq!(snap_off.light_taxi, Some(false));

        let snap_taxi =
            telemetry_to_snapshot(fenix_telemetry(0.0, 0.0, 1.0, 0.0), Simulator::Msfs2024);
        assert_eq!(snap_taxi.light_taxi, Some(true));

        let snap_takeoff =
            telemetry_to_snapshot(fenix_telemetry(0.0, 0.0, 2.0, 0.0), Simulator::Msfs2024);
        assert_eq!(snap_takeoff.light_taxi, Some(true));
    }

    #[test]
    fn fenix_maps_wing_light_from_lvar() {
        let snap_off =
            telemetry_to_snapshot(fenix_telemetry(0.0, 0.0, 0.0, 0.0), Simulator::Msfs2024);
        assert_eq!(snap_off.light_wing, Some(false));

        let snap_on =
            telemetry_to_snapshot(fenix_telemetry(0.0, 0.0, 0.0, 1.0), Simulator::Msfs2024);
        assert_eq!(snap_on.light_wing, Some(true));
    }

    #[test]
    fn b008_fenix_ap_master_uses_standard_simvar_not_lvar_pulse() {
        // v0.7.17 (B-008): `L:S_FCU_AP1` und `L:S_FCU_AP2` sind
        // Button-Press-Pulse — 0→1→0 bei jedem Klick. Sie sind die
        // meiste Zeit 0 obwohl der A320-AP aktiv ist (Tester-Befund
        // Thomas K CFG 2222 FL313 Cruise: alle AP-Status zeigten OFF).
        // Wir muessen den Standard `AUTOPILOT MASTER` SimVar lesen.

        // Case 1: Pulse ist 0 (= 99% der Zeit), Standard-SimVar sagt AP aktiv
        //   → Snapshot MUSS ap_master=true zeigen.
        let mut t = Telemetry::default();
        t.title = "FenixA320 CFM WF".into();
        t.atc_model = "A320".into();
        t.fnx_fcu_ap1 = 0.0; // Pulse zurueck auf 0
        t.fnx_fcu_ap2 = 0.0;
        t.ap_master = true; // Standard-SimVar = engaged
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert!(
            snap.autopilot_master.unwrap_or(false),
            "B-008 regression: Fenix-AP-Master MUSS auf t.ap_master mappen, nicht auf den Pulse-LVAR"
        );

        // Case 2: Pulse spiked auf 1 (= seltener Klick-Moment), Standard sagt AP off.
        //   → snapshot zeigt AP off (= echte Wahrheit), wir lassen uns vom Pulse
        //     nicht ueberreden dass AP aktiv ist.
        let mut t = Telemetry::default();
        t.title = "FenixA320 CFM WF".into();
        t.atc_model = "A320".into();
        t.fnx_fcu_ap1 = 1.0; // Pulse spike — wir ignorieren ihn
        t.fnx_fcu_ap2 = 0.0;
        t.ap_master = false;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert!(
            !snap.autopilot_master.unwrap_or(true),
            "B-008: Pulse-Spike darf nicht als AP-engaged interpretiert werden"
        );
    }

    #[test]
    fn fenix_mapping_does_not_affect_non_fenix_aircraft() {
        // v0.7.17: With Fenix mapping always-on the `is_fenix()`
        // gate is the only thing keeping a non-Fenix aircraft on
        // the standard SimVar path. Verify that gate.
        let mut t = Telemetry::default();
        t.title = "Asobo A320 Neo".into();
        t.atc_model = "A20N".into();
        t.light_landing = false;
        t.light_taxi = false;
        // Pretend the Fenix LVAR slots happened to have values:
        t.fnx_ext_lt_landing_l = 2.0;
        t.fnx_ext_lt_nose = 1.0;
        t.fnx_ext_lt_wing = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.light_landing, Some(false));
        assert_eq!(snap.light_taxi, Some(false));
        assert_eq!(snap.light_wing, None);
    }

    #[test]
    fn b001_aircraft_icao_falls_back_for_fenix_with_empty_atc_model() {
        // v0.7.17 (B-001): Wenn `ATC MODEL` leer (typisch bei Fenix
        // wo der SimVar nicht zuverlaessig gefuellt wird), muss
        // aircraft_icao auf den Profile-Fallback fallen — sonst sieht
        // der Pilot „Type ?" im Activity-Log.
        let mut t = Telemetry::default();
        t.title = "FenixA320 CFM SL".into();
        t.atc_model = "".into(); // SimVar leer
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.aircraft_icao, Some("A320".to_string()));

        let mut t = Telemetry::default();
        t.title = "FenixA319 IAE".into();
        t.atc_model = "".into();
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.aircraft_icao, Some("A319".to_string()));

        let mut t = Telemetry::default();
        t.title = "FenixA321 NEO LR".into();
        t.atc_model = "".into();
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.aircraft_icao, Some("A321".to_string()));
    }

    #[test]
    fn b001_aircraft_icao_prefers_sim_value_over_fallback() {
        // Wenn der SimVar einen Wert liefert, hat der Vorrang — der
        // Fallback ist nur ein Backup fuer leere SimVars.
        let mut t = Telemetry::default();
        t.title = "FenixA320 CFM SL".into();
        t.atc_model = "A20N".into(); // SimVar liefert was (selten, aber falls)
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.aircraft_icao, Some("A20N".to_string()));
    }

    #[test]
    fn b002_fenix_transponder_code_aus_dem_standard_simvar() {
        // Feldbefund 09.12.2026: Der Fenix haelt `TRANSPONDER CODE:1` mit
        // dem ATC-Panel gleich (gemessen), die alte Ausblendung (v0.7.17)
        // liess die VATSIM-Seite auf „----“ stehen.
        let mut t = Telemetry::default();
        t.title = "FenixA319 IAE WF SD".into();
        t.atc_model = "A319".into();
        t.transponder_bcd = 0x2345 as f64;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.transponder_code, Some(2345));
    }

    /// v1.5.3 (Thomas' Feldbefund 10.08.2026 + Serverlog-Beleg): der iFly
    /// kippt BRAKE PARKING POSITION beim Systemstart auf "geloest",
    /// obwohl der Hebel gesetzt bleibt — und klemmt laut GSX-Forum auch
    /// andersherum. Der Hebel-LVar aus den WASM-Strings ist die Wahrheit;
    /// dieser Test bindet beide Richtungen fest.
    /// v1.5.3: Rasterindex/-anzahl kommen nur plausibel durch — 0 Rasten
    /// (SimVar leer) oder Index jenseits der Rastenzahl -> None, dann
    /// uebernimmt die alte Prozent-Heuristik.
    #[test]
    fn flap_raster_passes_only_plausible_values() {
        let mut t = Telemetry::default();
        t.flap_num_positions = 8.0;
        t.flap_handle_index = 3.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.flap_num_positions, Some(8));
        assert_eq!(snap.flap_handle_index, Some(3));

        let mut t = Telemetry::default();
        t.flap_num_positions = 0.0; // Menue / SimVar nicht gefuellt
        t.flap_handle_index = 3.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.flap_num_positions, None);
        assert_eq!(snap.flap_handle_index, None);

        let mut t = Telemetry::default();
        t.flap_num_positions = 8.0;
        t.flap_handle_index = 9.0; // jenseits der Rastenzahl
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.flap_handle_index, None);
    }

    #[test]
    fn ifly_parking_brake_reads_the_lever_not_the_lying_simvar() {
        // Telemetry ist absichtlich nicht Clone (2,5-KB-Block) — pro
        // Fall eine frische Struktur, wie die Nachbartests es halten.
        fn fall(title: &str, simvar: bool, hebel: f64) -> bool {
            let mut t = Telemetry::default();
            t.title = title.into();
            t.parking_brake = simvar;
            t.ifly_park_brake_sw = hebel;
            telemetry_to_snapshot(t, Simulator::Msfs2024).parking_brake
        }
        const IFLY: &str = "iFly 737-MAX8 Malta Air 9H-VUE";

        // Systemstart: SimVar sagt "geloest", Hebel steht auf gesetzt.
        assert!(fall(IFLY, false, 1.0), "Hebel gesetzt muss gewinnen");
        // GSX-Richtung: SimVar klemmt auf gesetzt, Hebel ist geloest.
        assert!(!fall(IFLY, true, 0.0), "Hebel geloest muss gewinnen");
        // Nicht-iFly bleibt beim Standard-SimVar.
        assert!(
            fall("737-800 PAX BW SC", true, 0.0),
            "Default liest den SimVar"
        );
    }

    #[test]
    fn b002_non_fenix_transponder_still_decoded() {
        // BCD-Decoding fuer Nicht-Fenix-Profile bleibt unveraendert.
        let mut t = Telemetry::default();
        t.title = "Asobo A320 Neo".into();
        t.atc_model = "A20N".into();
        t.transponder_bcd = 0x2532 as f64;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.transponder_code, Some(2532));
    }

    #[test]
    fn b001_non_fenix_with_empty_icao_stays_none() {
        // Profile ohne icao_fallback (Default / FBW / PMDG / INI)
        // behalten None bei leerem SimVar — kein Phantasie-ICAO.
        let mut t = Telemetry::default();
        t.title = "Asobo Cessna 172".into();
        t.atc_model = "".into();
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.aircraft_icao, None);
    }

    #[test]
    fn telemetry_fields_layout_matches_struct_pulls() {
        // Smoke test: the parser walks the buffer in TELEMETRY_FIELDS
        // order, so the total declared size must match the number of
        // pull_*! calls in from_block(). If someone adds a field to
        // the list without a matching pull, this test catches the
        // drift via a too-large or too-small parse.
        let total: usize = TELEMETRY_FIELDS.iter().map(|f| f.kind.size()).sum();
        // Build a buffer of exactly that size — all zeros — and
        // confirm from_block doesn't panic and returns defaults.
        let buf = vec![0u8; total];
        let t = Telemetry::from_block(&buf);
        // Sanity: a known field at the end (autobrake_max) reads 0.
        assert_eq!(t.fnx_autobrake_max, 0.0);
        // And the new beta extension fields too.
        assert_eq!(t.fnx_ext_lt_wing, 0.0);
        assert_eq!(t.fnx_fc_flaps_lever, 0.0);
        // 2026-06-10: the A346 appends at the very end of the layout.
        assert!(!t.eng4_combustion_ex1);
        assert_eq!(t.eng4_ff_corrected_pph, 0.0);
        assert_eq!(t.a346_loc_light, 0.0);
        // v0.16.4: A346 full-profile tail (signs → gear lever).
        assert_eq!(t.a346_seatbelt_sw, 0.0);
        assert_eq!(t.a346_autobrake_mode, 0.0);
        assert_eq!(t.a346_gear_lever, 0.0);
        // v0.16.10 (#Premium): the very end of the new tail.
        assert_eq!(t.fnx_perf_v1, 0.0);
        assert_eq!(t.fbw_fcu_alt_managed, 0.0);
        assert_eq!(t.ini_autobrake_level, 0.0);
        assert_eq!(t.a346_eng4_rev_ratio, 0.0);
        assert_eq!(t.md11_autobrake_sw, 0.0);
    }

    // ---- v0.13.17: N1-Fallback fuer engines_running ----
    // Live-Befund IRM1140/IBE778 (iniBuilds/Aerosoft A340-600, MSFS 2024):
    // GENERAL ENG COMBUSTION konstant 0 trotz laufender Triebwerke → Phase
    // blieb in Pushback haengen. N1 (Standard-SimVar) bleibt gueltig.

    #[test]
    fn n1_fallback_counts_running_when_combustion_zero() {
        // COMBUSTION alle false (Addon-Bug), N1 66 % (Einheit Percent)
        // → alle 4 als laufend erkannt.
        let mut t = Telemetry::default();
        t.title = "Aerosoft A346-MahanAir".into();
        t.atc_model = "A346".into();
        t.n1_pct_1 = 66.48;
        t.n1_pct_2 = 66.43;
        t.n1_pct_3 = 66.45;
        t.n1_pct_4 = 66.49;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.engines_running, 4);
    }

    #[test]
    fn n1_fallback_zero_when_all_off() {
        // Alles aus (COMBUSTION 0 + N1 0) → 0. Kein False-Positive.
        let t = Telemetry::default();
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.engines_running, 0);
    }

    #[test]
    fn combustion_wins_when_it_works_no_regression() {
        // COMBUSTION funktioniert (2 Engines an) → Ergebnis 2, der
        // N1-Fallback wird NICHT genutzt (kein Doppelzaehlen/Regress),
        // auch wenn N1 fuer alle 4 hoch ist.
        let mut t = Telemetry::default();
        t.eng1_firing = true;
        t.eng2_firing = true;
        t.n1_pct_1 = 0.9;
        t.n1_pct_2 = 0.9;
        t.n1_pct_3 = 0.9;
        t.n1_pct_4 = 0.9;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.engines_running, 2);
    }

    #[test]
    fn windmilling_engine_at_the_stand_is_not_running() {
        // Live Thorben 16.09.2026, PC-12 (MSFS 2024, eigene Triebwerks-
        // simulation, COMBUSTION immer 0): Triebwerk aus, Kraftstofffluss
        // 0, N1 0,1-0,4 % je nach Wind. Frueher *100 → 10-42 % → "laeuft",
        // BlocksOn wurde nie Arrived. Prozent heisst Prozent.
        for raw in [0.09, 0.25, 0.42, 1.2] {
            let mut t = Telemetry::default();
            t.title = "Pilatus PC-12 Fly7 OH-FUK Executive".into();
            t.atc_model = "PC12".into();
            t.n1_pct_1 = raw;
            let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
            assert_eq!(snap.engines_running, 0, "N1 {raw} %");
            assert_eq!(snap.eng_n1_pct, None, "N1 {raw} %");
        }
        // Dieselbe PC-12 im Leerlauf und im Flug.
        for pct in [65.4, 96.0] {
            let mut t = Telemetry::default();
            t.n1_pct_1 = pct;
            let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
            assert_eq!(snap.engines_running, 1, "N1 {pct} %");
        }
    }

    #[test]
    fn engine_signals_carry_the_raw_values_unjudged() {
        let mut t = Telemetry::default();
        t.eng1_firing = false;
        t.eng1_combustion_ex1 = true;
        t.eng1_combustion_state = true;
        t.n1_pct_1 = 0.33;
        t.eng1_ff_pph = 212.5;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        let sig = snap.engine_signals.expect("MSFS fuellt engine_signals");
        assert_eq!(sig.general_combustion, vec![false; 4]);
        assert_eq!(sig.combustion_ex1, vec![true, false, false, false]);
        assert_eq!(sig.eng_combustion, vec![true, false, false, false]);
        assert_eq!(sig.n1_pct, vec![0.33, 0.0, 0.0, 0.0]);
        assert_eq!(sig.fuel_flow_pph, vec![212.5, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn ff_je_triebwerk_folgt_der_kaskade_der_summe() {
        // Aerosoft A346: `ENG FUEL FLOW PPH` bleibt 0, nur `TURB ENG
        // CORRECTED FF` lebt. Die Summe las das seit 2026-06-10, die Werte je
        // Triebwerk standen im Monitor weiter auf 0.
        let mut t = Telemetry::default();
        t.eng1_ff_corrected_pph = 5100.0;
        t.eng2_ff_corrected_pph = 5080.0;
        t.eng3_ff_corrected_pph = 5120.0;
        t.eng4_ff_corrected_pph = 5090.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        let sig = snap.engine_signals.expect("MSFS fuellt engine_signals");
        assert_eq!(sig.fuel_flow_pph, vec![5100.0, 5080.0, 5120.0, 5090.0]);
        let summe_kg = snap.fuel_flow_kg_per_h.expect("Summe aus CORRECTED FF") as f64;
        let je_tw_kg: f64 = sig.fuel_flow_pph.iter().sum::<f64>() * KG_PER_LB;
        assert!(
            (summe_kg - je_tw_kg).abs() < 1.0,
            "{summe_kg} vs {je_tw_kg}"
        );
        // Lebt PPH, bleibt es bei PPH.
        let mut t = Telemetry::default();
        t.eng1_ff_pph = 2400.0;
        t.eng1_ff_corrected_pph = 9999.0;
        let sig = telemetry_to_snapshot(t, Simulator::Msfs2024)
            .engine_signals
            .unwrap();
        assert_eq!(sig.fuel_flow_pph, vec![2400.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn eng_combustion_is_logged_but_does_not_decide_running() {
        // Bewusst: ENG COMBUSTION ist noch nicht auf der Flotte gemessen,
        // darf das Urteil also (noch) nicht kippen.
        let mut t = Telemetry::default();
        t.eng1_combustion_state = true;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.engines_running, 0);
    }

    #[test]
    fn n1_fallback_normalizes_percent_scale_and_rejects_windmill() {
        // Anderes Addon liefert N1 auf 0-100-Skala: 72.9 % laufend,
        // 10 % Windmill → nur das laufende zaehlt.
        let mut t = Telemetry::default();
        t.n1_pct_1 = 72.9;
        t.n1_pct_2 = 10.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.engines_running, 1);
    }

    // ---- 2026-06-10: Aerosoft A346 (ToLiss-Port) — native Reads ----
    // WASM-Strings-Analyse der MSFS_ToLiss_Plugin.wasm: das Aircraft
    // treibt `GENERAL ENG COMBUSTION EX1:N`, `TURB ENG CORRECTED FF:N`
    // und AP-State NUR als `L:AB_AP_*_LIGHT_ON` LVars. Engines + Fuel-
    // Flow lesen addon-agnostisch (Varianten lesen 0/false auf Addons,
    // die sie nicht treiben), AP ist Profile-gegated.

    #[test]
    fn ex1_only_combustion_counts_engines_running() {
        // A346-Szenario: plain COMBUSTION alle false, EX1 alle true →
        // alle 4 als laufend erkannt, OHNE den N1-Fallback zu brauchen.
        let mut t = Telemetry::default();
        t.title = "Aerosoft A346 Pro".into();
        t.atc_model = "A346".into();
        t.eng1_firing = false;
        t.eng2_firing = false;
        t.eng3_firing = false;
        t.eng4_firing = false;
        t.eng1_combustion_ex1 = true;
        t.eng2_combustion_ex1 = true;
        t.eng3_combustion_ex1 = true;
        t.eng4_combustion_ex1 = true;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.engines_running, 4);
    }

    #[test]
    fn plain_combustion_aircraft_unaffected_by_ex1() {
        // Aircraft mit funktionierender plain COMBUSTION (EX1 liest
        // dort false): Ergebnis unveraendert — kein Doppelzaehlen.
        let mut t = Telemetry::default();
        t.title = "Asobo A320 Neo".into();
        t.atc_model = "A20N".into();
        t.eng1_firing = true;
        t.eng2_firing = true;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.engines_running, 2);

        // Per-Engine-ODER: plain auf Engine 1, EX1 auf Engine 2 →
        // 2 Engines, nicht 1 und nicht 4.
        let mut t = Telemetry::default();
        t.eng1_firing = true;
        t.eng2_combustion_ex1 = true;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.engines_running, 2);
    }

    #[test]
    fn corrected_ff_only_maps_fuel_flow() {
        // A346-Szenario: ENG FUEL FLOW PPH alle 0, TURB ENG CORRECTED
        // FF liefert (A346-typisch ~2200 pph je Engine im Cruise) →
        // fuel_flow = konvertierte Summe.
        let mut t = Telemetry::default();
        t.title = "Aerosoft A346 Pro".into();
        t.atc_model = "A346".into();
        t.eng1_ff_corrected_pph = 2200.0;
        t.eng2_ff_corrected_pph = 2210.0;
        t.eng3_ff_corrected_pph = 2190.0;
        t.eng4_ff_corrected_pph = 2200.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        let expected = (8800.0 * KG_PER_LB) as f32;
        let got = snap.fuel_flow_kg_per_h.expect("corrected FF must map");
        assert!(
            (got - expected).abs() < 0.5,
            "expected ≈{expected} kg/h, got {got}"
        );
    }

    #[test]
    fn pph_wins_over_corrected_ff_when_present() {
        // Aircraft, das BEIDE Quellen treibt: die direkte PPH-SimVar
        // gewinnt (kein Regress, kein Doppelzaehlen).
        let mut t = Telemetry::default();
        t.eng1_ff_pph = 1000.0;
        t.eng2_ff_pph = 1000.0;
        t.eng1_ff_corrected_pph = 9999.0;
        t.eng2_ff_corrected_pph = 9999.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        let expected = (2000.0 * KG_PER_LB) as f32;
        let got = snap.fuel_flow_kg_per_h.expect("PPH must map");
        assert!(
            (got - expected).abs() < 0.5,
            "PPH muss gewinnen: expected ≈{expected} kg/h, got {got}"
        );
    }

    #[test]
    fn no_fuel_flow_source_stays_none_for_fob_derivation() {
        // Weder PPH noch CORRECTED FF → None, damit die v0.13.18-FOB-
        // Ableitung im Position-Streamer als letzte Stufe greift.
        let t = Telemetry::default();
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.fuel_flow_kg_per_h, None);
    }

    #[test]
    fn a346_ap_master_from_ap_light_lvars() {
        // AP1-Lampe an, Standard-SimVar tot (A346-Realitaet) →
        // autopilot_master MUSS true melden.
        let mut t = Telemetry::default();
        t.title = "Aerosoft A346 Pro".into();
        t.atc_model = "A346".into();
        t.ap_master = false; // Standard-SimVar tot
        t.a346_ap1_light = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_master, Some(true));

        // AP2 allein reicht ebenfalls (Master = AP1 ODER AP2).
        let mut t = Telemetry::default();
        t.title = "Aerosoft A346-MahanAir".into();
        t.atc_model = "A346".into();
        t.a346_ap2_light = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_master, Some(true));

        // Beide Lampen aus → Master off.
        let mut t = Telemetry::default();
        t.title = "Aerosoft A346 Pro".into();
        t.atc_model = "A346".into();
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_master, Some(false));
    }

    #[test]
    fn a346_approach_from_appr_or_loc_light() {
        // APPR-Lampe → Approach-Hold an.
        let mut t = Telemetry::default();
        t.title = "Aerosoft A346 Pro".into();
        t.atc_model = "A346".into();
        t.a346_appr_light = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_approach, Some(true));

        // LOC-Lampe allein (lateraler Capture) zaehlt ebenfalls.
        let mut t = Telemetry::default();
        t.title = "Aerosoft A346 Pro".into();
        t.atc_model = "A346".into();
        t.a346_loc_light = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_approach, Some(true));
    }

    #[test]
    fn a346_ap_lvars_do_not_affect_other_profiles() {
        // Profile-Gate: ein Nicht-A346-Aircraft mit (theoretisch)
        // gesetzten AB_AP-LVar-Slots bleibt auf dem Standard-Pfad.
        let mut t = Telemetry::default();
        t.title = "Asobo A320 Neo".into();
        t.atc_model = "A20N".into();
        t.ap_master = false;
        t.a346_ap1_light = 1.0;
        t.a346_appr_light = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_master, Some(false));
        assert_eq!(snap.autopilot_approach, Some(false));
    }

    /// Definitive byte-level lockstep proof (QS v0.16.3): write a distinct
    /// pattern per table index (f64 = 1000+i, i32 = i, str = "S{i}") and
    /// assert each struct field parses exactly its own index value. Any
    /// offset drift / kind mismatch / mid-table insertion fails loudly —
    /// unlike the all-zero layout test above, which defaults can satisfy.
    #[test]
    fn pattern_buffer_proves_field_offsets() {
        let mut buf: Vec<u8> = Vec::new();
        for (i, f) in TELEMETRY_FIELDS.iter().enumerate() {
            match f.kind {
                FieldKind::Float64 => buf.extend_from_slice(&(1000.0 + i as f64).to_le_bytes()),
                FieldKind::Int32 => buf.extend_from_slice(&(i as i32).to_le_bytes()),
                FieldKind::String256 => {
                    let mut s = [0u8; 256];
                    let txt = format!("S{i}");
                    s[..txt.len()].copy_from_slice(txt.as_bytes());
                    buf.extend_from_slice(&s);
                }
            }
        }
        // v1.5.3: +8 (ifly_park_brake_sw) +16 (flap raster); v1.6.12:
        // +8 (SIMULATION RATE) +4 (IS SLEW ACTIVE); v1.7.x: +128
        // (16 A220-Kanaele der Gruppe J); 16.09.2026: +16 (ENG COMBUSTION:1..4);
        // 26.09.2026: +232 (29 Kanaele der Gruppe K, alle f64); Runde 2:
        // +40 (MD-11-Speedbrake x2, INI-Autobrake x3); Runde 3: +96 (12 FSS-
        // E-Jet-LVars) +16 (LIGHT LANDING ON:1/:2); A330 (26.09.2026): +16
        // (Strobe + ATC-Wahlschalter); FBW A32NX (28.09.2026): +32 (vier
        // gemessene LVars); A380 (28.09.2026): +8 (INI_FCU_HDG_DASHED);
        // Lernpaket (29.09.2026): +8 (SEMIBODY LOADFACTOR Y); Fenix-FCU-
        // Lampen (29.09.2026): +40 (AP1, AP2, A/THR, APPR, HDG gestrichelt);
        // Vref (06.10.2026): +16 (FSS-PFD-VREF, DESIGN SPEED VS0).
        // 16.10.2026: −16 (EX1 und TRANSPONDER STATE:1 in eigene
        // Definitionen, `OPTIONALE_FELDER`). FSS-FGP-Lampen (19.10.2026):
        // +40 (AP, HDG, NAV, ALT, APP). BlueBird 757 (26.10.2026): +184
        // (23 LVars). Synaptic-A220-Gegenprobe (27.10.2026): +72 (9 LVars).
        // VATSIM-Funkfeld (08.12.2026): +48 (COM STANDBY/TRANSMIT/RECEIVE je
        // :1/:2). Fenix-RMP (09.12.2026): +32 (vier N_PED_RMP-LVars).
        // 22.12.2026: +608 (76 LVars HubHop-Abgleich); 23.12.2026: +40 (5 LVars),
        // dritte Runde +128 (16 LVars). APU (23.12.2026): +16 (2 LVars).
        assert_eq!(buf.len(), 5112, "total block size");
        let t = Telemetry::from_block(&buf);

        // Identity / head sentinels.
        assert_eq!(t.title, "S0");
        assert_eq!(t.atc_model, "S1");
        assert_eq!(t.atc_id, "S2");
        assert_eq!(t.lat, 1003.0);
        assert_eq!(t.vertical_speed_fpm, 1013.0);

        // Mid-table sentinels around the bool clusters.
        assert_eq!(t.gear_position, 1026.0); // idx 26
        assert_eq!(t.n1_pct_1, 1032.0); // idx 32
        assert_eq!(t.fuel_total_lb_legacy, 1036.0); // idx 36 (EX1 → OPTIONALE_FELDER)
        assert_eq!(t.eng1_ff_pph, 1061.0); // idx 61
        assert_eq!(t.pushback_state, 1067.0); // idx 67
        assert_eq!(t.fbw_xpdr, 1078.0); // idx 78
        assert_eq!(t.fnx_autobrake_max, 1110.0); // idx 110
        assert_eq!(t.fnx_fc_flaps_lever, 1117.0); // idx 117
        assert_eq!(t.fsr_phenom_eng1_knob, 1118.0); // idx 118
        assert_eq!(t.fsr_phenom_eng2_knob, 1119.0); // idx 119

        // ---- the 13 new A346 tail fields (idx 121..133) ----
        assert!(t.eng1_combustion_ex1); // idx 120 (120 != 0)
        assert!(t.eng2_combustion_ex1); // idx 121
        assert!(t.eng3_combustion_ex1); // idx 122
        assert!(t.eng4_combustion_ex1); // idx 123
        assert_eq!(t.eng1_ff_corrected_pph, 1124.0); // idx 124
        assert_eq!(t.eng2_ff_corrected_pph, 1125.0); // idx 125
        assert_eq!(t.eng3_ff_corrected_pph, 1126.0); // idx 126
        assert_eq!(t.eng4_ff_corrected_pph, 1127.0); // idx 127
        assert_eq!(t.a346_ap1_light, 1128.0); // idx 128
        assert_eq!(t.a346_ap2_light, 1129.0); // idx 129
        assert_eq!(t.a346_athr_light, 1130.0); // idx 130
        assert_eq!(t.a346_appr_light, 1131.0); // idx 131
        assert_eq!(t.a346_loc_light, 1132.0); // idx 132

        // ---- v0.16.4: the 12 A346 full-profile tail fields
        //      (idx 134..145, all f64) ----
        assert_eq!(t.a346_seatbelt_sw, 1133.0); // idx 133
        assert_eq!(t.a346_no_smoking_sw, 1134.0); // idx 134
        assert_eq!(t.a346_antiice_engl1, 1135.0); // idx 135
        assert_eq!(t.a346_antiice_engl2, 1136.0); // idx 136
        assert_eq!(t.a346_antiice_engr1, 1137.0); // idx 137
        assert_eq!(t.a346_antiice_engr2, 1138.0); // idx 138
        assert_eq!(t.a346_antiice_wing, 1139.0); // idx 139
        assert_eq!(t.a346_antiice_probewindow, 1140.0); // idx 140
        assert_eq!(t.a346_bat1_off_light, 1141.0); // idx 141
        assert_eq!(t.a346_bat2_off_light, 1142.0); // idx 142
        assert_eq!(t.a346_autobrake_mode, 1143.0); // idx 143
        assert_eq!(t.a346_gear_lever, 1144.0); // idx 144

        // ---- the 5 new A350 tail fields (idx 146..150, v0.16.8) ----
        assert_eq!(t.a350_ap1_on, 1145.0); // idx 145
        assert_eq!(t.a350_ap2_on, 1146.0); // idx 146
        assert_eq!(t.a350_athr_light, 1147.0); // idx 147
        assert_eq!(t.a350_appr_light, 1148.0); // idx 148
        assert_eq!(t.a350_loc_light, 1149.0); // idx 149

        // ---- v0.16.10 (#Premium): 79 tail fields (idx 151..229) ----
        // Gruppe A: Fenix Premium (idx 151..163).
        assert_eq!(t.fnx_perf_v1, 1150.0); // idx 150
        assert_eq!(t.fnx_perf_vr, 1151.0); // idx 151
        assert_eq!(t.fnx_perf_v2, 1152.0); // idx 152
        assert_eq!(t.fnx_perf_flex, 1153.0); // idx 153
        assert_eq!(t.fnx_master_caution, 1154.0); // idx 154
        assert_eq!(t.fnx_master_warning, 1155.0); // idx 155
        assert_eq!(t.fnx_speedbrake_handle, 1156.0); // idx 156
        assert_eq!(t.fnx_fcu_spd_managed, 1157.0); // idx 157
        assert_eq!(t.fnx_fcu_hdg_managed, 1158.0); // idx 158
        assert_eq!(t.fnx_fcu_alt_managed, 1159.0); // idx 159
        assert_eq!(t.fnx_baro_std, 1160.0); // idx 160
        assert_eq!(t.fnx_eng1_fire, 1161.0); // idx 161
        assert_eq!(t.fnx_eng2_fire, 1162.0); // idx 162

        // Gruppe B: FBW-Familie (idx 164..180).
        assert_eq!(t.fbw_ap1_active, 1163.0); // idx 163
        assert_eq!(t.fbw_ap2_active, 1164.0); // idx 164
        assert_eq!(t.fbw_athr_status, 1165.0); // idx 165
        assert_eq!(t.fbw_athr_mode, 1166.0); // idx 166
        assert_eq!(t.fbw_fma_lateral, 1167.0); // idx 167
        assert_eq!(t.fbw_fma_vertical, 1168.0); // idx 168
        assert_eq!(t.fbw_fwc_phase, 1169.0); // idx 169
        assert_eq!(t.fbw_vspeeds_v2, 1170.0); // idx 170
        assert_eq!(t.fbw_vspeeds_vls, 1171.0); // idx 171
        assert_eq!(t.fbw_vspeeds_vapp, 1172.0); // idx 172
        assert_eq!(t.fbw_autobrake_armed_mode, 1173.0); // idx 173
        assert_eq!(t.fbw_flaps_handle_index, 1174.0); // idx 174
        assert_eq!(t.fbw_spoilers_armed, 1175.0); // idx 175
        assert_eq!(t.fbw_ground_spoilers_active, 1176.0); // idx 176
        assert_eq!(t.fbw_fcu_spd_dot, 1177.0); // idx 177
        assert_eq!(t.fbw_fcu_hdg_dot, 1178.0); // idx 178
        assert_eq!(t.fbw_fcu_alt_managed, 1179.0); // idx 179

        // Gruppe C: INI A350/A340 (idx 181..203).
        assert_eq!(t.ini_roll_mode, 1180.0); // idx 180
        assert_eq!(t.ini_pitch_mode, 1181.0); // idx 181
        assert_eq!(t.ini_throttle_mode, 1182.0); // idx 182
        assert_eq!(t.ini_v1, 1183.0); // idx 183
        assert_eq!(t.ini_vr, 1184.0); // idx 184
        assert_eq!(t.ini_v2, 1185.0); // idx 185
        assert_eq!(t.ini_vls, 1186.0); // idx 186
        assert_eq!(t.ini_vapp, 1187.0); // idx 187
        assert_eq!(t.ini_vref, 1188.0); // idx 188
        assert_eq!(t.ini_flex_temp, 1189.0); // idx 189
        assert_eq!(t.ini_lever_toga, 1190.0); // idx 190
        assert_eq!(t.ini_lever_flex_mct, 1191.0); // idx 191
        assert_eq!(t.ini_lever_cl, 1192.0); // idx 192
        assert_eq!(t.ini_flaps_handle_index, 1193.0); // idx 193
        assert_eq!(t.ini_ground_spoilers, 1194.0); // idx 194
        assert_eq!(t.ini_autobrake_engaged, 1195.0); // idx 195
        assert_eq!(t.ini_master_caution, 1196.0); // idx 196
        assert_eq!(t.ini_master_warning, 1197.0); // idx 197
        assert_eq!(t.ini_fuel_flow1_kg, 1198.0); // idx 198
        assert_eq!(t.ini_fuel_flow2_kg, 1199.0); // idx 199
        assert_eq!(t.ini_fuel_flow3_kg, 1200.0); // idx 200
        assert_eq!(t.ini_fuel_flow4_kg, 1201.0); // idx 201
        assert_eq!(t.ini_autobrake_level, 1202.0); // idx 202

        // Gruppe D: A346 Premium-Extras (idx 204..215).
        assert_eq!(t.a346_flight_phase, 1203.0); // idx 203
        assert_eq!(t.a346_fcu_spd_managed, 1204.0); // idx 204
        assert_eq!(t.a346_fcu_hdg_managed, 1205.0); // idx 205
        assert_eq!(t.a346_fcu_vs_managed, 1206.0); // idx 206
        assert_eq!(t.a346_master_warning_light, 1207.0); // idx 207
        assert_eq!(t.a346_master_caution_light, 1208.0); // idx 208
        assert_eq!(t.a346_spd_brk_lever_pos, 1209.0); // idx 209
        assert_eq!(t.a346_spoiler_lever_armed, 1210.0); // idx 210
        assert_eq!(t.a346_eng1_rev_ratio, 1211.0); // idx 211
        assert_eq!(t.a346_eng2_rev_ratio, 1212.0); // idx 212
        assert_eq!(t.a346_eng3_rev_ratio, 1213.0); // idx 213
        assert_eq!(t.a346_eng4_rev_ratio, 1214.0); // idx 214

        // Gruppe E: TFDi MD-11 (idx 216..229).
        assert_eq!(t.md11_ap_state, 1215.0); // idx 215
        assert_eq!(t.md11_ats_state, 1216.0); // idx 216
        assert_eq!(t.md11_ats_clamp, 1217.0); // idx 217
        assert_eq!(t.md11_afs_spd, 1218.0); // idx 218
        assert_eq!(t.md11_afs_hdg, 1219.0); // idx 219
        assert_eq!(t.md11_afs_alt, 1220.0); // idx 220
        assert_eq!(t.md11_afs_vs, 1221.0); // idx 221
        assert_eq!(t.md11_v1, 1222.0); // idx 222
        assert_eq!(t.md11_vr, 1223.0); // idx 223
        assert_eq!(t.md11_v2, 1224.0); // idx 224
        assert_eq!(t.md11_eng1_n1, 1225.0); // idx 225
        assert_eq!(t.md11_eng2_n1, 1226.0); // idx 226
        assert_eq!(t.md11_eng3_n1, 1227.0); // idx 227
        assert_eq!(t.md11_autobrake_sw, 1228.0); // idx 228

        // Gruppe F: iFly 737 MAX 8 (idx 230..239, v0.16.11).
        assert_eq!(t.ifly_cmd_a_light, 1229.0); // idx 229
        assert_eq!(t.ifly_cmd_b_light, 1230.0); // idx 230
        assert_eq!(t.ifly_at_arm_light, 1231.0); // idx 231
        assert_eq!(t.ifly_master_caution_light, 1232.0); // idx 232
        assert_eq!(t.ifly_fire_warning_light, 1233.0); // idx 233
        assert_eq!(t.ifly_cabin_alt_warning_light, 1234.0); // idx 234
        assert_eq!(t.ifly_eng1_reverser, 1235.0); // idx 235
        assert_eq!(t.ifly_eng2_reverser, 1236.0); // idx 236
        assert_eq!(t.ifly_speedbrakes_extended_light, 1237.0); // idx 237
        assert_eq!(t.ifly_autobrake_sw, 1238.0); // idx 238

        // Gruppe G: FSLabs A321 (idx 240..256, v0.16.14).
        assert_eq!(t.fsl_ap1_light, 1239.0); // idx 239
        assert_eq!(t.fsl_ap2_light, 1240.0); // idx 240
        assert_eq!(t.fsl_athr_light, 1241.0); // idx 241
        assert_eq!(t.fsl_appr_light, 1242.0); // idx 242
        assert_eq!(t.fsl_loc_light, 1243.0); // idx 243
        assert_eq!(t.fsl_fcu_spd, 1244.0); // idx 244
        assert_eq!(t.fsl_fcu_hdg, 1245.0); // idx 245
        assert_eq!(t.fsl_fcu_alt, 1246.0); // idx 246
        assert_eq!(t.fsl_fcu_vs, 1247.0); // idx 247
        assert_eq!(t.fsl_fcu_spd_managed, 1248.0); // idx 248
        assert_eq!(t.fsl_fcu_hdg_managed, 1249.0); // idx 249
        assert_eq!(t.fsl_fcu_alt_managed, 1250.0); // idx 250
        assert_eq!(t.fsl_fcu_spd_dashed, 1251.0); // idx 251
        assert_eq!(t.fsl_fcu_hdg_dashed, 1252.0); // idx 252
        assert_eq!(t.fsl_autobrake_lo_light, 1253.0); // idx 253
        assert_eq!(t.fsl_autobrake_med_light, 1254.0); // idx 254
        assert_eq!(t.fsl_autobrake_max_light, 1255.0); // idx 255

        // ---- v0.16.20: FSLabs A321 PREMIUM tail (idx 257..269) ----
        assert_eq!(t.fsl_park_brake_switch, 1256.0); // idx 256
        assert_eq!(t.fsl_eng1_mstr_switch, 1257.0); // idx 257
        assert_eq!(t.fsl_eng2_mstr_switch, 1258.0); // idx 258
        assert_eq!(t.fsl_wheel_chocks, 1259.0); // idx 259
        assert_eq!(t.fsl_baro_std, 1260.0); // idx 260
        assert_eq!(t.fsl_master_caution, 1261.0); // idx 261
        assert_eq!(t.fsl_master_warning, 1262.0); // idx 262
        assert_eq!(t.fsl_spd_brk_lever, 1263.0); // idx 263
        assert_eq!(t.fsl_engfire1_lt, 1264.0); // idx 264
        assert_eq!(t.fsl_engfire2_lt, 1265.0); // idx 265
        assert_eq!(t.fsl_eng1_anti_ice, 1266.0); // idx 266
        assert_eq!(t.fsl_eng2_anti_ice, 1267.0); // idx 267
        assert_eq!(t.fsl_xpdr_mode_switch, 1268.0); // idx 268
        assert_eq!(t.fsl_xpdr_on_off_switch, 1269.0); // idx 269 (Review-Fund)

        // ---- Contrail Falcon 50 PREMIUM (idx 271..274, v0.17.x) ----
        assert_eq!(t.contrail_fma_lat_active, 1270.0); // idx 270
        assert_eq!(t.contrail_fma_lat_armed, 1271.0); // idx 271
        assert_eq!(t.contrail_fma_vert_active, 1272.0); // idx 272
        assert_eq!(t.contrail_fma_vert_armed1, 1273.0); // idx 273
                                                        // Phase 2b: Autothrottle + Feuerlampen (idx 275..278).
        assert_eq!(t.contrail_autothrottle_active, 1274.0); // idx 274
        assert_eq!(t.contrail_fire_eng1, 1275.0); // idx 275
        assert_eq!(t.contrail_fire_eng2, 1276.0); // idx 276
        assert_eq!(t.contrail_fire_eng3, 1277.0); // idx 277

        // ---- Synaptic A220 (idx 279..290, aus Doku gebaut) ----
        assert_eq!(t.syn_fg_lnav, 1278.0); // idx 278
        assert_eq!(t.syn_fg_heading, 1279.0); // idx 279
        assert_eq!(t.syn_fg_approach, 1280.0); // idx 280
        assert_eq!(t.syn_fg_altitude, 1281.0); // idx 281
        assert_eq!(t.syn_fg_vnav, 1282.0); // idx 282
        assert_eq!(t.syn_fg_vs, 1283.0); // idx 283
        assert_eq!(t.syn_fg_fpa, 1284.0); // idx 284
        assert_eq!(t.syn_fg_flight_level, 1285.0); // idx 285
        assert_eq!(t.syn_caution_pba, 1286.0); // idx 286
        assert_eq!(t.syn_warning_pba, 1287.0); // idx 287
        assert_eq!(t.syn_autobrake, 1288.0); // idx 288
        assert_eq!(t.syn_flight_stage, 1289.0); // idx 289

        // ---- Synaptic A220 Erweiterung (idx 291..295, v1.3.5,
        //      Feldbefund 31.07.2026) ----
        assert_eq!(t.syn_flap_lever, 1290.0); // idx 290
        assert_eq!(t.syn_ap_master, 1291.0); // idx 291
        assert_eq!(t.syn_at_master, 1292.0); // idx 292
        assert_eq!(t.syn_seatbelt_sign, 1293.0); // idx 293
        assert_eq!(t.syn_no_smoking_sign, 1294.0); // idx 294
        assert_eq!(t.ifly_park_brake_sw, 1295.0); // idx 295
        assert_eq!(t.flap_handle_index, 1296.0); // idx 296
        assert_eq!(t.flap_num_positions, 1297.0); // idx 297

        // ---- Schwanz vor Gruppe J (idx 299..300) ----
        assert_eq!(t.simulation_rate, 1298.0); // idx 298
        assert!(t.slew_active); // idx 299 (Int32, 300 != 0)

        // ---- Synaptic A220 Vollausbau (idx 301..316, v1.7.x) ----
        // Steht HINTER dem Int32 — beweist zugleich, dass die 4-Byte-
        // Luecke die nachfolgenden f64-Offsets korrekt verschiebt.
        assert_eq!(t.syn_vapp, 1300.0); // idx 300
        assert_eq!(t.syn_vr, 1301.0); // idx 301
        assert_eq!(t.syn_flex_temp, 1302.0); // idx 302
        assert_eq!(t.syn_eng1_reverser, 1303.0); // idx 303
        assert_eq!(t.syn_eng2_reverser, 1304.0); // idx 304
        assert_eq!(t.syn_apu_switch, 1305.0); // idx 305
        assert_eq!(t.syn_wing_anti_ice, 1306.0); // idx 306
        assert_eq!(t.syn_aural_cfg_flaps, 1307.0); // idx 307
        assert_eq!(t.syn_aural_cfg_spoilers, 1308.0); // idx 308
        assert_eq!(t.syn_aural_cfg_trim, 1309.0); // idx 309
        assert_eq!(t.syn_aural_cfg_brakes, 1310.0); // idx 310
        assert_eq!(t.syn_aural_cfg_thrust_lever, 1311.0); // idx 311
        assert_eq!(t.syn_aural_cfg_sidestick, 1312.0); // idx 312
        assert_eq!(t.syn_aural_cfg_autopilot, 1313.0); // idx 313
        assert_eq!(t.syn_aural_cfg_autothrottle, 1314.0); // idx 314
        assert_eq!(t.syn_aural_glideslope, 1315.0); // idx 315
        assert!(t.eng1_combustion_state); // idx 316 (i32 = 316 → true)
        assert!(t.eng4_combustion_state); // idx 319

        // ---- Gruppe K (idx 321..354, Audit 26.09.2026 + Runde 2) ----
        // Steht hinter vier Int32 — beweist wieder die Offset-Rechnung.
        assert_eq!(t.fnx_xpdr_operation, 1320.0); // idx 320
        assert_eq!(t.fnx_xpdr_mode, 1321.0); // idx 321
        assert_eq!(t.ini_spoilers_armed, 1322.0); // idx 322
        assert_eq!(t.ini_apu_master_switch, 1323.0); // idx 323
        assert_eq!(t.ini_tcas_mode, 1324.0); // idx 324
        assert_eq!(t.ini_seatbelts_switch, 1325.0); // idx 325
        assert_eq!(t.a346_xpdr_stby_auto_on, 1326.0); // idx 326
        assert_eq!(t.a346_xpdr_tcas_mode, 1327.0); // idx 327
        assert_eq!(t.a346_apu_master_on, 1328.0); // idx 328
        assert_eq!(t.md11_xpdr_mode_kb, 1329.0); // idx 329
        assert_eq!(t.fsr_pax_switch, 1330.0); // idx 330
        assert_eq!(t.pmdg737_speedbrake_arm_sw, 1331.0); // idx 331
        assert_eq!(t.pmdg737_xpdr_mode_sw, 1332.0); // idx 332
        assert_eq!(t.pmdg737_autobrake_sw, 1333.0); // idx 333
        assert_eq!(t.pmdg737_fasten_belts_sw, 1334.0); // idx 334
        assert_eq!(t.pmdg777_speedbrake_lever_sw, 1335.0); // idx 335
        assert_eq!(t.pmdg777_xpdr_mode_sw, 1336.0); // idx 336
        assert_eq!(t.pmdg777_seat_belts_sw, 1337.0); // idx 337
        assert_eq!(t.fsl_strobe_sw, 1338.0); // idx 338
        assert_eq!(t.fsl_seatbelts_sw, 1339.0); // idx 339
        assert_eq!(t.fsl_apu_master_bot, 1340.0); // idx 340
        assert_eq!(t.ini_lights_strobe, 1341.0); // idx 341
        assert_eq!(t.ifly_xpdr_mode_sw, 1342.0); // idx 342
        assert_eq!(t.ifly_fasten_belts_sw, 1343.0); // idx 343
        assert_eq!(t.ifly_spoiler_lever, 1344.0); // idx 344
        assert_eq!(t.md11_seat_belts_sw, 1345.0); // idx 345
        assert_eq!(t.md11_spdbrk_handle, 1346.0); // idx 346
        assert_eq!(t.md11_spdbrk_rng, 1347.0); // idx 347
        assert_eq!(t.ini_autobrake_armed, 1348.0); // idx 348
        assert_eq!(t.ini_autobrake_disconnected, 1349.0); // idx 349
        assert_eq!(t.ini_btv_exit_selected, 1350.0); // idx 350
                                                     // Runde 3: FSS E-Jets (idx 352..363) vor den Standard-SimVars.
        assert_eq!(t.fss_beacon_sw, 1351.0); // idx 351
        assert_eq!(t.fss_strobe_sw, 1352.0); // idx 352
        assert_eq!(t.fss_nav_sw, 1353.0); // idx 353
        assert_eq!(t.fss_landing_l_sw, 1354.0); // idx 354
        assert_eq!(t.fss_landing_r_sw, 1355.0); // idx 355
        assert_eq!(t.fss_landing_nose_sw, 1356.0); // idx 356
        assert_eq!(t.fss_taxi_nose_sw, 1357.0); // idx 357
        assert_eq!(t.fss_taxi_side_sw, 1358.0); // idx 358
        assert_eq!(t.fss_fasten_belt_sw, 1359.0); // idx 359
        assert_eq!(t.fss_apu_master, 1360.0); // idx 360
        assert_eq!(t.fss_autobrake, 1361.0); // idx 361
        assert_eq!(t.fss_parkbrake_lever, 1362.0); // idx 362
        assert_eq!(t.fss_ap_lampe, 1363.0); // idx 363, FSS-FGP (19.10.2026)
        assert_eq!(t.fss_hdg_lampe, 1364.0); // idx 364
        assert_eq!(t.fss_nav_lampe, 1365.0); // idx 365
        assert_eq!(t.fss_alt_lampe, 1366.0); // idx 366
        assert_eq!(t.fss_app_lampe, 1367.0); // idx 367
        assert_eq!(t.ini_strobe_light_switch, 1368.0); // idx 368, A330 (26.09.2026)
        assert_eq!(t.ini_tcas_stby_state, 1369.0); // idx 369
        assert_eq!(t.zulu_time_s, 1370.0); // idx 370, Bordbuch (26.09.2026)
        assert_eq!(t.zulu_tag_im_jahr, 1371.0); // idx 371
        assert_eq!(t.zulu_jahr, 1372.0); // idx 372
        assert_eq!(t.fbw_park_brake_lever, 1373.0); // idx 373, FBW (28.09.2026)
        assert_eq!(t.fbw_apu_master, 1374.0); // idx 374
        assert_eq!(t.fbw_tcas_position, 1375.0); // idx 375
        assert_eq!(t.fbw_strobe, 1376.0); // idx 376
        assert_eq!(t.ini_fcu_hdg_dashed, 1377.0); // idx 377, A380 (28.09.2026)
        assert_eq!(t.fnx_fcu_ap1_lampe, 1378.0); // idx 378, Fenix (29.09.2026)
        assert_eq!(t.fnx_fcu_ap2_lampe, 1379.0); // idx 379
        assert_eq!(t.fnx_fcu_athr_lampe, 1380.0); // idx 380
        assert_eq!(t.fnx_fcu_appr_lampe, 1381.0); // idx 381
        assert_eq!(t.fnx_fcu_hdg_dashed, 1382.0); // idx 382
        assert_eq!(t.fss_vref, 1383.0); // idx 383, Vref (06.10.2026)
        assert_eq!(t.bbs_seatbelts_sw, 1384.0); // idx 384, BlueBird 757 (26.10.2026)
        assert_eq!(t.bbs_no_smoking_sw, 1385.0); // idx 385
        assert_eq!(t.bbs_gurt_lampe_kabine, 1386.0); // idx 386
        assert_eq!(t.bbs_beacon_sw, 1387.0); // idx 387
        assert_eq!(t.bbs_strobe_sw, 1388.0); // idx 388
        assert_eq!(t.bbs_nav_sw, 1389.0); // idx 389
        assert_eq!(t.bbs_logo_sw, 1390.0); // idx 390
        assert_eq!(t.bbs_wing_sw, 1391.0); // idx 391
        assert_eq!(t.bbs_landing_l_sw, 1392.0); // idx 392
        assert_eq!(t.bbs_landing_r_sw, 1393.0); // idx 393
        assert_eq!(t.bbs_landing_nose_sw, 1394.0); // idx 394
        assert_eq!(t.bbs_apu_sw, 1395.0); // idx 395
        assert_eq!(t.bbs_autobrake_knob, 1396.0); // idx 396
        assert_eq!(t.bbs_tcas_mode_knob, 1397.0); // idx 397
        assert_eq!(t.bbs_at_arm_switch, 1398.0); // idx 398
        assert_eq!(t.bbs_cmd_l_lampe, 1399.0); // idx 399
        assert_eq!(t.bbs_cmd_c_lampe, 1400.0); // idx 400
        assert_eq!(t.bbs_cmd_r_lampe, 1401.0); // idx 401
        assert_eq!(t.bbs_hdg_hold_lampe, 1402.0); // idx 402
        assert_eq!(t.bbs_alt_hold_lampe, 1403.0); // idx 403
        assert_eq!(t.bbs_lnav_lampe, 1404.0); // idx 404
        assert_eq!(t.bbs_loc_lampe, 1405.0); // idx 405
        assert_eq!(t.bbs_app_lampe, 1406.0); // idx 406
        assert_eq!(t.syn_nav_lights, 1407.0); // idx 407, Synaptic A220 Gegenprobe (27.10.2026)
        assert_eq!(t.syn_beacon_lights, 1408.0); // idx 408
        assert_eq!(t.syn_strobe_lights, 1409.0); // idx 409
        assert_eq!(t.syn_logo_lights, 1410.0); // idx 410
        assert_eq!(t.syn_taxi_lights, 1411.0); // idx 411
        assert_eq!(t.syn_landing_l_lights, 1412.0); // idx 412
        assert_eq!(t.syn_landing_r_lights, 1413.0); // idx 413
        assert_eq!(t.syn_landing_nose_lights, 1414.0); // idx 414
        assert_eq!(t.syn_transponder_mode, 1415.0); // idx 415
        // Fenix-RMP (09.12.2026): letzte LVars vor den riskanten SimVars.
        assert_eq!(t.fenix_rmp1_aktiv_khz, Some(1416.0)); // idx 416
        assert_eq!(t.fenix_rmp1_standby_khz, Some(1417.0)); // idx 417
        assert_eq!(t.fenix_rmp2_aktiv_khz, Some(1418.0)); // idx 418
        assert_eq!(t.fenix_rmp2_standby_khz, Some(1419.0)); // idx 419
        assert_eq!(t.ifly_hdg_sel_lampe, 1420.0); // idx 420
        assert_eq!(t.ifly_lnav_lampe, 1421.0); // idx 421
        assert_eq!(t.ifly_vor_loc_lampe, 1422.0); // idx 422
        assert_eq!(t.ifly_app_lampe, 1423.0); // idx 423
        assert_eq!(t.ifly_alt_hld_lampe, 1424.0); // idx 424
        assert_eq!(t.ifly_vnav_lampe, 1425.0); // idx 425
        assert_eq!(t.ifly_lvl_chg_lampe, 1426.0); // idx 426
        assert_eq!(t.ifly_vs_lampe, 1427.0); // idx 427
        assert_eq!(t.ifly_n1_lampe, 1428.0); // idx 428
        assert_eq!(t.ifly_speed_lampe, 1429.0); // idx 429
        assert_eq!(t.ifly_no_smoking_sw, 1430.0); // idx 430
        assert_eq!(t.ifly_wing_light_sw, 1431.0); // idx 431
        assert_eq!(t.ifly_wheel_well_light_sw, 1432.0); // idx 432
        assert_eq!(t.ifly_landing_light_1_sw, 1433.0); // idx 433
        assert_eq!(t.ifly_landing_light_2_sw, 1434.0); // idx 434
        assert_eq!(t.pmdg737_cmd_a, 1435.0); // idx 435
        assert_eq!(t.pmdg737_cmd_b, 1436.0); // idx 436
        assert_eq!(t.pmdg737_at_arm, 1437.0); // idx 437
        assert_eq!(t.pmdg737_vnav, 1438.0); // idx 438
        assert_eq!(t.pmdg737_lnav, 1439.0); // idx 439
        assert_eq!(t.pmdg737_vor_loc, 1440.0); // idx 440
        assert_eq!(t.pmdg737_lvl_chg, 1441.0); // idx 441
        assert_eq!(t.pmdg737_hdg_sel, 1442.0); // idx 442
        assert_eq!(t.pmdg737_app, 1443.0); // idx 443
        assert_eq!(t.pmdg737_alt_hold, 1444.0); // idx 444
        assert_eq!(t.pmdg737_master_caution, 1445.0); // idx 445
        assert_eq!(t.pmdg737_fire_warn, 1446.0); // idx 446
        assert_eq!(t.pmdg737_no_smoking_sw, 1447.0); // idx 447
        assert_eq!(t.pmdg777_ap_l, 1448.0); // idx 448
        assert_eq!(t.pmdg777_ap_r, 1449.0); // idx 449
        assert_eq!(t.pmdg777_at, 1450.0); // idx 450
        assert_eq!(t.pmdg777_lnav, 1451.0); // idx 451
        assert_eq!(t.pmdg777_hdg_hold, 1452.0); // idx 452
        assert_eq!(t.pmdg777_alt_hold, 1453.0); // idx 453
        assert_eq!(t.pmdg777_loc, 1454.0); // idx 454
        assert_eq!(t.pmdg777_app, 1455.0); // idx 455
        assert_eq!(t.pmdg777_master_caution, 1456.0); // idx 456
        assert_eq!(t.pmdg777_master_warning, 1457.0); // idx 457
        assert_eq!(t.pmdg777_no_smoking_sw, 1458.0); // idx 458
        assert_eq!(t.fbw_master_caution, 1459.0); // idx 459
        assert_eq!(t.fbw_master_warning, 1460.0); // idx 460
        assert_eq!(t.fbw_no_smoking_sw, 1461.0); // idx 461
        assert_eq!(t.ini_no_smoking_sw, 1462.0); // idx 462
        assert_eq!(t.ini_lights_wing, 1463.0); // idx 463
        assert_eq!(t.ini_eng_anti_ice1, 1464.0); // idx 464
        assert_eq!(t.ini_eng_anti_ice2, 1465.0); // idx 465
        assert_eq!(t.ini_eng_anti_ice3, 1466.0); // idx 466
        assert_eq!(t.ini_eng_anti_ice4, 1467.0); // idx 467
        assert_eq!(t.ini_wing_anti_ice1, 1468.0); // idx 468
        assert_eq!(t.ini_a330_eng1_anti_ice, 1469.0); // idx 469
        assert_eq!(t.ini_a330_eng2_anti_ice, 1470.0); // idx 470
        assert_eq!(t.ini_a330_wing_anti_ice, 1471.0); // idx 471
        assert_eq!(t.fsl_wing_anti_ice, 1472.0); // idx 472
        assert_eq!(t.fss_at_lampe, 1473.0); // idx 473
        assert_eq!(t.fss_eng1_ice_btn, 1474.0); // idx 474
        assert_eq!(t.fss_eng2_ice_btn, 1475.0); // idx 475
        assert_eq!(t.fss_master_caut, 1476.0); // idx 476
        assert_eq!(t.fss_master_warn, 1477.0); // idx 477
        assert_eq!(t.fss_nosmoking_schild, 1478.0); // idx 478
        assert_eq!(t.bbs_anti_ice_l, 1479.0); // idx 479
        assert_eq!(t.bbs_anti_ice_r, 1480.0); // idx 480
        assert_eq!(t.bbs_anti_ice_wing, 1481.0); // idx 481
        assert_eq!(t.bbs_vnav_lampe, 1482.0); // idx 482
        assert_eq!(t.bbs_flch_lampe, 1483.0); // idx 483
        assert_eq!(t.bbs_vs_lampe, 1484.0); // idx 484
        assert_eq!(t.bbs_spd_lampe, 1485.0); // idx 485
        assert_eq!(t.bbs_thr_lampe, 1486.0); // idx 486
        assert_eq!(t.md11_master_caution, 1487.0); // idx 487
        assert_eq!(t.md11_master_warning, 1488.0); // idx 488
        assert_eq!(t.md11_eng1_anti_ice, 1489.0); // idx 489
        assert_eq!(t.md11_eng2_anti_ice, 1490.0); // idx 490
        assert_eq!(t.md11_eng3_anti_ice, 1491.0); // idx 491
        assert_eq!(t.md11_wing_anti_ice, 1492.0); // idx 492
        assert_eq!(t.md11_no_smoking_schild, 1493.0); // idx 493
        assert_eq!(t.msatr_master_caution, 1494.0); // idx 494
        assert_eq!(t.msatr_master_warning, 1495.0); // idx 495
        assert_eq!(t.ini_level_off_lampe, 1496.0); // idx 496
        assert_eq!(t.a346_alt_lampe, 1497.0); // idx 497
        assert_eq!(t.pmdg737_ldg_einfahr_l, 1498.0); // idx 498
        assert_eq!(t.pmdg737_ldg_einfahr_r, 1499.0); // idx 499
        assert_eq!(t.pmdg737_ldg_fest_l, 1500.0); // idx 500
        assert_eq!(t.pmdg737_ldg_fest_r, 1501.0); // idx 501
        assert_eq!(t.pmdg777_ldg_l, 1502.0); // idx 502
        assert_eq!(t.pmdg777_ldg_bug, 1503.0); // idx 503
        assert_eq!(t.pmdg777_ldg_r, 1504.0); // idx 504
        assert_eq!(t.a346_ldg_schalter, 1505.0); // idx 505
        assert_eq!(t.asobo_baro_std, 1506.0); // idx 506
        assert_eq!(t.asobo_landing_1, 1507.0); // idx 507
        assert_eq!(t.asobo_landing_2, 1508.0); // idx 508
        assert_eq!(t.asobo_taxi_1, 1509.0); // idx 509
        assert_eq!(t.asobo_strobe_1, 1510.0); // idx 510
        assert_eq!(t.asobo_beacon_1, 1511.0); // idx 511
        assert_eq!(t.asobo_nav_1, 1512.0); // idx 512
        assert_eq!(t.asobo_logo_1, 1513.0); // idx 513
        assert_eq!(t.asobo_wing_1, 1514.0); // idx 514
        assert_eq!(t.asobo_pitot_1, 1515.0); // idx 515
        assert_eq!(t.asobo_ap1_status, 1516.0); // idx 516
        assert_eq!(t.ini_probe_window_heat, 1517.0); // idx 517
        assert_eq!(t.ini_loc_taste, 1518.0); // idx 518
        assert_eq!(t.ini_appr_taste, 1519.0); // idx 519
        assert_eq!(t.bbs_master_warning, 1520.0); // idx 520
        assert_eq!(t.bbs_master_caution, 1521.0); // idx 521
        assert_eq!(t.a346_wing_schalter, 1522.0); // idx 522
        assert_eq!(t.a346_strobe_schalter, 1523.0); // idx 523
        assert_eq!(t.syn_wing_insp, 1524.0); // idx 524
        assert_eq!(t.fss_insp_sw, 1525.0); // idx 525
        assert_eq!(t.fss_fma_quer, 1526.0); // idx 526
        assert_eq!(t.fss_fma_quer_arm, 1527.0); // idx 527
        assert_eq!(t.fss_fma_senkrecht, 1528.0); // idx 528
        assert_eq!(t.fss_fma_senkrecht_arm, 1529.0); // idx 529
        assert_eq!(t.fss_fma_at_status, 1530.0); // idx 530
        assert_eq!(t.fss_fma_at_aktiv, 1531.0); // idx 531
        assert_eq!(t.fss_fma_at_scharf, 1532.0); // idx 532
        assert_eq!(t.fss_ads_heater, 1533.0); // idx 533
        assert_eq!(t.bbs_auto_throttle, 1534.0); // idx 534
        assert_eq!(t.pmdg737_vs, 1535.0); // idx 535
        assert_eq!(t.ini_wing_light_sw, 1536.0); // idx 536
        assert_eq!(t.ini_athr_scharf, 1537.0); // idx 537
        assert_eq!(t.ini_mcu_hdg_lampe, 1538.0); // idx 538
        assert_eq!(t.ini_mcu_nav_lampe, 1539.0); // idx 539
        assert_eq!(t.ini_fmgs_senkrecht, 1540.0); // idx 540
        assert_eq!(t.fsl_no_smoking_sw, 1541.0); // idx 541
        assert_eq!(t.ini_track_fpa, 1542.0); // idx 542
        assert_eq!(t.ini_fcu_vs_dashed, 1543.0); // idx 543
        assert_eq!(t.std_vertical_hold, 1544.0); // idx 544
        assert_eq!(t.ini_no_mobile_sw, 1545.0); // idx 545
        assert_eq!(t.fnx_fcu_track_fpa, 1546.0); // idx 546
        assert_eq!(t.fnx_fcu_vs_dashed, 1547.0); // idx 547
        assert_eq!(t.fnx_fcu_loc_lampe, 1548.0); // idx 548
        assert_eq!(t.fsl_fcu_track_fpa, 1549.0); // idx 549
        assert_eq!(t.fsl_fcu_vs_dashed, 1550.0); // idx 550
        assert_eq!(t.fnx_apu_avail, 1551.0); // idx 551
        assert_eq!(t.syn_apu_rpm, 1552.0); // idx 552
        assert_eq!(t.semibody_loadfactor_y, Some(1553.0)); // idx 553, Lernpaket
        assert_eq!(t.roh_std_autobrake_switch_cb, 1554.0); // idx 554
        assert_eq!(t.std_cabin_seatbelts_alert, Some(1555.0)); // idx 555
        assert_eq!(t.std_light_landing_on_1, Some(1556.0)); // idx 556
        assert_eq!(t.std_light_landing_on_2, Some(1557.0)); // idx 557
        assert_eq!(t.design_vs0, Some(1558.0)); // idx 558
        assert_eq!(t.com1_standby_mhz, Some(1559.0)); // idx 559
        assert_eq!(t.com2_standby_mhz, Some(1560.0)); // idx 560
        assert_eq!(t.com1_transmit, Some(1561.0)); // idx 561
        assert_eq!(t.com2_transmit, Some(1562.0)); // idx 562
        assert_eq!(t.com1_receive, Some(1563.0)); // idx 563
        assert_eq!(t.com2_receive, Some(1564.0)); // idx 564
        assert_eq!(t.std_transponder_state, None); // → OPTIONALE_FELDER
        assert_eq!(TELEMETRY_FIELDS.len(), 565, "letzter Index 564");
    }

    #[test]
    fn contrail_fma_decode_and_combine() {
        // Bekannte Enum-Werte (hex-verifiziert) → Klartext.
        assert_eq!(contrail_fma_lateral_label(4), Some("HDG".to_string()));
        assert_eq!(contrail_fma_lateral_label(3), Some("LOC".to_string()));
        assert_eq!(contrail_fma_vertical_label(4), Some("VS".to_string()));
        assert_eq!(contrail_fma_vertical_label(11), Some("VNAV".to_string()));
        // 0 = NONE → keine Anzeige.
        assert_eq!(contrail_fma_lateral_label(0), None);
        // Unbekannter Wert → roh "#n" (Label-Bestaetigung am Live-Flug).
        assert_eq!(contrail_fma_vertical_label(6), Some("#6".to_string()));
        // Combined: nur aktiv.
        assert_eq!(
            contrail_fma_combined(4.0, 0.0, true),
            Some("HDG".to_string())
        );
        // Combined: aktiv HDG, armed LOC.
        assert_eq!(
            contrail_fma_combined(4.0, 3.0, true),
            Some("HDG (arm LOC)".to_string())
        );
        // Combined: beide NONE → None.
        assert_eq!(contrail_fma_combined(0.0, 0.0, false), None);
        // Combined vertikal: aktiv VS, armed ALT SEL.
        assert_eq!(
            contrail_fma_combined(4.0, 3.0, false),
            Some("VS (arm ALT SEL)".to_string())
        );
    }

    /// Truncated block (e.g. all 12 new tail LVars rejected by an older
    /// sim build): everything before stays correct, the tail parses to
    /// safe defaults — no offset shift bleeds into pre-existing fields.
    #[test]
    fn truncated_tail_leaves_existing_fields_intact() {
        let mut buf: Vec<u8> = Vec::new();
        for (i, f) in TELEMETRY_FIELDS.iter().enumerate() {
            match f.kind {
                FieldKind::Float64 => buf.extend_from_slice(&(1000.0 + i as f64).to_le_bytes()),
                FieldKind::Int32 => buf.extend_from_slice(&(i as i32).to_le_bytes()),
                FieldKind::String256 => buf.extend_from_slice(&[0u8; 256]),
            }
        }
        // v1.6.12: die beiden Echtheits-Felder sind jetzt der Schwanz —
        // erst die weg (f64 8 + i32 4). Ohne diesen Schritt schnitte der
        // naechste `- 24` mitten in die Klappenfelder, und die Kette darunter
        // pruefte ploetzlich etwas anderes als frueher. Genau daran ist die
        // Windows-CI nach dem Anhaengen gescheitert (19.08.2026) — der
        // pattern_buffer-Test allein haette es NICHT gefangen, der prueft nur
        // die Gesamtgroesse und einzelne Stichproben.
        // v1.7.x: die 16 A220-Kanaele der Gruppe J sind jetzt der
        // Schwanz — erst die weg (16 * 8 = 128). Ohne diesen Schritt
        // schnitte der naechste `- 12` mitten hinein und die ganze Kette
        // darunter pruefte etwas anderes. Genau dieselbe Falle wie am
        // 19.08.2026 (siehe Kommentar unten) — und sie hat auch diesmal
        // wieder ZUERST hier zugeschlagen, nicht im pattern_buffer-Test.
        // 16.09.2026: `ENG COMBUSTION:1..4` (4 * i32 = 16) ist jetzt der
        // Schwanz — dieselbe Falle ein drittes Mal, also zuerst die weg.
        // 26.09.2026: Gruppe K (29 * 8 = 232) ist jetzt der Schwanz —
        // zuerst die weg (Falle Nummer vier, siehe oben). Runde 2: zwei
        // MD-11-Speedbrake- und drei INI-Autobrake-LVars dazu → 34 * 8 = 272.
        // Runde 3: zwoelf FSS-LVars und LIGHT LANDING ON:1/:2 dazu → 48 * 8
        // = 384. A330 (26.09.2026): zwei LVars dazu → 50 * 8 = 400.
        // Bordbuch (26.09.2026): drei ZULU-Felder dazu → 53 * 8 = 424.
        // FBW A32NX (28.09.2026): vier gemessene LVars dazu → 57 * 8 = 456.
        // A380 (28.09.2026): INI_FCU_HDG_DASHED dazu → 58 * 8 = 464.
        // Lernpaket (29.09.2026): SEMIBODY LOADFACTOR Y dazu → 59 * 8 = 472.
        // Fenix-FCU-Lampen (29.09.2026): fuenf LVars dazu → 64 * 8 = 512.
        // Vref (06.10.2026): FSS-VREF und DESIGN SPEED VS0 dazu → 66 * 8 = 528.
        // 16.10.2026: TRANSPONDER STATE:1 → OPTIONALE_FELDER → 65 * 8 = 520.
        // FSS-FGP-Lampen (19.10.2026): fuenf LVars dazu → 70 * 8 = 560.
        // BlueBird 757 (26.10.2026): 23 LVars dazu → 93 * 8 = 744.
        // Synaptic-A220-Gegenprobe (27.10.2026): 9 LVars dazu → 102 * 8 = 816.
        // VATSIM-Funkfeld (08.12.2026) 6 + Fenix-RMP (09.12.2026) 4 → 112 * 8 = 896.
        // APU (23.12.2026): Fenix-AVAIL und A220-Drehzahl dazu → + 16.
        buf.truncate(buf.len() - 1960);
        let t = Telemetry::from_block(&buf);
        assert!(t.eng4_combustion_state, "ENG COMBUSTION intakt");
        assert_eq!(
            t.semibody_loadfactor_y, None,
            "zweiter G-Kanal = kein erfundenes 0 g"
        );
        assert_eq!(t.fnx_xpdr_operation, 0.0, "Gruppe K = sicherer Default");
        assert_eq!(
            t.std_transponder_state, None,
            "Gruppe K = sicherer Default (kein erfundenes OFF)"
        );
        assert_eq!(t.fss_parkbrake_lever, 0.0, "Runde 3 = sicherer Default");
        assert_eq!(t.fss_ap_lampe, 0.0, "FSS-FGP = sicherer Default");
        assert_eq!(t.ini_tcas_stby_state, 0.0, "A330 = sicherer Default");
        assert_eq!(t.fbw_park_brake_lever, 0.0, "FBW A32NX = sicherer Default");
        assert_eq!(t.ini_fcu_hdg_dashed, 0.0, "A380 = sicherer Default");
        assert_eq!(t.fnx_fcu_ap1_lampe, 0.0, "Fenix-FCU = sicherer Default");
        assert_eq!(t.fnx_fcu_hdg_dashed, 0.0, "Fenix-FCU = sicherer Default");
        assert_eq!(t.syn_nav_lights, 0.0, "A220-Gegenprobe = sicherer Default");
        assert_eq!(t.syn_transponder_mode, 0.0, "A220-Gegenprobe = sicherer Default");
        assert_eq!(
            t.std_light_landing_on_2, None,
            "Runde 3 = kein erfundener Wert"
        );

        buf.truncate(buf.len() - 16);
        let t = Telemetry::from_block(&buf);
        assert_eq!(t.syn_aural_glideslope, 1315.0, "Gruppe J intakt");
        assert!(
            !t.eng1_combustion_state,
            "ENG COMBUSTION = sicherer Default"
        );
        assert!(
            !t.eng4_combustion_state,
            "ENG COMBUSTION = sicherer Default"
        );

        buf.truncate(buf.len() - 128);
        let t = Telemetry::from_block(&buf);
        assert_eq!(t.simulation_rate, 1298.0, "Echtheits-Feld intakt");
        assert!(t.slew_active, "Echtheits-Feld intakt");
        assert_eq!(t.syn_vapp, 0.0, "Gruppe J = sicherer Default");
        assert_eq!(t.syn_aural_glideslope, 0.0, "Gruppe J = sicherer Default");

        buf.truncate(buf.len() - 12);
        let t = Telemetry::from_block(&buf);
        assert_eq!(t.flap_num_positions, 1297.0, "letztes Klappenfeld intakt");
        assert_eq!(
            t.simulation_rate, 0.0,
            "fehlender Schwanz = sicherer Default"
        );
        assert!(!t.slew_active, "fehlender Schwanz = sicherer Default");

        // v1.5.3: dann die drei Schwanzfelder davor weg (3*8) ...
        buf.truncate(buf.len() - 24);
        let t = Telemetry::from_block(&buf);
        assert_eq!(t.syn_no_smoking_sign, 1294.0); // letztes A220-Feld intakt
        assert_eq!(t.ifly_park_brake_sw, 0.0); // fehlender Schwanz = sicherer Default
        assert_eq!(t.flap_handle_index, 0.0);
        assert_eq!(t.flap_num_positions, 0.0); // 0 Rasten -> Mapping liefert None
                                               // v1.3.5: drop the 5 Synaptic A220 extension tail fields (5*8).
        buf.truncate(buf.len() - 40);
        let t = Telemetry::from_block(&buf);
        assert_eq!(t.syn_flight_stage, 1289.0); // last original A220 field intact
        assert_eq!(t.syn_flap_lever, 0.0); // extension tail = safe defaults
        assert_eq!(t.syn_no_smoking_sign, 0.0);

        // Synaptic A220: drop the 12 new tail fields (12*8).
        buf.truncate(buf.len() - 96);
        let t = Telemetry::from_block(&buf);
        assert_eq!(t.contrail_fire_eng3, 1277.0); // last Contrail field intact
        assert_eq!(t.syn_fg_lnav, 0.0); // A220 tail = safe defaults
        assert_eq!(t.syn_flight_stage, 0.0);

        // Drop the whole premium tail after the v0.16.14 FSL group: 14
        // FSLabs PREMIUM fields (v0.16.20) + 8 Contrail FA50 fields (v0.17.x:
        // 4 FMA + 4 Phase-2b) = 22 fields * 8 = 176 bytes. Everything up to
        // the v0.16.14 FSL group stays intact, the new premium slots parse
        // to safe defaults.
        buf.truncate(buf.len() - 176);
        let t = Telemetry::from_block(&buf);
        assert_eq!(t.fsl_autobrake_max_light, 1255.0); // last v0.16.14 field intact
        assert_eq!(t.ifly_autobrake_sw, 1238.0); // v0.16.11 layer intact
        assert_eq!(t.fsl_park_brake_switch, 0.0); // premium tail = safe defaults
        assert_eq!(t.fsl_eng1_mstr_switch, 0.0);
        assert_eq!(t.fsl_xpdr_mode_switch, 0.0);
        assert_eq!(t.fsl_xpdr_on_off_switch, 0.0);
        assert_eq!(t.contrail_fma_lat_active, 0.0); // Contrail FA50 tail = safe defaults
        assert_eq!(t.contrail_fma_vert_armed1, 0.0);
        assert_eq!(t.contrail_autothrottle_active, 0.0);
        assert_eq!(t.contrail_fire_eng3, 0.0);

        // v0.16.14: drop the 17 FSLabs tail fields (17*8).
        buf.truncate(buf.len() - 136);
        let t = Telemetry::from_block(&buf);
        assert_eq!(t.ifly_autobrake_sw, 1238.0); // last v0.16.11 field intact
        assert_eq!(t.md11_autobrake_sw, 1228.0); // v0.16.10 layer intact
        assert_eq!(t.fsl_ap1_light, 0.0); // FSL tail = safe defaults
        assert_eq!(t.fsl_fcu_vs, 0.0);
        assert_eq!(t.fsl_autobrake_max_light, 0.0);

        // v0.16.11: drop the 10 iFly tail fields (10*8).
        buf.truncate(buf.len() - 80);
        let t = Telemetry::from_block(&buf);
        assert_eq!(t.md11_autobrake_sw, 1228.0); // last v0.16.10 field intact
        assert_eq!(t.fnx_perf_v1, 1150.0); // first premium field intact
        assert_eq!(t.ifly_cmd_a_light, 0.0); // iFly tail = safe defaults
        assert_eq!(t.ifly_cabin_alt_warning_light, 0.0);
        assert_eq!(t.ifly_autobrake_sw, 0.0);

        // v0.16.10 (#Premium): drop the 79 premium tail fields (79*8).
        buf.truncate(buf.len() - 632);
        let t = Telemetry::from_block(&buf);
        assert_eq!(t.a350_loc_light, 1149.0); // last v0.16.8 field intact
        assert_eq!(t.a346_gear_lever, 1144.0); // v0.16.4 layer intact
                                               // Premium tail = safe defaults (first + last of each group).
        assert_eq!(t.fnx_perf_v1, 0.0);
        assert_eq!(t.fnx_eng2_fire, 0.0);
        assert_eq!(t.fbw_ap1_active, 0.0);
        assert_eq!(t.fbw_fcu_alt_managed, 0.0);
        assert_eq!(t.ini_roll_mode, 0.0);
        assert_eq!(t.ini_autobrake_level, 0.0);
        assert_eq!(t.a346_flight_phase, 0.0);
        assert_eq!(t.a346_eng4_rev_ratio, 0.0);
        assert_eq!(t.md11_ap_state, 0.0);
        assert_eq!(t.md11_autobrake_sw, 0.0);

        // v0.16.8: drop the 5 new A350 tail fields (5*8).
        buf.truncate(buf.len() - 40);
        let t = Telemetry::from_block(&buf);
        assert_eq!(t.a346_gear_lever, 1144.0); // last v0.16.4 field intact
        assert_eq!(t.a350_ap1_on, 0.0); // A350 tail = safe defaults
        assert_eq!(t.a350_loc_light, 0.0);

        // v0.16.4: drop the 12 A346 full-profile tail fields (12*8).
        buf.truncate(buf.len() - 96);
        let t = Telemetry::from_block(&buf);
        assert_eq!(t.fsr_phenom_eng2_knob, 1119.0); // pre-v0.16.3 field intact
        assert_eq!(t.a346_loc_light, 1132.0); // last pre-existing field intact
        assert_eq!(t.a346_seatbelt_sw, 0.0); // new tail = safe defaults
        assert_eq!(t.a346_bat1_off_light, 0.0);
        assert_eq!(t.a346_gear_lever, 0.0);

        // Deeper truncation (both A346 tails gone, = a v0.16.2-era
        // block): the v0.13.x layout still parses intact.
        buf.truncate(buf.len() - 88); // also drop the v0.16.3 tail (4*4 + 9*8)
        let t = Telemetry::from_block(&buf);
        assert_eq!(t.fsr_phenom_eng2_knob, 1119.0);
        assert!(!t.eng1_combustion_ex1); // v0.16.3 tail = safe defaults
        assert_eq!(t.eng1_ff_corrected_pph, 0.0);
        assert_eq!(t.a346_loc_light, 0.0);
        assert_eq!(t.a346_gear_lever, 0.0);
    }

    // ---- v0.16.4: Aerosoft A346 full profile (Signs, Anti-Ice, BAT,
    // Autobrake, Gear-Lever, A/THR) ----

    /// Minimal A346-profile Telemetry. Standard SimVars stay at their
    /// defaults so any mapped value is unambiguously LVar-sourced.
    fn a346_telemetry() -> Telemetry {
        let mut t = Telemetry::default();
        t.title = "Aerosoft A346 Pro".into();
        t.atc_model = "A346".into();
        t
    }

    #[test]
    fn a346_signs_map_from_overhead_switches() {
        // Seatbelt 1 / No-Smoking 2 → beide Some, geclamped 0..=2.
        let mut t = a346_telemetry();
        t.a346_seatbelt_sw = 1.0;
        t.a346_no_smoking_sw = 2.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.seatbelts_sign, Some(1));
        assert_eq!(snap.no_smoking_sign, Some(2));

        // Clamp: Werte ausserhalb des Kontrakts werden eingefangen.
        let mut t = a346_telemetry();
        t.a346_seatbelt_sw = 7.0;
        t.a346_no_smoking_sw = -3.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.seatbelts_sign, Some(2));
        assert_eq!(snap.no_smoking_sign, Some(0));

        // Beide aus → Some(0), nicht None (das Profil LIEFERT Signs).
        let snap = telemetry_to_snapshot(a346_telemetry(), Simulator::Msfs2024);
        assert_eq!(snap.seatbelts_sign, Some(0));
        assert_eq!(snap.no_smoking_sign, Some(0));
    }

    #[test]
    fn a346_engine_anti_ice_any_of_four_switches() {
        // Jeder einzelne der 4 Schalter reicht fuer "any on".
        for set in [
            |t: &mut Telemetry| t.a346_antiice_engl1 = 1.0,
            |t: &mut Telemetry| t.a346_antiice_engl2 = 1.0,
            |t: &mut Telemetry| t.a346_antiice_engr1 = 1.0,
            |t: &mut Telemetry| t.a346_antiice_engr2 = 1.0,
        ] {
            let mut t = a346_telemetry();
            set(&mut t);
            let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
            assert_eq!(snap.engine_anti_ice, Some(true));
        }

        // Alle aus → Some(false). Die Standard-SimVars (eng1_anti_ice
        // etc.) duerfen unter A346 NICHT durchschlagen.
        let mut t = a346_telemetry();
        t.eng1_anti_ice = true; // Standard-SimVar-Slot (tot auf der A346)
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.engine_anti_ice, Some(false));
    }

    #[test]
    fn a346_wing_anti_ice_from_lvar() {
        let mut t = a346_telemetry();
        t.a346_antiice_wing = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.wing_anti_ice, Some(true));

        let snap = telemetry_to_snapshot(a346_telemetry(), Simulator::Msfs2024);
        assert_eq!(snap.wing_anti_ice, Some(false));
    }

    // v0.19.x FIX: `>= 0.0` was a tautology for a 0/1-valued LVar (both
    // AUTO and ON satisfy it) — pitot heat used to report unconditionally
    // ON, even cold-and-dark with zero electrical power. AUTO (0) now
    // means "heat active only while an engine is running", matching the
    // comment's own stated (but previously unimplemented) semantics.
    #[test]
    fn a346_pitot_heat_auto_is_off_cold_and_dark() {
        let snap = telemetry_to_snapshot(a346_telemetry(), Simulator::Msfs2024);
        assert_eq!(snap.pitot_heat, Some(false));
    }

    #[test]
    fn a346_pitot_heat_auto_is_on_once_an_engine_is_running() {
        let mut t = a346_telemetry();
        t.eng1_combustion_ex1 = true; // A346 drives the EX1 combustion variant
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.pitot_heat, Some(true));
    }

    #[test]
    fn a346_pitot_heat_on_position_is_always_on_regardless_of_engines() {
        let mut t = a346_telemetry();
        t.a346_antiice_probewindow = 1.0; // explicit ON
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.pitot_heat, Some(true));
    }

    // Same fix, same bug pattern, on the Fenix A320 path.
    #[test]
    fn fenix_pitot_heat_auto_is_off_cold_and_dark() {
        let snap = telemetry_to_snapshot(fenix_telemetry(0.0, 0.0, 0.0, 0.0), Simulator::Msfs2024);
        assert_eq!(snap.pitot_heat, Some(false));
    }

    #[test]
    fn fenix_pitot_heat_auto_is_on_once_an_engine_is_running() {
        let mut t = fenix_telemetry(0.0, 0.0, 0.0, 0.0);
        t.eng1_combustion_ex1 = true;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.pitot_heat, Some(true));
    }

    #[test]
    fn fenix_pitot_heat_on_position_is_always_on_regardless_of_engines() {
        let mut t = fenix_telemetry(0.0, 0.0, 0.0, 0.0);
        t.fnx_probe_heat = 1.0; // explicit ON
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.pitot_heat, Some(true));
    }

    #[test]
    fn a346_battery_master_inverted_from_off_lights() {
        // KERN-INVERSION: `AB_VC_OVH_ELEC_BAT{1,2}_OFF` sind die
        // "OFF"-Annunciator-Lampen — Lampe AN (1) heisst Batterie AUS.

        // Cold & Dark: beide OFF-Lampen leuchten → Batterien AUS.
        let mut t = a346_telemetry();
        t.a346_bat1_off_light = 1.0;
        t.a346_bat2_off_light = 1.0;
        t.battery_master = true; // Standard-SimVar darf nicht durchschlagen
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.battery_master, Some(false));

        // Eine Batterie an (deren OFF-Lampe erloschen) → Master an.
        let mut t = a346_telemetry();
        t.a346_bat1_off_light = 0.0;
        t.a346_bat2_off_light = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.battery_master, Some(true));

        // Beide an (beide Lampen aus) → Master an.
        let snap = telemetry_to_snapshot(a346_telemetry(), Simulator::Msfs2024);
        assert_eq!(snap.battery_master, Some(true));
    }

    #[test]
    fn a346_autobrake_mode_enum_maps_to_fenix_labels() {
        let cases = [
            (0.0, Some("OFF")),
            (1.0, Some("LO")),
            (2.0, Some("MED")),
            (3.0, Some("MAX")),
            // Unbekannte Enum-Werte → None, kein erfundenes Label.
            (4.0, None),
            (-1.0, None),
        ];
        for (mode, expected) in cases {
            let mut t = a346_telemetry();
            t.a346_autobrake_mode = mode;
            let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
            assert_eq!(
                snap.autobrake.as_deref(),
                expected,
                "AB_AutoBrake_Mode={mode}"
            );
        }
    }

    #[test]
    fn a346_gear_position_from_selector_lever() {
        // v0.13.17-Befund: die Standard-SimVar klemmt bei der A346 auf
        // "down" — unter dem A346-Profil zaehlt NUR der Lever-LVar.
        let mut t = a346_telemetry();
        t.gear_position = 1.0; // Standard-SimVar klemmt auf down
        t.a346_gear_lever = 0.0; // Lever = UP
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(
            snap.gear_position, 0.0,
            "lever up must win over stuck SimVar"
        );

        let mut t = a346_telemetry();
        t.gear_position = 1.0;
        t.a346_gear_lever = 1.0; // Lever = DOWN
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.gear_position, 1.0);
    }

    #[test]
    fn gear_lever_does_not_affect_other_profiles() {
        // Nicht-A346: Standard `GEAR POSITION` bleibt die Quelle, der
        // (dort tote) Lever-LVar-Slot wird ignoriert.
        let mut t = Telemetry::default();
        t.title = "Asobo A320 Neo".into();
        t.atc_model = "A20N".into();
        t.gear_position = 0.0; // Standard sagt UP
        t.a346_gear_lever = 1.0; // LVar-Slot (theoretisch) gesetzt
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.gear_position, 0.0);

        let mut t = Telemetry::default();
        t.gear_position = 1.0;
        t.a346_gear_lever = 0.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.gear_position, 1.0);
    }

    #[test]
    fn autothrottle_maps_for_a346_and_fenix_none_elsewhere() {
        // A346: ATHR-Annunciator-Lampe (seit v0.16.3 subscribed).
        let mut t = a346_telemetry();
        t.a346_athr_light = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autothrottle_on, Some(true));
        let snap = telemetry_to_snapshot(a346_telemetry(), Simulator::Msfs2024);
        assert_eq!(snap.autothrottle_on, Some(false));

        // Fenix: Lampe `L:I_FCU_ATHR` (gemessen 29.09.2026: 1/0/1).
        let mut t = Telemetry::default();
        t.title = "FenixA320 CFM SL".into();
        t.atc_model = "A320".into();
        t.fnx_fcu_athr_lampe = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autothrottle_on, Some(true));
        // Gegenprobe: Lampe aus, nur die Taste `L:S_FCU_ATHR` gedrueckt
        // (Tastendruck, kein Zustand) → aus.
        let mut t = Telemetry::default();
        t.title = "FenixA320 CFM SL".into();
        t.atc_model = "A320".into();
        t.fnx_fcu_athr = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autothrottle_on, Some(false));

        // Default-Profil: None — auch wenn die (toten) LVar-Slots
        // zufaellig Werte tragen.
        let mut t = Telemetry::default();
        t.title = "Asobo A320 Neo".into();
        t.atc_model = "A20N".into();
        t.a346_athr_light = 1.0;
        t.fnx_fcu_athr = 1.0;
        t.fnx_fcu_athr_lampe = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autothrottle_on, None);
    }

    /// Fenix-FCU aus der Messung vom 29.09.2026 (FenixA320 CFM WF, Pilot 25,
    /// Reiseflug, Einreichung 2eef246e). Rohwerte je Stellung wie gemessen;
    /// die Standard-AP-SimVars standen in allen Schritten still (false).
    fn fenix_fcu(ap1: f64, ap2: f64, appr: f64, hdg_dashed: f64) -> SimSnapshot {
        let mut t = Telemetry::default();
        t.title = "FenixA320 CFM WF".into();
        t.atc_model = "A320".into();
        t.fnx_fcu_ap1_lampe = ap1;
        t.fnx_fcu_ap2_lampe = ap2;
        t.fnx_fcu_appr_lampe = appr;
        t.fnx_fcu_hdg_dashed = hdg_dashed;
        telemetry_to_snapshot(t, Simulator::Msfs2024)
    }

    #[test]
    fn fenix_ap_aus_den_fcu_lampen_gemessen() {
        // Schritt „ap2": nur AP1 (AP1 1, AP2 0) → nur AP2 (0/1) → nur AP1.
        for (ap1, ap2) in [(1.0, 0.0), (0.0, 1.0), (1.0, 0.0)] {
            let snap = fenix_fcu(ap1, ap2, 0.0, 1.0);
            assert_eq!(snap.autopilot_master, Some(true), "AP1 {ap1} AP2 {ap2}");
        }
        // Schritt „autoland": beide APs (AP1 1, AP2 1) bleibt eingerastet.
        assert_eq!(fenix_fcu(1.0, 1.0, 1.0, 1.0).autopilot_master, Some(true));
        // Gegenprobe: beide Lampen aus → AP aus, auch mit gestricheltem
        // HDG-Fenster (FD allein) — kein NAV/HDG ohne AP.
        let aus = fenix_fcu(0.0, 0.0, 0.0, 1.0);
        assert_eq!(aus.autopilot_master, Some(false));
        assert_eq!(aus.autopilot_nav, Some(false));
        assert_eq!(aus.autopilot_heading, Some(false));
        let aus = fenix_fcu(0.0, 0.0, 0.0, 0.0);
        assert_eq!(aus.autopilot_heading, Some(false));
    }

    #[test]
    fn fenix_nav_hdg_und_appr_gemessen() {
        // Schritt „lateral": HDG-Fenster gestrichelt 1/0/1 = NAV → HDG → NAV.
        let nav = fenix_fcu(1.0, 0.0, 0.0, 1.0);
        assert_eq!(nav.autopilot_nav, Some(true));
        assert_eq!(nav.autopilot_heading, Some(false));
        let hdg = fenix_fcu(1.0, 0.0, 0.0, 0.0);
        assert_eq!(hdg.autopilot_nav, Some(false));
        assert_eq!(hdg.autopilot_heading, Some(true));
        // Schritt „anflug": APPR-Lampe 0/1/0 (aus HDG heraus gedrueckt).
        assert_eq!(
            fenix_fcu(1.0, 0.0, 0.0, 0.0).autopilot_approach,
            Some(false)
        );
        let appr = fenix_fcu(1.0, 0.0, 1.0, 0.0);
        assert_eq!(appr.autopilot_approach, Some(true));
        assert_eq!(appr.autopilot_nav, Some(false));
    }

    #[test]
    fn fenix_tasten_allein_sind_kein_zustand() {
        // Gegenprobe zur Messung: die Tasten `L:S_FCU_AP1/APPR/ATHR` gingen
        // in keinem Schritt mit. Tastendruck ohne Lampe → alles aus.
        let mut t = Telemetry::default();
        t.title = "FenixA320 CFM WF".into();
        t.atc_model = "A320".into();
        t.fnx_fcu_ap1 = 1.0;
        t.fnx_fcu_ap2 = 1.0;
        t.fnx_fcu_appr = 1.0;
        t.fnx_fcu_athr = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_master, Some(false));
        assert_eq!(snap.autopilot_approach, Some(false));
        assert_eq!(snap.autothrottle_on, Some(false));
    }

    #[test]
    fn fenix_lampen_gelten_fuer_a319_und_a321() {
        // Eine FenixSystem-Logik fuer die ganze Familie (siehe Mapping).
        for (titel, icao) in [
            ("FenixA319 CFM WF HD", "A319"),
            ("FenixA321 IAE SL SC", "A321"),
        ] {
            let mut t = Telemetry::default();
            t.title = titel.into();
            t.atc_model = icao.into();
            t.fnx_fcu_ap2_lampe = 1.0;
            t.fnx_fcu_athr_lampe = 1.0;
            let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
            assert!(snap.aircraft_profile.is_fenix(), "{titel}");
            assert_eq!(snap.autopilot_master, Some(true), "{titel}");
            assert_eq!(snap.autothrottle_on, Some(true), "{titel}");
        }
    }

    #[test]
    fn fenix_lampen_wirken_nicht_auf_andere_muster() {
        // Tote Fenix-LVars auf einem Nicht-Fenix-Airbus aendern nichts.
        let mut t = Telemetry::default();
        t.title = "Asobo A320 Neo".into();
        t.atc_model = "A20N".into();
        t.fnx_fcu_ap1_lampe = 1.0;
        t.fnx_fcu_appr_lampe = 1.0;
        t.fnx_fcu_hdg_dashed = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_master, Some(false));
        assert_eq!(snap.autopilot_approach, Some(false));
        assert_eq!(snap.autopilot_nav, Some(false));
    }

    #[test]
    fn a346_full_profile_does_not_affect_other_profiles() {
        // Profile-Gate-Beweis: ein Default-Profil-Aircraft mit (theore-
        // tisch) gesetzten A346-LVar-Slots bleibt byte-fuer-byte auf
        // dem Standard-SimVar-Pfad.
        let mut t = Telemetry::default();
        t.title = "Asobo A320 Neo".into();
        t.atc_model = "A20N".into();
        t.a346_seatbelt_sw = 2.0;
        t.a346_no_smoking_sw = 2.0;
        t.a346_antiice_engl1 = 1.0;
        t.a346_antiice_wing = 1.0;
        t.a346_antiice_probewindow = 1.0;
        t.a346_bat1_off_light = 1.0;
        t.a346_bat2_off_light = 1.0;
        t.a346_autobrake_mode = 3.0;
        // Standard-SimVars in einen definierten Zustand setzen.
        t.battery_master = true;
        t.pitot_heat = false;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.seatbelts_sign, None);
        assert_eq!(snap.no_smoking_sign, None);
        assert_eq!(snap.engine_anti_ice, Some(false)); // Standard eng1..4
        assert_eq!(snap.wing_anti_ice, Some(false)); // Standard deice
        assert_eq!(snap.pitot_heat, Some(false)); // Standard SimVar
        assert_eq!(snap.battery_master, Some(true)); // Standard, NICHT invertiert
        assert_eq!(snap.autobrake, None);
        assert_eq!(snap.autothrottle_on, None);
    }

    // ---- v0.16.8: iniBuilds A350 AP/A-THR (HubHop-LVars) ----

    #[test]
    fn a350_ap_master_from_fcu_leds() {
        let mut t = Telemetry::default();
        t.title = "iniBuilds A350-900".into();
        t.atc_model = "A359".into();
        t.a350_ap1_on = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_master, Some(true));

        let mut t = Telemetry::default();
        t.title = "iniBuilds A350-900".into();
        t.atc_model = "A359".into();
        t.a350_ap2_on = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_master, Some(true));

        // beide LEDs aus + Standard tot → false (Status quo)
        let mut t = Telemetry::default();
        t.title = "iniBuilds A350-900".into();
        t.atc_model = "A359".into();
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_master, Some(false));
    }

    #[test]
    fn a350_athr_and_approach_from_leds() {
        let mut t = Telemetry::default();
        t.title = "iniBuilds A350-900".into();
        t.atc_model = "A359".into();
        t.a350_athr_light = 1.0;
        t.a350_loc_light = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autothrottle_on, Some(true));
        assert_eq!(snap.autopilot_approach, Some(true));
    }

    #[test]
    fn a350_lvars_do_not_affect_other_profiles() {
        // Profil-Gate: ein Default-Aircraft mit (theoretisch) gesetzten
        // A350-LVar-Slots bleibt auf dem Standard-Pfad.
        let mut t = Telemetry::default();
        t.title = "Asobo C172".into();
        t.atc_model = "C172".into();
        t.a350_ap1_on = 1.0;
        t.a350_athr_light = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_master, Some(false));
        assert_eq!(snap.autothrottle_on, None);
    }

    // ==== v0.16.10 (#Premium): Cockpit-Tiefendaten (Gruppen A-E) ====

    fn fbw_telemetry() -> Telemetry {
        let mut t = Telemetry::default();
        t.title = "FlyByWire A32NX".into();
        t.atc_model = "A20N".into();
        t
    }

    fn contrail_telemetry() -> Telemetry {
        let mut t = Telemetry::default();
        t.title = "Contrail Falcon 50".into();
        t.atc_model = "FA50".into();
        t
    }

    #[test]
    fn contrail_premium_mapping() {
        // FMA aktiv HDG/VS, Autothrottle an, Triebwerk 2 in Flammen.
        let mut t = contrail_telemetry();
        t.contrail_fma_lat_active = 4.0; // HDG
        t.contrail_fma_vert_active = 4.0; // VS
        t.contrail_autothrottle_active = 1.0;
        t.contrail_fire_eng2 = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.fma_lateral_mode.as_deref(), Some("HDG"));
        assert_eq!(snap.fma_vertical_mode.as_deref(), Some("VS"));
        assert_eq!(snap.autothrottle_on, Some(true));
        assert_eq!(snap.master_warning, Some(true)); // Feuer = rote Master-Klasse
        assert_eq!(snap.aircraft_icao.as_deref(), Some("FA50"));

        // Alles ruhig: Autothrottle aus, kein Feuer, kein FMA-Mode.
        let snap = telemetry_to_snapshot(contrail_telemetry(), Simulator::Msfs2024);
        assert_eq!(snap.autothrottle_on, Some(false));
        assert_eq!(snap.master_warning, Some(false));
        assert_eq!(snap.fma_lateral_mode, None);
    }

    #[test]
    fn contrail_premium_lvars_do_not_leak_to_default_profile() {
        // Ein Nicht-Contrail-Flieger (Default) darf die CTL_FA50-Felder
        // NICHT als Snapshot-Werte bekommen (Phantom-Schutz wie M4).
        let mut t = Telemetry::default();
        t.title = "Asobo Longitude".into();
        t.atc_model = "LJ60".into();
        t.contrail_autothrottle_active = 1.0; // toter LVar auf fremdem Flieger
        t.contrail_fire_eng1 = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autothrottle_on, None);
        assert_eq!(snap.master_warning, None);
    }

    fn fenix_premium_telemetry() -> Telemetry {
        let mut t = Telemetry::default();
        t.title = "FenixA320 CFM SL".into();
        t.atc_model = "A320".into();
        t
    }

    fn ini_a350_telemetry() -> Telemetry {
        let mut t = Telemetry::default();
        t.title = "iniBuilds A350-900".into();
        t.atc_model = "A359".into();
        t
    }

    fn ini_a340_telemetry() -> Telemetry {
        let mut t = Telemetry::default();
        t.title = "iniBuilds A340-300".into();
        t.atc_model = "A343".into();
        t
    }

    fn md11_telemetry() -> Telemetry {
        let mut t = Telemetry::default();
        t.title = "TFDi Design MD-11".into();
        t.atc_model = "MD11".into();
        t
    }

    #[test]
    fn fbw_fma_labels_documented_enum_and_unknown_fallback() {
        // Dokumentierte Enum-Werte → PFD-Labels.
        let mut t = fbw_telemetry();
        t.fbw_fma_lateral = 20.0; // NAV
        t.fbw_fma_vertical = 30.0; // G/S*
        t.fbw_athr_mode = 7.0; // SPEED
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.fma_lateral_mode.as_deref(), Some("NAV"));
        assert_eq!(snap.fma_vertical_mode.as_deref(), Some("G/S*"));
        assert_eq!(snap.fma_thrust_mode.as_deref(), Some("SPEED"));

        // Unbekannte Enum-Werte → "#{n}" (nicht verworfen).
        let mut t = fbw_telemetry();
        t.fbw_fma_lateral = 99.0;
        t.fbw_fma_vertical = 77.0;
        t.fbw_athr_mode = 42.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.fma_lateral_mode.as_deref(), Some("#99"));
        assert_eq!(snap.fma_vertical_mode.as_deref(), Some("#77"));
        assert_eq!(snap.fma_thrust_mode.as_deref(), Some("#42"));

        // 0 = kein Mode → None.
        let snap = telemetry_to_snapshot(fbw_telemetry(), Simulator::Msfs2024);
        assert_eq!(snap.fma_lateral_mode, None);
        assert_eq!(snap.fma_vertical_mode, None);
        assert_eq!(snap.fma_thrust_mode, None);
    }

    #[test]
    fn fbw_athr_status_active_vs_armed_semantics() {
        // Status 1 = ARMED (TOGA-Takeoff, Lever manuell) — zaehlt
        // NICHT als "A/THR on". Erst Status >= 2 (ACTIVE) ist on.
        let mut t = fbw_telemetry();
        t.fbw_athr_status = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autothrottle_on, Some(false));

        let mut t = fbw_telemetry();
        t.fbw_athr_status = 2.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autothrottle_on, Some(true));

        // v0.16.10 QS (M4): Status 0 → None (toter LVar auf einem
        // marker-losen Nicht-FBW-A339 darf kein Phantom-Some(false)
        // produzieren).
        let snap = telemetry_to_snapshot(fbw_telemetry(), Simulator::Msfs2024);
        assert_eq!(snap.autothrottle_on, None);
    }

    /// v0.16.10 QS (M4) Defense-in-Depth: ein Nicht-FBW-A339 (ICAO-
    /// Fallback, A32NX_-LVars tot) muss AP-Sub-Modes weiterhin ueber
    /// die Standard-SimVars melden — das ODER faengt den Fall.
    #[test]
    fn fbw_ap_submodes_or_standard_simvars() {
        let mut t = fbw_telemetry();
        t.ap_heading = true;
        t.ap_altitude = true;
        t.ap_nav = true;
        t.ap_approach = true;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_heading, Some(true));
        assert_eq!(snap.autopilot_altitude, Some(true));
        assert_eq!(snap.autopilot_nav, Some(true));
        assert_eq!(snap.autopilot_approach, Some(true));

        // FBW-LVars allein genuegen weiterhin (kein Regress).
        let mut t = fbw_telemetry();
        t.fbw_ap_hdg = 1.0;
        t.fbw_ap_appr = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_heading, Some(true));
        assert_eq!(snap.autopilot_approach, Some(true));
        assert_eq!(snap.autopilot_altitude, Some(false));
    }

    #[test]
    fn fbw_ap_master_from_ap1_or_ap2_lvars() {
        // AP1-LVar allein reicht (kombinierter Active-LVar + Standard
        // beide tot).
        let mut t = fbw_telemetry();
        t.fbw_ap1_active = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_master, Some(true));

        let mut t = fbw_telemetry();
        t.fbw_ap2_active = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_master, Some(true));

        // Bisheriger Pfad (kombinierter LVar) bleibt gueltig.
        let mut t = fbw_telemetry();
        t.fbw_ap_active = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_master, Some(true));

        let snap = telemetry_to_snapshot(fbw_telemetry(), Simulator::Msfs2024);
        assert_eq!(snap.autopilot_master, Some(false));
    }

    /// Die A346-FWC-Tabelle, verifiziert an DLH367 (ToLiss A346, KCLT→EDDM,
    /// 2026-07-13) — dem ersten und bisher einzigen vollständigen Flug mit
    /// echten Werten. Jede Zeile hier entspricht einem beobachteten
    /// Phasenwechsel; die Telemetrie dazu steht im Doc-Kommentar der Funktion.
    ///
    /// Der Test existiert, weil die VORHERIGE Tabelle (aus der FBW übernommen)
    /// ab Wert 3 um eine Position verschoben war und dem Piloten deshalb
    /// "APPROACH" im Reiseflug und "TOUCHDOWN" in 800 ft Höhe ins Log schrieb.
    #[test]
    fn a346_fwc_phase_labels_match_the_real_flight() {
        let observed = [
            (1, "ELEC PWR"),               // am Gate, 0 kt
            (2, "FIRST ENG STARTED"),      // Triebwerksstart
            (3, "FIRST ENG TO T/O POWER"), // 16 kt, Schub gesetzt
            (4, "80 KT (T/O)"),            // 83 kt am Boden
            (5, "LIFT OFF"),               // 34 ft AGL
            (6, "1500 FT"),                // 1617 ft, +2344 fpm
            (7, "800 FT"),                 // 802 ft, -835 fpm
            (8, "TOUCHDOWN"),              // 18 ft, 129 kt, am Boden
            (9, "80 KT (ROLLOUT)"),        // 79 kt am Boden
            (10, "5 MIN AFTER"),           // 0 kt, 8 min nach dem Aufsetzen
        ];
        for (n, label) in observed {
            assert_eq!(
                a346_fwc_phase_label(n).as_deref(),
                Some(label),
                "FWC-Wert {n} muss '{label}' heißen (belegt an DLH367)"
            );
        }
        // 0 = FWC nicht initialisiert → gar keine Meldung.
        assert_eq!(a346_fwc_phase_label(0), None);
        // Unbekannt → roh, NICHT geraten. Erweitert ToLiss die Nummerierung,
        // fällt das im Log auf, statt still falsch beschriftet zu werden.
        assert_eq!(a346_fwc_phase_label(11).as_deref(), Some("#11"));
    }

    #[test]
    fn fbw_vspeeds_zero_to_none_and_values_map() {
        // 0 = noch nicht berechnet/eingegeben → None.
        let snap = telemetry_to_snapshot(fbw_telemetry(), Simulator::Msfs2024);
        assert_eq!(snap.v2_kt, None);
        assert_eq!(snap.vls_kt, None);
        assert_eq!(snap.vapp_kt, None);
        // FBW liefert kein V1/VR/VREF → bleibt None.
        assert_eq!(snap.v1_kt, None);
        assert_eq!(snap.vr_kt, None);
        assert_eq!(snap.vref_kt, None);

        let mut t = fbw_telemetry();
        t.fbw_vspeeds_v2 = 145.0;
        t.fbw_vspeeds_vls = 118.0;
        t.fbw_vspeeds_vapp = 136.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.v2_kt, Some(145.0));
        assert_eq!(snap.vls_kt, Some(118.0));
        assert_eq!(snap.vapp_kt, Some(136.0));
    }

    #[test]
    fn fbw_managed_dots_autobrake_and_spoilers() {
        let mut t = fbw_telemetry();
        t.fbw_fcu_spd_dot = 1.0;
        t.fbw_fcu_hdg_dot = 0.0;
        t.fbw_fcu_alt_managed = 1.0;
        t.fbw_autobrake_armed_mode = 2.0;
        t.fbw_spoilers_armed = 1.0;
        t.fbw_ground_spoilers_active = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.managed_speed, Some(true));
        assert_eq!(snap.managed_heading, Some(false));
        assert_eq!(snap.managed_altitude, Some(true));
        assert_eq!(snap.autobrake.as_deref(), Some("MED"));
        // ARMED: LVar ODER Standard — hier nur der LVar.
        assert_eq!(snap.spoilers_armed, Some(true));
        assert_eq!(snap.ground_spoilers_active, Some(true));

        // Autobrake 0 = DIS → None (bisherige Profil-Semantik).
        let snap = telemetry_to_snapshot(fbw_telemetry(), Simulator::Msfs2024);
        assert_eq!(snap.autobrake, None);
        assert_eq!(snap.ground_spoilers_active, Some(false));
    }

    #[test]
    fn fenix_premium_vspeeds_and_flex_zero_to_none() {
        // PERF-Page leer (0) → None, kein Phantom "V1 0 kt".
        let snap = telemetry_to_snapshot(fenix_premium_telemetry(), Simulator::Msfs2024);
        assert_eq!(snap.v1_kt, None);
        assert_eq!(snap.vr_kt, None);
        assert_eq!(snap.v2_kt, None);
        assert_eq!(snap.flex_temp_c, None);

        let mut t = fenix_premium_telemetry();
        t.fnx_perf_v1 = 142.0;
        t.fnx_perf_vr = 145.0;
        t.fnx_perf_v2 = 151.0;
        t.fnx_perf_flex = 62.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.v1_kt, Some(142.0));
        assert_eq!(snap.vr_kt, Some(145.0));
        assert_eq!(snap.v2_kt, Some(151.0));
        assert_eq!(snap.flex_temp_c, Some(62.0));
        // FLEX eingegeben heisst NICHT thrust_gate (nur INI liefert
        // die Lever-Gate-Flags).
        assert_eq!(snap.thrust_gate, None);
    }

    #[test]
    fn fenix_premium_caution_warning_managed_and_baro() {
        let mut t = fenix_premium_telemetry();
        t.fnx_master_caution = 1.0;
        t.fnx_master_warning = 0.0;
        t.fnx_fcu_spd_managed = 1.0;
        t.fnx_fcu_hdg_managed = 0.0;
        t.fnx_fcu_alt_managed = 1.0;
        t.fnx_baro_std = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.master_caution, Some(true));
        assert_eq!(snap.master_warning, Some(false));
        assert_eq!(snap.managed_speed, Some(true));
        assert_eq!(snap.managed_heading, Some(false));
        assert_eq!(snap.managed_altitude, Some(true));
        assert_eq!(snap.baro_std, Some(true));

        // Fenix LIEFERT die Lampen → Some(false), nicht None.
        let snap = telemetry_to_snapshot(fenix_premium_telemetry(), Simulator::Msfs2024);
        assert_eq!(snap.master_caution, Some(false));
        assert_eq!(snap.master_warning, Some(false));
        assert_eq!(snap.baro_std, Some(false));
    }

    #[test]
    fn ini_thrust_gate_priority_toga_over_flx_over_cl() {
        // TOGA gewinnt ueber alles.
        let mut t = ini_a350_telemetry();
        t.ini_lever_toga = 1.0;
        t.ini_lever_flex_mct = 1.0;
        t.ini_lever_cl = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.thrust_gate.as_deref(), Some("TOGA"));

        // FLX/MCT vor CL.
        let mut t = ini_a350_telemetry();
        t.ini_lever_flex_mct = 1.0;
        t.ini_lever_cl = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.thrust_gate.as_deref(), Some("FLX/MCT"));

        let mut t = ini_a350_telemetry();
        t.ini_lever_cl = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.thrust_gate.as_deref(), Some("CL"));

        // Kein Gate-Flag → None.
        let snap = telemetry_to_snapshot(ini_a350_telemetry(), Simulator::Msfs2024);
        assert_eq!(snap.thrust_gate, None);
    }

    #[test]
    fn ini_raw_fma_passthrough_as_hash_labels() {
        // Enum-Belegung unbekannt → Roh-Wert "#{n}", 0 → None (A340; die
        // A350 zeigt nur belegte Nummern, siehe s4_135).
        for make in [ini_a340_telemetry] {
            let mut t = make();
            t.ini_roll_mode = 3.0;
            t.ini_pitch_mode = 7.0;
            t.ini_throttle_mode = 2.0;
            let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
            assert_eq!(snap.fma_lateral_mode.as_deref(), Some("#3"));
            assert_eq!(snap.fma_vertical_mode.as_deref(), Some("#7"));
            assert_eq!(snap.fma_thrust_mode.as_deref(), Some("#2"));

            let snap = telemetry_to_snapshot(make(), Simulator::Msfs2024);
            assert_eq!(snap.fma_lateral_mode, None);
            assert_eq!(snap.fma_vertical_mode, None);
            assert_eq!(snap.fma_thrust_mode, None);
        }
    }

    #[test]
    fn ini_premium_vspeeds_warnings_and_ground_spoilers() {
        let mut t = ini_a340_telemetry();
        t.ini_v1 = 138.0;
        t.ini_vr = 142.0;
        t.ini_v2 = 148.0;
        t.ini_vls = 121.0;
        t.ini_vapp = 139.0;
        t.ini_vref = 134.0;
        t.ini_flex_temp = 58.0;
        t.ini_master_caution = 1.0;
        t.ini_master_warning = 0.0;
        t.ini_ground_spoilers = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.v1_kt, Some(138.0));
        assert_eq!(snap.vr_kt, Some(142.0));
        assert_eq!(snap.v2_kt, Some(148.0));
        assert_eq!(snap.vls_kt, Some(121.0));
        assert_eq!(snap.vapp_kt, Some(139.0));
        assert_eq!(snap.vref_kt, Some(134.0));
        assert_eq!(snap.flex_temp_c, Some(58.0));
        assert_eq!(snap.master_caution, Some(true));
        assert_eq!(snap.master_warning, Some(false));
        assert_eq!(snap.ground_spoilers_active, Some(true));

        // FMS leer → alles None (0-Suppression).
        let snap = telemetry_to_snapshot(ini_a350_telemetry(), Simulator::Msfs2024);
        assert_eq!(snap.v1_kt, None);
        assert_eq!(snap.vref_kt, None);
        assert_eq!(snap.flex_temp_c, None);
    }

    #[test]
    fn ini_a340_autobrake_level_hubhop_enum() {
        // HubHop: 3=MED, 4=MAX, 5=LO; 0 → None; unbekannt → "#{n}".
        let cases = [
            (0.0, None),
            (3.0, Some("MED")),
            (4.0, Some("MAX")),
            (5.0, Some("LO")),
            (7.0, Some("#7")),
        ];
        for (level, expected) in cases {
            let mut t = ini_a340_telemetry();
            t.ini_autobrake_level = level;
            let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
            assert_eq!(
                snap.autobrake.as_deref(),
                expected,
                "INI_AUTOBRAKE_LEVEL={level}"
            );
        }

        // A350-Profil nutzt den (A340-only) Level-LVar NICHT — ohne
        // ARMED-Leuchte steht dort "OFF", kein Stufen-Label.
        let mut t = ini_a350_telemetry();
        t.ini_autobrake_level = 3.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autobrake.as_deref(), Some("OFF"));
    }

    #[test]
    fn md11_ap_state_enum_and_ats() {
        // AP_STATE dokumentiert: 0=Off, 1=AP1, 2=AP2, 3=both.
        for state in [1.0, 2.0, 3.0] {
            let mut t = md11_telemetry();
            t.md11_ap_state = state;
            let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
            assert_eq!(snap.autopilot_master, Some(true), "MD11_AP_STATE={state}");
        }
        let snap = telemetry_to_snapshot(md11_telemetry(), Simulator::Msfs2024);
        assert_eq!(snap.autopilot_master, Some(false));

        // ATS: > 0 = engaged.
        let mut t = md11_telemetry();
        t.md11_ats_state = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autothrottle_on, Some(true));
        let snap = telemetry_to_snapshot(md11_telemetry(), Simulator::Msfs2024);
        assert_eq!(snap.autothrottle_on, Some(false));
    }

    #[test]
    fn md11_afs_dash_sentinels_to_none() {
        // SPD/HDG dashen mit -999, V/S mit -9999 → None.
        let mut t = md11_telemetry();
        t.md11_afs_spd = -999.0;
        t.md11_afs_hdg = -999.0;
        t.md11_afs_vs = -9999.0;
        t.md11_afs_alt = 35000.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.fcu_selected_speed_kt, None);
        assert_eq!(snap.fcu_selected_heading_deg, None);
        assert_eq!(snap.fcu_selected_vs_fpm, None);
        assert_eq!(snap.fcu_selected_altitude_ft, Some(35000));

        // Echte Werte mappen — inkl. negativem V/S (Descent).
        let mut t = md11_telemetry();
        t.md11_afs_spd = 250.0;
        t.md11_afs_hdg = 180.0;
        t.md11_afs_vs = -1500.0;
        t.md11_afs_alt = 12000.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.fcu_selected_speed_kt, Some(250));
        assert_eq!(snap.fcu_selected_heading_deg, Some(180));
        assert_eq!(snap.fcu_selected_vs_fpm, Some(-1500));
        assert_eq!(snap.fcu_selected_altitude_ft, Some(12000));

        // ALT 0 = uninitialisiert → None.
        let snap = telemetry_to_snapshot(md11_telemetry(), Simulator::Msfs2024);
        assert_eq!(snap.fcu_selected_altitude_ft, None);
    }

    /// v0.16.10 QS (Minor 8): AFS-Plausibilitaets-Gates — ein
    /// uninitialisierter LVar liest 0.0 (zwischen Dash-Sentinel und
    /// echtem Wert). HDG nur 1..=360, SPD nur >= 80.
    #[test]
    fn md11_afs_implausible_values_to_none() {
        // Uninitialisiert (0.0): HDG 0 und SPD 0 → None.
        let snap = telemetry_to_snapshot(md11_telemetry(), Simulator::Msfs2024);
        assert_eq!(snap.fcu_selected_heading_deg, None);
        assert_eq!(snap.fcu_selected_speed_kt, None);

        // Unter den Plausibilitaets-Schwellen → None.
        let mut t = md11_telemetry();
        t.md11_afs_spd = 79.0;
        t.md11_afs_hdg = 361.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.fcu_selected_speed_kt, None);
        assert_eq!(snap.fcu_selected_heading_deg, None);

        // Grenzwerte sind plausibel: SPD 80, HDG 360 und HDG 1.
        let mut t = md11_telemetry();
        t.md11_afs_spd = 80.0;
        t.md11_afs_hdg = 360.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.fcu_selected_speed_kt, Some(80));
        assert_eq!(snap.fcu_selected_heading_deg, Some(360));
        let mut t = md11_telemetry();
        t.md11_afs_hdg = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.fcu_selected_heading_deg, Some(1));
    }

    #[test]
    fn md11_vspeeds_and_raw_autobrake() {
        let mut t = md11_telemetry();
        t.md11_v1 = 148.0;
        t.md11_vr = 155.0;
        t.md11_v2 = 163.0;
        t.md11_autobrake_sw = 2.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.v1_kt, Some(148.0));
        assert_eq!(snap.vr_kt, Some(155.0));
        assert_eq!(snap.v2_kt, Some(163.0));
        // Audit 26.09.2026: Belegung aus HubHop (0=T.O. 1=OFF 2=MIN
        // 3=MED 4=MAX) statt Roh-Wert "#{n}".
        assert_eq!(snap.autobrake.as_deref(), Some("MIN"));

        // 0 ist die T.O.-Stellung — frueher verworfen (None).
        let snap = telemetry_to_snapshot(md11_telemetry(), Simulator::Msfs2024);
        assert_eq!(snap.v1_kt, None);
        assert_eq!(snap.autobrake.as_deref(), Some("T.O."));
    }

    #[test]
    fn a346_reverser_any_of_four_ratios() {
        // Jede einzelne Ratio > 0.05 reicht.
        for set in [
            |t: &mut Telemetry| t.a346_eng1_rev_ratio = 0.8,
            |t: &mut Telemetry| t.a346_eng2_rev_ratio = 0.8,
            |t: &mut Telemetry| t.a346_eng3_rev_ratio = 0.8,
            |t: &mut Telemetry| t.a346_eng4_rev_ratio = 0.8,
        ] {
            let mut t = a346_telemetry();
            set(&mut t);
            let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
            assert_eq!(snap.reverser_deployed, Some(true));
        }

        // Idle-Jitter unterhalb der Schwelle zaehlt nicht.
        let mut t = a346_telemetry();
        t.a346_eng1_rev_ratio = 0.04;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.reverser_deployed, Some(false));
    }

    #[test]
    fn a346_premium_managed_flags_warnings_phase_and_spoilers() {
        let mut t = a346_telemetry();
        t.a346_fcu_spd_managed = 1.0;
        t.a346_fcu_hdg_managed = 0.0;
        t.a346_fcu_vs_managed = 1.0; // → managed_altitude (Approximation)
        t.a346_master_caution_light = 1.0;
        t.a346_master_warning_light = 0.0;
        t.a346_flight_phase = 4.0;
        t.a346_spoiler_lever_armed = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.managed_speed, Some(true));
        assert_eq!(snap.managed_heading, Some(false));
        assert_eq!(snap.managed_altitude, Some(true));
        assert_eq!(snap.master_caution, Some(true));
        assert_eq!(snap.master_warning, Some(false));
        // FWC-Phase 4 = die 80-kt-Marke im Startlauf (v0.19.4: an DLH367
        // verifiziert; vorher war die Bedeutung unbekannt und der Wert blieb roh).
        assert_eq!(snap.flight_phase_aircraft.as_deref(), Some("80 KT (T/O)"));
        // ARMED: Standard ODER Lever-LVar.
        assert_eq!(snap.spoilers_armed, Some(true));
        // Kein direkter Ground-Spoiler-Active-Flag auf der A346.
        assert_eq!(snap.ground_spoilers_active, None);
    }

    #[test]
    fn eng_n1_pct_generic_combustion_gated() {
        // Twin laeuft (plain Combustion) → 2-er Vektor in Prozent.
        let mut t = Telemetry::default();
        t.eng1_firing = true;
        t.eng2_firing = true;
        t.n1_pct_1 = 66.0;
        t.n1_pct_2 = 65.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.eng_n1_pct, Some(vec![66.0, 65.0]));

        // Combustion tot, aber N1 > 5 % (EX1-/N1-only-Addons) →
        // trotzdem erfasst.
        let mut t = Telemetry::default();
        t.n1_pct_1 = 72.9;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.eng_n1_pct, Some(vec![72.9]));

        // Positionserhaltung: nur Engine 2 laeuft → Praefix [0, n1_2].
        let mut t = Telemetry::default();
        t.eng2_firing = true;
        t.n1_pct_2 = 40.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.eng_n1_pct, Some(vec![0.0, 40.0]));

        // v0.16.10 QS (Minor 9): Combustion an, aber ALLE N1 unter
        // 5 % (tote N1-SimVars bei lebenden Combustion-Bits) → None
        // statt Bogus-[0.0]-Array.
        let mut t = Telemetry::default();
        t.eng1_combustion_ex1 = true;
        t.n1_pct_1 = 0.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.eng_n1_pct, None);

        // Sobald EINE Engine >= 5 % liest, bleibt das Praefix-Array
        // inkl. der (noch) spulenden Engine erhalten.
        let mut t = Telemetry::default();
        t.eng1_combustion_ex1 = true;
        t.eng2_firing = true;
        t.n1_pct_1 = 2.0; // Spool-up-Beginn
        t.n1_pct_2 = 40.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.eng_n1_pct, Some(vec![2.0, 40.0]));

        // Alles aus → None (kein leerer/Null-Vektor).
        let snap = telemetry_to_snapshot(Telemetry::default(), Simulator::Msfs2024);
        assert_eq!(snap.eng_n1_pct, None);
    }

    #[test]
    fn engines_running_does_not_falsely_count_a_spooling_down_engine_as_running() {
        // Twin auf Prozent-Skala: Engine 1 haelt echte 85 % (laeuft),
        // Engine 2 spult gerade durch 1.2 % Richtung Stillstand (aus).
        // Vor dem Fix waere Engine 2 isoliert als Fraction gelesen
        // (1.2 → *100 = 120 %) und faelschlich mitgezaehlt worden.
        let mut t = Telemetry::default();
        t.n1_pct_1 = 85.0;
        t.n1_pct_2 = 1.2;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.engines_running, 1);
    }

    #[test]
    fn eng_n1_pct_reports_a_low_sibling_literally_once_another_engine_confirms_percent_scale() {
        let mut t = Telemetry::default();
        t.eng1_firing = true;
        t.eng2_firing = true;
        t.n1_pct_1 = 85.0;
        t.n1_pct_2 = 1.2;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.eng_n1_pct, Some(vec![85.0, 1.2]));
    }

    // ---- empty_weight_kg plausibility ----
    // Bug: the only gate on OEW was `kg > 0.0` — a unit-mixup or
    // otherwise-corrupt reading that happened to stay positive sailed
    // straight through into payload_kg and the MQTT live-map feed.
    // Fix: also reject an OEW at or above the aircraft's own current
    // gross weight, a hard physical impossibility regardless of
    // aircraft type (no fixed-floor heuristic needed, and none that
    // would also safely reject real tiny GA airframes exists).

    #[test]
    fn empty_weight_kg_rejects_a_reading_at_or_above_current_gross_weight() {
        // Real A320 at ZFW: gross ~64000 kg. An OEW reading of 250000
        // kg (e.g. a unit-mixup bug) is physically impossible — can't
        // weigh more empty than the aircraft currently weighs loaded.
        let mut t = Telemetry::default();
        t.total_weight_lb = 141_000.0; // ~64000 kg
        t.empty_weight_lb = 551_000.0; // ~250000 kg — impossible
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.empty_weight_kg, None);
        assert_eq!(
            snap.payload_kg, None,
            "an impossible OEW must not leak into payload math"
        );
    }

    #[test]
    fn empty_weight_kg_accepts_a_plausible_reading_below_gross_weight() {
        // Real A320: OEW ~42 t, current gross ~64 t — must pass through.
        let mut t = Telemetry::default();
        t.total_weight_lb = 141_000.0; // ~64000 kg
        t.empty_weight_lb = 92_600.0; // ~42000 kg
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert!(snap.empty_weight_kg.is_some());
        let kg = snap.empty_weight_kg.unwrap();
        assert!((kg - 42_002.0).abs() < 5.0, "expected ~42000 kg, got {kg}");
    }

    #[test]
    fn empty_weight_kg_still_passes_through_when_gross_weight_is_unavailable() {
        // No total_weight reading this tick (0.0 = unknown) — can't
        // check the physical-impossibility gate, so fall back to the
        // pre-existing positive-only gate rather than dropping valid
        // data just because a sibling field hasn't arrived yet.
        let mut t = Telemetry::default();
        t.empty_weight_lb = 92_600.0; // ~42000 kg
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert!(snap.empty_weight_kg.is_some());
    }

    #[test]
    fn eng_n1_pct_md11_prefers_display_exact_lvars() {
        // MD-11: display-exakte LVars gewinnen, sobald eine > 0 liest
        // — auch wenn die Standard-SimVars parallel liefern.
        let mut t = md11_telemetry();
        t.md11_eng1_n1 = 85.2;
        t.md11_eng2_n1 = 84.9;
        t.md11_eng3_n1 = 85.5;
        t.eng1_firing = true;
        t.n1_pct_1 = 80.0; // Standard weicht ab → LVar gewinnt
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.eng_n1_pct, Some(vec![85.2, 84.9, 85.5]));

        // LVars (noch) tot → Standard-Heuristik als Fallback.
        let mut t = md11_telemetry();
        t.eng1_firing = true;
        t.eng2_firing = true;
        t.eng3_firing = true;
        t.n1_pct_1 = 81.0;
        t.n1_pct_2 = 80.0;
        t.n1_pct_3 = 82.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.eng_n1_pct, Some(vec![81.0, 80.0, 82.0]));
    }

    /// DIE kritische Phantom-Absicherung: ein Default-Profil-Aircraft,
    /// bei dem (theoretisch) ALLE neuen Premium-LVar-Slots Werte
    /// tragen, laesst saemtliche 26 Premium-Felder auf None und alle
    /// bestehenden Felder auf dem Standard-Pfad.
    #[test]
    fn premium_lvars_do_not_affect_default_profile() {
        let mut t = Telemetry::default();
        t.title = "Asobo C172".into();
        t.atc_model = "C172".into();
        // Gruppe A (Fenix).
        t.fnx_perf_v1 = 142.0;
        t.fnx_perf_vr = 145.0;
        t.fnx_perf_v2 = 151.0;
        t.fnx_perf_flex = 62.0;
        t.fnx_master_caution = 1.0;
        t.fnx_master_warning = 1.0;
        t.fnx_speedbrake_handle = 0.7;
        t.fnx_fcu_spd_managed = 1.0;
        t.fnx_fcu_hdg_managed = 1.0;
        t.fnx_fcu_alt_managed = 1.0;
        t.fnx_baro_std = 1.0;
        t.fnx_eng1_fire = 1.0;
        t.fnx_eng2_fire = 1.0;
        // Gruppe B (FBW).
        t.fbw_ap1_active = 1.0;
        t.fbw_ap2_active = 1.0;
        t.fbw_athr_status = 2.0;
        t.fbw_athr_mode = 7.0;
        t.fbw_fma_lateral = 20.0;
        t.fbw_fma_vertical = 51.0;
        t.fbw_fwc_phase = 6.0;
        t.fbw_vspeeds_v2 = 145.0;
        t.fbw_vspeeds_vls = 118.0;
        t.fbw_vspeeds_vapp = 136.0;
        t.fbw_autobrake_armed_mode = 3.0;
        t.fbw_flaps_handle_index = 2.0;
        t.fbw_spoilers_armed = 1.0;
        t.fbw_ground_spoilers_active = 1.0;
        t.fbw_fcu_spd_dot = 1.0;
        t.fbw_fcu_hdg_dot = 1.0;
        t.fbw_fcu_alt_managed = 1.0;
        // Gruppe C (INI).
        t.ini_roll_mode = 3.0;
        t.ini_pitch_mode = 7.0;
        t.ini_throttle_mode = 2.0;
        t.ini_v1 = 140.0;
        t.ini_vr = 144.0;
        t.ini_v2 = 150.0;
        t.ini_vls = 120.0;
        t.ini_vapp = 138.0;
        t.ini_vref = 132.0;
        t.ini_flex_temp = 55.0;
        t.ini_lever_toga = 1.0;
        t.ini_lever_flex_mct = 1.0;
        t.ini_lever_cl = 1.0;
        t.ini_flaps_handle_index = 3.0;
        t.ini_ground_spoilers = 1.0;
        t.ini_autobrake_engaged = 1.0;
        t.ini_master_caution = 1.0;
        t.ini_master_warning = 1.0;
        t.ini_fuel_flow1_kg = 2200.0;
        t.ini_fuel_flow2_kg = 2200.0;
        t.ini_fuel_flow3_kg = 2200.0;
        t.ini_fuel_flow4_kg = 2200.0;
        t.ini_autobrake_level = 3.0;
        // Gruppe D (A346).
        t.a346_flight_phase = 4.0;
        t.a346_fcu_spd_managed = 1.0;
        t.a346_fcu_hdg_managed = 1.0;
        t.a346_fcu_vs_managed = 1.0;
        t.a346_master_warning_light = 1.0;
        t.a346_master_caution_light = 1.0;
        t.a346_spd_brk_lever_pos = 0.8;
        t.a346_spoiler_lever_armed = 1.0;
        t.a346_eng1_rev_ratio = 0.9;
        t.a346_eng2_rev_ratio = 0.9;
        t.a346_eng3_rev_ratio = 0.9;
        t.a346_eng4_rev_ratio = 0.9;
        // Gruppe E (MD-11).
        t.md11_ap_state = 3.0;
        t.md11_ats_state = 1.0;
        t.md11_ats_clamp = 1.0;
        t.md11_afs_spd = 250.0;
        t.md11_afs_hdg = 180.0;
        t.md11_afs_alt = 35000.0;
        t.md11_afs_vs = -1500.0;
        t.md11_v1 = 148.0;
        t.md11_vr = 155.0;
        t.md11_v2 = 163.0;
        t.md11_eng1_n1 = 85.0;
        t.md11_eng2_n1 = 85.0;
        t.md11_eng3_n1 = 85.0;
        t.md11_autobrake_sw = 2.0;
        // Gruppe F (iFly, v0.16.11).
        t.ifly_cmd_a_light = 1.0;
        t.ifly_cmd_b_light = 1.0;
        t.ifly_at_arm_light = 1.0;
        t.ifly_master_caution_light = 1.0;
        t.ifly_fire_warning_light = 1.0;
        t.ifly_cabin_alt_warning_light = 1.0;
        t.ifly_eng1_reverser = 0.9;
        t.ifly_eng2_reverser = 0.9;
        t.ifly_speedbrakes_extended_light = 1.0;
        t.ifly_autobrake_sw = 3.0;
        // on_ground = true, damit auch das Boden-Gate des iFly-Ground-
        // Spoiler-Mappings beheizt ist (haerterer Negativ-Fall).
        t.on_ground = true;
        // Gruppe G (FSLabs, v0.16.14) — alle 17 Slots beheizt.
        t.fsl_ap1_light = 80.0;
        t.fsl_ap2_light = 80.0;
        t.fsl_athr_light = 80.0;
        t.fsl_appr_light = 80.0;
        t.fsl_loc_light = 80.0;
        t.fsl_fcu_spd = 250.0;
        t.fsl_fcu_hdg = 180.0;
        t.fsl_fcu_alt = 35000.0;
        t.fsl_fcu_vs = -1500.0;
        t.fsl_fcu_spd_managed = 1.0;
        t.fsl_fcu_hdg_managed = 1.0;
        t.fsl_fcu_alt_managed = 1.0;
        // Die *_DASHED-Slots bleiben BEWUSST 0.0 — fuer das Profile-
        // Gate ist das der HEISSE Fall: nicht-dashed + Wert > 0
        // wuerde bei kaputtem Gate Some(250)/Some(180) liefern (ein
        // beheiztes dashed=1 wuerde den Leak unsichtbar machen).
        t.fsl_autobrake_lo_light = 80.0;
        t.fsl_autobrake_med_light = 80.0;
        t.fsl_autobrake_max_light = 80.0;
        // v0.16.20: alle 13 neuen FSL-PREMIUM-Slots beheizt — der
        // kritischste Phantom-Schutz: parking_brake/engines_running
        // duerfen NICHT vom FSL-Pfad uebernommen werden, wenn das Profil
        // ein C172 ist.
        t.fsl_park_brake_switch = 1.0; // wuerde parking_brake=true erzwingen
        t.fsl_eng1_mstr_switch = 20.0; // wuerde engines_running=2 erzwingen
        t.fsl_eng2_mstr_switch = 20.0;
        t.fsl_wheel_chocks = 1.0;
        t.fsl_baro_std = 1.0; // wuerde baro_std=Some leaken
        t.fsl_master_caution = 1.0; // wuerde master_caution=Some leaken
        t.fsl_master_warning = 1.0; // wuerde master_warning=Some leaken
        t.fsl_spd_brk_lever = 10.0; // wuerde spoilers_armed/handle leaken
        t.fsl_engfire1_lt = 1.0; // wuerde master_warning leaken
        t.fsl_engfire2_lt = 1.0;
        t.fsl_eng1_anti_ice = 1.0; // wuerde engine_anti_ice leaken
        t.fsl_eng2_anti_ice = 1.0;
        t.fsl_xpdr_mode_switch = 20.0; // wuerde xpdr_mode_label leaken
        t.fsl_xpdr_on_off_switch = 20.0; // ON — wuerde das Gate beheizen (Review-Fund)

        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);

        // Alle 26 Premium-Felder bleiben None.
        assert_eq!(snap.fma_lateral_mode, None);
        assert_eq!(snap.fma_vertical_mode, None);
        assert_eq!(snap.fma_thrust_mode, None);
        assert_eq!(snap.flight_phase_aircraft, None);
        assert_eq!(snap.v1_kt, None);
        assert_eq!(snap.vr_kt, None);
        assert_eq!(snap.v2_kt, None);
        assert_eq!(snap.vapp_kt, None);
        assert_eq!(snap.vls_kt, None);
        assert_eq!(snap.vref_kt, None);
        assert_eq!(snap.flex_temp_c, None);
        assert_eq!(snap.thrust_gate, None);
        assert_eq!(snap.master_caution, None);
        assert_eq!(snap.master_warning, None);
        assert_eq!(snap.managed_speed, None);
        assert_eq!(snap.managed_heading, None);
        assert_eq!(snap.managed_altitude, None);
        assert_eq!(snap.reverser_deployed, None);
        assert_eq!(snap.ground_spoilers_active, None);
        assert_eq!(snap.eng_n1_pct, None);
        assert_eq!(snap.baro_std, None);
        assert_eq!(snap.fuel_per_tank_kg, None);
        assert_eq!(snap.below_gs_alert, None);
        assert_eq!(snap.cabin_altitude_warning, None);
        assert_eq!(snap.stab_out_of_trim, None);
        assert_eq!(snap.minimums_baro_ft, None);

        // Bestehende Felder bleiben auf dem Standard-Pfad.
        assert_eq!(snap.autopilot_master, Some(false)); // MD11/FBW/iFly/FSL-Slots leaken nicht
        assert_eq!(snap.autopilot_approach, Some(false)); // FSL-APPR/LOC-LEDs leaken nicht
        assert_eq!(snap.autothrottle_on, None);
        assert_eq!(snap.autobrake, None);
        assert_eq!(snap.spoilers_armed, Some(false)); // FBW/A346-ARMED leakt nicht
        assert_eq!(snap.fcu_selected_speed_kt, None); // MD11-AFS/FSL-FCU leaken nicht
        assert_eq!(snap.fcu_selected_altitude_ft, None);
        assert_eq!(snap.fcu_selected_heading_deg, None);
        assert_eq!(snap.fcu_selected_vs_fpm, None);

        // v0.16.20: die kritischen FSL-PREMIUM-Override-Felder bleiben
        // auf dem Standard-Pfad — KEIN Leak in ein C172.
        assert!(!snap.parking_brake); // FSL-PARK_BRAKE_Switch leakt nicht
        assert_eq!(snap.engines_running, 0); // FSL-ENG_MSTR leakt nicht
        assert_eq!(snap.engine_anti_ice, Some(false)); // FSL-Anti-Ice leakt nicht
        assert_eq!(snap.spoilers_armed, Some(false)); // FSL-SPD_BRK leakt nicht
        assert_eq!(snap.xpdr_mode_label, None); // FSL-XPDR-Modus leakt nicht
                                                // master_caution/master_warning/baro_std bereits oben als None
                                                // geprueft — die FSL-Slots duerfen sie nicht auf Some heben.
    }

    // ---- v0.16.11: iFly 737 MAX 8 Premium-Mappings ----

    /// Minimal iFly-Profil-Telemetry. Standard-SimVars bleiben auf
    /// ihren Defaults, damit jeder gemappte Wert eindeutig aus den
    /// `VC_*`-LVars stammt. atc_model traegt den nutzlosen generischen
    /// ATCCOM-B737-Token aus dem echten Paket.
    fn ifly_telemetry() -> Telemetry {
        let mut t = Telemetry::default();
        t.title = "iFly 737-MAX8 (178Seat)".into();
        t.atc_model = "ATCCOM.AC_MODEL B737.0.text".into();
        t
    }

    #[test]
    fn ifly_ap_master_from_cmd_lights_with_standard_tiebreaker() {
        // CMD A allein → Master engaged.
        let mut t = ifly_telemetry();
        t.ifly_cmd_a_light = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_master, Some(true));

        // CMD B allein zaehlt ebenfalls.
        let mut t = ifly_telemetry();
        t.ifly_cmd_b_light = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_master, Some(true));

        // Beide LEDs aus → Master off.
        let t = ifly_telemetry();
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_master, Some(false));

        // Standard-SimVar gewinnt per ODER, falls das Addon ihn doch
        // treibt (gleiche Tiebreaker-Semantik wie A346/A350/MD-11).
        let mut t = ifly_telemetry();
        t.ap_master = true;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_master, Some(true));
    }

    #[test]
    fn ifly_autothrottle_from_at_arm_light() {
        // ARM-Lampe an = armed ODER engaged (PMDG-NG3-AT-ARM-Semantik).
        let mut t = ifly_telemetry();
        t.ifly_at_arm_light = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autothrottle_on, Some(true));

        // Lampe aus (nach Disconnect) → ehrliches Some(false) — das
        // Profil LIEFERT die Quelle, anders als Default (None).
        let t = ifly_telemetry();
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autothrottle_on, Some(false));
    }

    #[test]
    fn ifly_master_caution_and_fire_as_red_master_class() {
        // Caution-Lampe → master_caution, NICHT master_warning.
        let mut t = ifly_telemetry();
        t.ifly_master_caution_light = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.master_caution, Some(true));
        assert_eq!(snap.master_warning, Some(false));

        // 737 hat keine MASTER-WARNING-Lampe — Fire-Warn ist die rote
        // Master-Klasse (PMDG-Mapper-Konvention).
        let mut t = ifly_telemetry();
        t.ifly_fire_warning_light = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.master_warning, Some(true));
        assert_eq!(snap.master_caution, Some(false));
    }

    #[test]
    fn ifly_cabin_altitude_warning_maps_natively() {
        let mut t = ifly_telemetry();
        t.ifly_cabin_alt_warning_light = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.cabin_altitude_warning, Some(true));

        let t = ifly_telemetry();
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.cabin_altitude_warning, Some(false));
    }

    #[test]
    fn ifly_reverser_threshold_filters_stowed_jitter() {
        // Unter der 0.1-Schwelle (stowed/Jitter) → nicht deployed.
        let mut t = ifly_telemetry();
        t.ifly_eng1_reverser = 0.05;
        t.ifly_eng2_reverser = 0.05;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.reverser_deployed, Some(false));

        // EIN Triebwerk ueber der Schwelle genuegt.
        let mut t = ifly_telemetry();
        t.ifly_eng2_reverser = 0.6;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.reverser_deployed, Some(true));
    }

    #[test]
    fn ifly_ground_spoilers_only_count_on_ground() {
        // Lampe an + am Boden → Ground-Spoiler aktiv.
        let mut t = ifly_telemetry();
        t.ifly_speedbrakes_extended_light = 1.0;
        t.on_ground = true;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.ground_spoilers_active, Some(true));

        // Lampe an, aber in der Luft = Flight-Spoiler/Speedbrake,
        // KEIN Ground-Spoiler.
        let mut t = ifly_telemetry();
        t.ifly_speedbrakes_extended_light = 1.0;
        t.on_ground = false;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.ground_spoilers_active, Some(false));

        // Am Boden ohne Lampe → false.
        let mut t = ifly_telemetry();
        t.on_ground = true;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.ground_spoilers_active, Some(false));
    }

    #[test]
    fn ifly_autobrake_passes_raw_enum_through() {
        // Unbekannte Zwischenwerte bleiben als "#{n}" sichtbar,
        // damit ein iFly-Update auffaellt statt falsch zu labeln.
        let mut t = ifly_telemetry();
        t.ifly_autobrake_sw = 3.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        // 3 ist KEIN gueltiger Selektor-Wert (Enum: 0/10/20/30/40/50)
        // -> bleibt als Rohwert sichtbar, damit iFly-Updates auffallen.
        assert_eq!(snap.autobrake, Some("#3".to_string()));

        // v1.5.3: die echten Selektor-Werte (HubHop-Input-Presets).
        for (roh, label) in [
            (0.0, "RTO"),
            (10.0, "OFF"),
            (20.0, "1"),
            (30.0, "2"),
            (40.0, "3"),
            (50.0, "MAX"),
        ] {
            let mut t = Telemetry::default();
            t.title = "iFly 737-MAX8 Ryanair EI-IGL".into();
            t.ifly_autobrake_sw = roh;
            let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
            assert_eq!(snap.autobrake, Some(label.to_string()), "roh={roh}");
        }

        // 0 ist beim iFly ein GUELTIGER Selektorwert (RTO), kein
        // Uninitialisiert-Marker wie beim MD-11-raw_enum_label —
        // Default-Telemetry zeigt deshalb bewusst RTO statt None.
        // (Kurzes RTO waehrend des Flieger-Ladens ist harmlos;
        // echtes RTO zu unterdruecken waere ein Funktionsverlust.)
        let t = ifly_telemetry();
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autobrake, Some("RTO".to_string()));
    }

    // ---- v0.16.14: FSLabs A321 Premium-Mappings ----

    /// Minimal FSL-Profil-Telemetry. Standard-SimVars bleiben auf
    /// ihren Defaults, damit jeder gemappte Wert eindeutig aus den
    /// HubHop-LVars stammt. neo-Title aus der aircraft.cfg; der
    /// ICAO-Designator spielt fuer die Detection keine Rolle.
    fn fsl_telemetry() -> Telemetry {
        let mut t = Telemetry::default();
        t.title = "FSLabs A321-NEO LEAP DLH D-AIOA".into();
        t.atc_model = "A21N".into();
        t
    }

    #[test]
    fn fsl_ap_master_from_fcu_led_brightness_with_threshold() {
        // AP1-LED hell (> 10) → Master engaged.
        let mut t = fsl_telemetry();
        t.fsl_ap1_light = 80.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_master, Some(true));

        // AP2 allein zaehlt ebenfalls.
        let mut t = fsl_telemetry();
        t.fsl_ap2_light = 80.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_master, Some(true));

        // Rest-Glimmen UNTER der Schwelle (<= 10) zaehlt nicht.
        let mut t = fsl_telemetry();
        t.fsl_ap1_light = 5.0;
        t.fsl_ap2_light = 5.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_master, Some(false));

        // Beide LEDs aus → Master off.
        let t = fsl_telemetry();
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_master, Some(false));

        // Standard-SimVar gewinnt per ODER, falls das Addon ihn doch
        // treibt (gleiche Tiebreaker-Semantik wie A346/A350/iFly).
        let mut t = fsl_telemetry();
        t.ap_master = true;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_master, Some(true));
    }

    #[test]
    fn fsl_autothrottle_from_athr_led() {
        // A/THR-LED hell → on (armed ODER active, Airbus-FCU-Semantik).
        let mut t = fsl_telemetry();
        t.fsl_athr_light = 80.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autothrottle_on, Some(true));

        // Unter der Schwelle / aus → ehrliches Some(false) — das
        // Profil LIEFERT die Quelle, anders als Default (None).
        let mut t = fsl_telemetry();
        t.fsl_athr_light = 5.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autothrottle_on, Some(false));
    }

    #[test]
    fn fsl_approach_from_appr_or_loc_led() {
        // APPR-LED → Approach-Mode.
        let mut t = fsl_telemetry();
        t.fsl_appr_light = 80.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_approach, Some(true));

        // LOC allein (lateraler Capture ohne Glideslope) zaehlt auch.
        let mut t = fsl_telemetry();
        t.fsl_loc_light = 80.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_approach, Some(true));

        // Beide aus → false; Standard-SimVar gewinnt per ODER.
        let t = fsl_telemetry();
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_approach, Some(false));
        let mut t = fsl_telemetry();
        t.ap_approach = true;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_approach, Some(true));
    }

    #[test]
    fn fsl_managed_flags_from_fcu_lvars() {
        // Jedes Flag mappt einzeln; ungesetzte bleiben ehrlich false
        // (das Profil liefert die Quelle).
        let mut t = fsl_telemetry();
        t.fsl_fcu_spd_managed = 1.0;
        t.fsl_fcu_alt_managed = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.managed_speed, Some(true));
        assert_eq!(snap.managed_heading, Some(false));
        assert_eq!(snap.managed_altitude, Some(true));

        let mut t = fsl_telemetry();
        t.fsl_fcu_hdg_managed = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.managed_speed, Some(false));
        assert_eq!(snap.managed_heading, Some(true));
        assert_eq!(snap.managed_altitude, Some(false));
    }

    #[test]
    fn fsl_fcu_dashed_windows_map_to_none() {
        // Selected-Werte: SPD/HDG nur ohne Dash, ALT > 0, V/S != 0.
        let mut t = fsl_telemetry();
        t.fsl_fcu_spd = 250.0;
        t.fsl_fcu_hdg = 180.0;
        t.fsl_fcu_alt = 35000.0;
        t.fsl_fcu_vs = -1500.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.fcu_selected_speed_kt, Some(250));
        assert_eq!(snap.fcu_selected_heading_deg, Some(180));
        assert_eq!(snap.fcu_selected_altitude_ft, Some(35000));
        assert_eq!(snap.fcu_selected_vs_fpm, Some(-1500));
        for mach in [0.78, 78.0] {
            let mut t = fsl_telemetry();
            t.fsl_fcu_spd = mach;
            assert_eq!(telemetry_to_snapshot(t, Simulator::Msfs2024).fcu_selected_speed_kt, None);
        }
        for (dashed, fpa) in [(1.0, 0.0), (0.0, 1.0)] {
            let mut t = fsl_telemetry();
            t.fsl_fcu_vs = -3.0;
            t.fsl_fcu_vs_dashed = dashed;
            t.fsl_fcu_track_fpa = fpa;
            assert_eq!(telemetry_to_snapshot(t, Simulator::Msfs2024).fcu_selected_vs_fpm, None);
        }

        // Dash-Flags gesetzt (Fenster zeigt "---"/managed) → None,
        // auch wenn der Werte-LVar noch einen Restwert traegt.
        let mut t = fsl_telemetry();
        t.fsl_fcu_spd = 250.0;
        t.fsl_fcu_spd_dashed = 1.0;
        t.fsl_fcu_hdg = 180.0;
        t.fsl_fcu_hdg_dashed = 1.0;
        t.fsl_fcu_alt = 35000.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.fcu_selected_speed_kt, None);
        assert_eq!(snap.fcu_selected_heading_deg, None);
        // ALT kennt kein Dash — bleibt gemappt.
        assert_eq!(snap.fcu_selected_altitude_ft, Some(35000));

        // Uninitialisiert (alles 0): ALT 0 → None, V/S 0 → None
        // (0 ist Level-off/uninitialisiert, ehrlich None).
        let t = fsl_telemetry();
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.fcu_selected_speed_kt, None);
        assert_eq!(snap.fcu_selected_heading_deg, None);
        assert_eq!(snap.fcu_selected_altitude_ft, None);
        assert_eq!(snap.fcu_selected_vs_fpm, None);
    }

    #[test]
    fn fsl_autobrake_from_button_state_with_priority() {
        // Review-Fund v0.16.20: die AUTO-BRK-LVars sind STATE, nicht
        // Helligkeit — `!= 0` = selektiert (Skript-Idiom `0 != if{ ... }`).
        // Genau ein State != 0 → sein Label. Auch ein kleiner Wert (1)
        // zaehlt jetzt (frueher unter der >50-Schwelle verworfen).
        for (lo, med, max, want) in [
            (1.0, 0.0, 0.0, "LO"),
            (0.0, 1.0, 0.0, "MED"),
            (0.0, 0.0, 1.0, "MAX"),
        ] {
            let mut t = fsl_telemetry();
            t.fsl_autobrake_lo_light = lo;
            t.fsl_autobrake_med_light = med;
            t.fsl_autobrake_max_light = max;
            let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
            assert_eq!(snap.autobrake, Some(want.to_string()));
        }

        // (Theoretisch) mehrere gleichzeitig → die erste gewinnt
        // (LO → MED → MAX).
        let mut t = fsl_telemetry();
        t.fsl_autobrake_lo_light = 1.0;
        t.fsl_autobrake_max_light = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autobrake, Some("LO".to_string()));

        // Alles 0 (keine Stufe selektiert) → None (kein erfundenes
        // OFF-Label).
        let snap = telemetry_to_snapshot(fsl_telemetry(), Simulator::Msfs2024);
        assert_eq!(snap.autobrake, None);
    }

    #[test]
    fn fsl_undocumented_warning_fields_stay_none() {
        // Reverser, Ground-Spoiler und Cabin-Alt sind fuer FSL extern +
        // nicht katalogisiert — bleiben ehrlich None (kein erfundenes
        // Some(false)). Master Caution/Warning werden ab v0.16.20 ueber
        // die echten Lampen-LVars gemappt → sind nun Some (s. eigene
        // Tests), nicht mehr None.
        let snap = telemetry_to_snapshot(fsl_telemetry(), Simulator::Msfs2024);
        assert_eq!(snap.reverser_deployed, None);
        assert_eq!(snap.ground_spoilers_active, None);
        assert_eq!(snap.cabin_altitude_warning, None);
    }

    // ---- v0.16.20: FSLabs A321 PREMIUM-Mappings (echte LVars) ----

    #[test]
    fn fsl_parking_brake_from_real_switch_overrides_faked_simvar() {
        // FSL faelscht den Standard-SimVar; der echte Schalter gewinnt.
        // Skript: `0 ==` = released → !=0 = SET.
        let mut t = fsl_telemetry();
        t.fsl_park_brake_switch = 0.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert!(!snap.parking_brake); // 0 → released

        let mut t = fsl_telemetry();
        t.fsl_park_brake_switch = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert!(snap.parking_brake); // !=0 → set

        // Selbst wenn der gefaelschte Standard-SimVar False liefert
        // (parking_brake-Default), gewinnt der echte Schalter.
        let mut t = fsl_telemetry();
        t.parking_brake = false; // FSL-Fake
        t.fsl_park_brake_switch = 1.0; // Realitaet: gesetzt
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert!(snap.parking_brake);
    }

    #[test]
    fn fsl_engines_running_from_masters_overrides_faked_combustion() {
        // FSL faelscht COMBUSTION → Standard-Pfad las am Gate konstant 2.
        // Master-Schalter: Skript-Schwellen 20>=ON, 10<=OFF → >= 15 = ON.
        // Beide Master an → 2.
        let mut t = fsl_telemetry();
        t.fsl_eng1_mstr_switch = 20.0;
        t.fsl_eng2_mstr_switch = 20.0;
        // gefaelschte COMBUSTION wie in Peters Log:
        t.eng1_firing = true;
        t.eng2_firing = true;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.engines_running, 2);

        // Nur Engine 1 an → 1.
        let mut t = fsl_telemetry();
        t.fsl_eng1_mstr_switch = 20.0;
        t.fsl_eng2_mstr_switch = 0.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.engines_running, 1);

        // Beide Master AUS (am Gate) → 0, OBWOHL COMBUSTION faked 2 meldet.
        // Das ist das echte Ankunftssignal fuer die Auto-End-FSM.
        let mut t = fsl_telemetry();
        t.fsl_eng1_mstr_switch = 0.0;
        t.fsl_eng2_mstr_switch = 0.0;
        t.eng1_firing = true; // FSL-Fake
        t.eng2_firing = true; // FSL-Fake
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.engines_running, 0);

        // OFF-Stellung als Restwert <= 10 zaehlt NICHT als laufend.
        let mut t = fsl_telemetry();
        t.fsl_eng1_mstr_switch = 10.0;
        t.fsl_eng2_mstr_switch = 10.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.engines_running, 0);
    }

    #[test]
    fn fsl_baro_std_from_efis_lvar() {
        let mut t = fsl_telemetry();
        t.fsl_baro_std = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.baro_std, Some(true));

        let t = fsl_telemetry(); // 0 → QNH/QFE
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.baro_std, Some(false));
    }

    #[test]
    fn fsl_master_caution_and_warning_from_buttons() {
        let mut t = fsl_telemetry();
        t.fsl_master_caution = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.master_caution, Some(true));
        assert_eq!(snap.master_warning, Some(false));

        let mut t = fsl_telemetry();
        t.fsl_master_warning = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.master_caution, Some(false));
        assert_eq!(snap.master_warning, Some(true));

        // Beide aus → ehrliches Some(false), nicht None.
        let snap = telemetry_to_snapshot(fsl_telemetry(), Simulator::Msfs2024);
        assert_eq!(snap.master_caution, Some(false));
        assert_eq!(snap.master_warning, Some(false));
    }

    #[test]
    fn fsl_engine_fire_lamp_raises_master_warning() {
        // Triebwerks-Feuer ist eine rote Master-Klasse-Bedingung →
        // hebt master_warning, auch ohne die Warning-Button-Lampe.
        let mut t = fsl_telemetry();
        t.fsl_engfire1_lt = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.master_warning, Some(true));

        let mut t = fsl_telemetry();
        t.fsl_engfire2_lt = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.master_warning, Some(true));
    }

    #[test]
    fn fsl_engine_anti_ice_from_buttons() {
        let mut t = fsl_telemetry();
        t.fsl_eng1_anti_ice = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.engine_anti_ice, Some(true));

        let mut t = fsl_telemetry();
        t.fsl_eng2_anti_ice = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.engine_anti_ice, Some(true));

        // Beide aus → Some(false).
        let snap = telemetry_to_snapshot(fsl_telemetry(), Simulator::Msfs2024);
        assert_eq!(snap.engine_anti_ice, Some(false));
    }

    #[test]
    fn fsl_speedbrake_handle_and_armed_use_standard_simvar() {
        // v0.16.21: das FSL-Profil hat KEINEN Lever-basierten Override
        // mehr — weder fuer `spoilers_handle_position` (schon v0.16.20)
        // noch fuer `spoilers_armed`. Beide kommen jetzt aus der
        // Standard-SimVar. Grund (Live-Befund): das v0.16.20-Fenster
        // `VC_PED_SPD_BRK_LEVER` 5..=15 fing die NEUTRALE Lever-Stellung
        // → `spoilers_armed` las den ganzen Flug True (985/985 Samples).
        // Kosmetisch (kein FSM/Scoring-Einfluss), aber falsch.

        // Lever eingefahren (0), Standard-Handle 0 → Handle 0, nicht armed.
        let snap = telemetry_to_snapshot(fsl_telemetry(), Simulator::Msfs2024);
        assert_eq!(snap.spoilers_handle_position, Some(0.0));
        assert_eq!(snap.spoilers_armed, Some(false));

        // Lever in der frueher als "armed" gewerteten Stellung (10) darf
        // `spoilers_armed` jetzt NICHT mehr setzen — nur die Standard-
        // SimVar entscheidet. Standard-armed=false → armed=false.
        let mut t = fsl_telemetry();
        t.fsl_spd_brk_lever = 10.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.spoilers_armed, Some(false)); // Lever armt NICHT mehr
        assert_eq!(snap.spoilers_handle_position, Some(0.0)); // Standard, NICHT 0.2

        // Standard-SimVar `SPOILERS ARMED` true → armed true (Quelle
        // ist jetzt ausschliesslich der Standard).
        let mut t = fsl_telemetry();
        t.spoilers_armed = true;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.spoilers_armed, Some(true));

        // Standard-Handle deployed (z.B. 1.0 beim Rollout) fliesst
        // unveraendert durch — der Lever-Wert aendert daran nichts.
        let mut t = fsl_telemetry();
        t.spoilers_handle_position = 1.0; // FSL treibt das korrekt
        t.fsl_spd_brk_lever = 0.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.spoilers_handle_position, Some(1.0));
    }

    #[test]
    fn fsl_xpdr_mode_from_switch_enum() {
        // Skript: Rohwert /10 → 0=STBY, 1=TA, 2=TA-RA. Der XPDR muss
        // dazu eingeschaltet sein (ON/OFF-Switch != OFF) — sonst gated
        // das Label auf None (s. eigener Test).
        for (raw, want) in [(0.0, "STBY"), (10.0, "TA"), (20.0, "TA-RA")] {
            let mut t = fsl_telemetry();
            t.fsl_xpdr_on_off_switch = 20.0; // ON
            t.fsl_xpdr_mode_switch = raw;
            let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
            assert_eq!(snap.xpdr_mode_label, Some(want.to_string()));
        }
    }

    #[test]
    fn fsl_xpdr_label_gated_off_when_transponder_off() {
        // Review-Fund v0.16.20: bei XPDR OFF (ON/OFF-Switch Rohwert 0)
        // liefert das Label None, auch wenn der MODE-Switch eine
        // Stellung haelt.
        let mut t = fsl_telemetry();
        t.fsl_xpdr_on_off_switch = 0.0; // OFF
        t.fsl_xpdr_mode_switch = 20.0; // MODE = TA-RA, aber XPDR aus
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.xpdr_mode_label, None);

        // AUTO (10) und ON (20) labeln beide.
        for on_off in [10.0, 20.0] {
            let mut t = fsl_telemetry();
            t.fsl_xpdr_on_off_switch = on_off;
            t.fsl_xpdr_mode_switch = 0.0; // STBY
            let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
            assert_eq!(snap.xpdr_mode_label, Some("STBY".to_string()));
        }
    }

    // ---- Synaptic A220 Premium-Mappings (aus Vendor-Doku gebaut,
    // 2026-07-28 — noch KEIN Live-Flug zur Verifikation) ----

    /// Minimal A220-Profil-Telemetry. Standard-SimVars bleiben auf ihren
    /// Defaults, damit jeder gemappte Wert eindeutig aus den `A22X`-LVars
    /// stammt. Title-String ist eine plausible Annahme, noch nicht am
    /// echten Addon verifiziert.
    fn synaptic_a220_telemetry() -> Telemetry {
        let mut t = Telemetry::default();
        t.title = "Synaptic A220-300".into();
        t.atc_model = "BCS3".into();
        t
    }

    /// Thomas 27.10.2026: die A22X-Licht- und Transponder-LVars laufen nur
    /// beim A220 roh ins Flug-Log mit; gedeutet wird weiter der Standard.
    #[test]
    fn synaptic_a220_licht_lvars_nur_als_rohwert() {
        let mut t = synaptic_a220_telemetry();
        t.syn_beacon_lights = 1.0;
        t.syn_taxi_lights = 2.0;
        t.syn_transponder_mode = 4.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        let roh = snap.cockpit_rohwerte.expect("MSFS liefert Rohwerte");
        assert_eq!(roh.werte.get("L:A22X Beacon Lights"), Some(&1.0));
        assert_eq!(roh.werte.get("L:A22X Taxi Lights"), Some(&2.0));
        assert_eq!(roh.werte.get("L:A22X Transponder Mode"), Some(&4.0));
        assert_eq!(roh.werte.get("L:A22X Nose Landing Lights"), Some(&0.0));
        // Der Standard bleibt die Quelle: Beacon-SimVar aus → Beacon aus.
        assert!(!snap.light_beacon.unwrap_or(false));
        // Andere Flugzeuge schreiben die A22X-Schluessel nicht.
        let mut a = Telemetry::default();
        a.title = "Asobo A320 Neo".into();
        a.syn_beacon_lights = 1.0;
        let roh = telemetry_to_snapshot(a, Simulator::Msfs2024).cockpit_rohwerte.unwrap();
        assert!(!roh.werte.keys().any(|k| k.contains("A22X")));
    }

    #[test]
    fn synaptic_a220_premium_lvars_do_not_affect_other_profiles() {
        // Profile-Gate: ein Nicht-A220-Aircraft mit (theoretisch)
        // gesetzten A22X-LVar-Slots bleibt auf dem Standard-Pfad.
        let mut t = Telemetry::default();
        t.title = "Asobo A320 Neo".into();
        t.atc_model = "A20N".into();
        t.syn_caution_pba = 1.0;
        t.syn_fg_lnav = 1.0;
        t.syn_autobrake = 3.0;
        // v1.3.5 extension fields, same isolation guarantee.
        t.syn_flap_lever = 5.0;
        t.syn_ap_master = 1.0;
        t.syn_at_master = 1.0;
        t.syn_seatbelt_sign = 2.0;
        t.syn_no_smoking_sign = 2.0;
        // v1.7.x Gruppe J, gleiche Isolationsgarantie.
        t.syn_vapp = 138.0;
        t.syn_vr = 132.0;
        t.syn_flex_temp = 52.0;
        t.syn_eng1_reverser = 1.0;
        t.syn_eng2_reverser = 1.0;
        t.syn_apu_switch = 2.0;
        t.syn_wing_anti_ice = 2.0;
        t.syn_aural_cfg_flaps = 1.0;
        t.syn_aural_cfg_autothrottle = 1.0;
        t.syn_aural_glideslope = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.master_caution, None);
        assert_eq!(snap.fma_lateral_mode, None);
        assert_eq!(snap.autobrake, None);
        // A320 Neo has no default-SimVar flaps/AP/A-THR truth here (all
        // zeroed in `Telemetry::default()`), so this only proves the A22X
        // LVars above did NOT leak through — not that the generic path
        // produces a specific value.
        assert_eq!(snap.flaps_position, 0.0);
        assert_eq!(snap.autopilot_master, Some(false));
        assert_eq!(snap.autothrottle_on, None);
        assert_eq!(snap.seatbelts_sign, None);
        assert_eq!(snap.no_smoking_sign, None);
        // Gruppe J darf bei keinem anderen Muster durchschlagen.
        assert_eq!(snap.vapp_kt, None);
        assert_eq!(snap.vr_kt, None);
        assert_eq!(snap.flex_temp_c, None);
        assert_eq!(snap.reverser_deployed, None);
        assert_eq!(snap.ground_spoilers_active, None);
        assert_eq!(snap.takeoff_config_warning, None);
        assert_eq!(snap.below_gs_alert, None);
        // APU/Enteisung fallen auf die Standard-SimVars zurueck (in
        // `Telemetry::default()` alle aus) — die A22X-Enums duerfen sie
        // bei einem fremden Muster NICHT auf true ziehen.
        assert_eq!(snap.apu_switch, Some(false));
        assert_eq!(snap.wing_anti_ice, Some(false));
    }

    #[test]
    fn synaptic_a220_vollausbau_geschwindigkeiten_und_rollout() {
        // Vapp/VR/FLEX: gesetzt = Wert, 0 = ehrlich None (der Pilot hat
        // die EFB-Uebergabe schlicht nicht benutzt).
        let mut t = synaptic_a220_telemetry();
        t.syn_vapp = 138.0;
        t.syn_vr = 132.0;
        t.syn_flex_temp = 52.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.vapp_kt, Some(138.0));
        assert_eq!(snap.vr_kt, Some(132.0));
        assert_eq!(snap.flex_temp_c, Some(52.0));

        let t = synaptic_a220_telemetry();
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.vapp_kt, None, "0 heisst nicht gesetzt");
        assert_eq!(snap.vr_kt, None);
        assert_eq!(snap.flex_temp_c, None);

        // Reverser: Jitter unter der Schwelle zaehlt nicht, ein
        // einzelnes ausgefahrenes Triebwerk schon.
        let mut t = synaptic_a220_telemetry();
        t.syn_eng1_reverser = 0.05;
        t.syn_eng2_reverser = 0.05;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.reverser_deployed, Some(false));

        let mut t = synaptic_a220_telemetry();
        t.syn_eng2_reverser = 0.9;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.reverser_deployed, Some(true));
    }

    #[test]
    fn synaptic_a220_behauptet_keine_bodenstoerklappen() {
        // Codex-Befund: der A220 hat keinen Zustandskanal fuer die
        // Bodenstoerklappen, nur den Hebel — und der belegt die
        // tatsaechliche Ausfahrung nicht. Das Feld bleibt deshalb
        // `None`, am Boden wie in der Luft. Dieser Test haelt die
        // Ruecknahme fest, damit niemand die Hebel-Ableitung aus
        // Versehen wieder einbaut.
        let mut t = synaptic_a220_telemetry();
        t.on_ground = true;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.ground_spoilers_active, None);

        let mut t = synaptic_a220_telemetry();
        t.on_ground = false;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.ground_spoilers_active, None);
    }

    #[test]
    fn synaptic_a220_startkonfig_alarm_aus_jedem_aural() {
        // Jede der ACHT dokumentierten Ursachen allein muss den Alarm
        // setzen. Die Liste war zuerst auf fuenf verkuerzt (Codex-Befund
        // 12.09.2026) — Sidestick/Autopilot/Autothrottle fehlten, und
        // weil der Test dieselbe Fuenferliste pruefte, verdeckte er die
        // Luecke. Wer hier einen Kanal ergaenzt, ergaenzt ihn AUCH oben.
        for setzen in [
            |t: &mut Telemetry| t.syn_aural_cfg_flaps = 1.0,
            |t: &mut Telemetry| t.syn_aural_cfg_spoilers = 1.0,
            |t: &mut Telemetry| t.syn_aural_cfg_trim = 1.0,
            |t: &mut Telemetry| t.syn_aural_cfg_brakes = 1.0,
            |t: &mut Telemetry| t.syn_aural_cfg_thrust_lever = 1.0,
            |t: &mut Telemetry| t.syn_aural_cfg_sidestick = 1.0,
            |t: &mut Telemetry| t.syn_aural_cfg_autopilot = 1.0,
            |t: &mut Telemetry| t.syn_aural_cfg_autothrottle = 1.0,
        ] {
            let mut t = synaptic_a220_telemetry();
            setzen(&mut t);
            let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
            assert_eq!(snap.takeoff_config_warning, Some(true));
        }

        // Stille heisst None, NICHT Some(false): ein abgelehnter Kanal
        // liest ebenfalls 0 und darf keine Entwarnung vortaeuschen.
        let t = synaptic_a220_telemetry();
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.takeoff_config_warning, None);
    }

    #[test]
    fn synaptic_a220_gleitweg_apu_enteisung() {
        let mut t = synaptic_a220_telemetry();
        t.syn_aural_glideslope = 1.0;
        t.syn_apu_switch = 1.0; // Run
        t.syn_wing_anti_ice = 1.0; // Auto
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.below_gs_alert, Some(true));
        assert_eq!(snap.apu_switch, Some(true));
        assert_eq!(snap.wing_anti_ice, Some(true));

        // Alles in Ruhelage.
        let t = synaptic_a220_telemetry();
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.below_gs_alert, None, "Stille ist keine Entwarnung");
        assert_eq!(snap.apu_switch, Some(false));
        assert_eq!(snap.wing_anti_ice, Some(false));
    }

    #[test]
    fn synaptic_a220_fehlender_lvar_faellt_auf_standard_zurueck() {
        // Kernfrage der QS: lehnt SimConnect einen Gruppe-J-LVar ab,
        // liest er 0 — das darf NIE schlechter sein als ganz ohne
        // Profil. APU und Enteisung sind die beiden Kanaele, die einen
        // bestehenden Standard-SimVar anfassen.
        let mut t = synaptic_a220_telemetry();
        t.syn_apu_switch = 0.0; // Off
        t.syn_wing_anti_ice = 0.0;
        t.apu_switch = true; // Standard-SimVar sagt: laeuft
        t.structural_deice = true; // Standard-SimVar sagt: an
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        // Runde 2: die APU-Frage ist entschieden — `APU SWITCH` hing beim
        // A220 in 71 Audit-Fluegen fest, der offizielle LVar ersetzt ihn.
        assert_eq!(
            snap.apu_switch,
            Some(false),
            "A22X APU Switch 0 = Off, die haengende SimVar zaehlt nicht"
        );
        assert_eq!(
            snap.wing_anti_ice,
            Some(true),
            "0 darf den Standard-SimVar nicht ueberschreiben"
        );

        // Und die Parkbremse bleibt unberuehrt am Standard-SimVar —
        // der beim A220 laut v1.3.5-Feldbefund korrekt liest.
        let mut t = synaptic_a220_telemetry();
        t.parking_brake = true;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert!(snap.parking_brake);
    }

    #[test]
    fn synaptic_a220_fma_lateral_and_vertical_priority() {
        // Lateral: APPR schlaegt LNAV schlaegt HDG.
        let mut t = synaptic_a220_telemetry();
        t.syn_fg_heading = 1.0;
        t.syn_fg_lnav = 1.0;
        t.syn_fg_approach = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.fma_lateral_mode, Some("APPR".to_string()));

        let mut t = synaptic_a220_telemetry();
        t.syn_fg_heading = 1.0;
        t.syn_fg_lnav = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.fma_lateral_mode, Some("LNAV".to_string()));

        let mut t = synaptic_a220_telemetry();
        t.syn_fg_heading = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.fma_lateral_mode, Some("HDG".to_string()));

        let t = synaptic_a220_telemetry();
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.fma_lateral_mode, None);

        // Vertical: ALT schlaegt VNAV schlaegt FLC schlaegt VS schlaegt FPA.
        let mut t = synaptic_a220_telemetry();
        t.syn_fg_vs = 1.0;
        t.syn_fg_vnav = 1.0;
        t.syn_fg_altitude = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.fma_vertical_mode, Some("ALT".to_string()));

        let mut t = synaptic_a220_telemetry();
        t.syn_fg_fpa = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.fma_vertical_mode, Some("FPA".to_string()));
    }

    #[test]
    fn synaptic_a220_master_caution_and_warning() {
        let mut t = synaptic_a220_telemetry();
        t.syn_caution_pba = 1.0;
        t.syn_warning_pba = 0.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.master_caution, Some(true));
        assert_eq!(snap.master_warning, Some(false));

        let t = synaptic_a220_telemetry();
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.master_caution, Some(false));
        assert_eq!(snap.master_warning, Some(false));
    }

    #[test]
    fn synaptic_a220_autobrake_and_flight_stage_pass_through_raw() {
        // Doku listet die Enum-Werte nur als Namensliste ohne Indizes —
        // wir raten NICHTS und reichen den Rohwert durch (Decode beim
        // ersten Live-Flug), analog zu MD-11/iFly.
        //
        // Audit 26.09.2026: der Autobrake-Wahlschalter ist inzwischen per
        // HubHop belegt (0=RTO 1=OFF 2=LO 3=MED 4=HI) — die Flugphase bleibt
        // roh.
        let mut t = synaptic_a220_telemetry();
        t.syn_autobrake = 2.0;
        t.syn_flight_stage = 4.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autobrake, Some("LO".to_string()));
        assert_eq!(snap.flight_phase_aircraft, Some("#4".to_string()));

        // 0 = RTO, eine echte Stellung — frueher verworfen (None).
        let t = synaptic_a220_telemetry();
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autobrake, Some("RTO".to_string()));
        assert_eq!(snap.flight_phase_aircraft, None);
    }

    // ---- Synaptic A220 Erweiterung (v1.3.5, Feldbefund 31.07.2026:
    // Thomas K. flog Klappen-Hebel Stufe 5, generisches SimVar zeichnete
    // 40 % auf — Anlass fuer den vollstaendigen Doku-Abgleich unten) ----

    #[test]
    fn synaptic_a220_flap_lever_maps_linearly_to_percent() {
        // ZWEI Skalen, beide festgenagelt:
        //   Doku-Skala 0-5 (falls eine Firmware sie je liefert) — und die
        //   BEOBACHTETE Skala 0-1 aus echten Fluegen (12.08.2026,
        //   ITY 4532: voller Hebel kam als 1.0 an, aufgezeichnet wurde
        //   durch die damalige Doppel-Division nur 0.2 → "LANDING
        //   CONFIG: INCOMPLETE" bei korrekt gesetzten Klappen).
        let mut t = synaptic_a220_telemetry();
        t.syn_flap_lever = 5.0; // Doku-Skala: FULL
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.flaps_position, 1.0);

        let mut t = synaptic_a220_telemetry();
        t.syn_flap_lever = 2.0; // Doku-Skala: Stufe 2
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert!((snap.flaps_position - 0.4).abs() < 1e-6);

        // Beobachtete Skala (der reale Addon-Stand): Werte 0..1.
        let mut t = synaptic_a220_telemetry();
        t.syn_flap_lever = 1.0; // voller Hebel, wie am 12.08. aufgezeichnet
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(
            snap.flaps_position, 1.0,
            "voller Hebel darf nie wieder als 0.2 enden"
        );

        let mut t = synaptic_a220_telemetry();
        t.syn_flap_lever = 0.8; // Stufe 4 auf der beobachteten Skala
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert!((snap.flaps_position - 0.8).abs() < 1e-6);
        assert!(
            snap.flaps_position >= 0.70,
            "Stufe 4 muss als konfiguriert gelten"
        );

        let mut t = synaptic_a220_telemetry();
        t.syn_flap_lever = 0.0; // hochgefahren
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.flaps_position, 0.0);

        // Stufe 4 (0.8) und 5 (1.0) muessen die bestehende
        // Stable-Approach-/PIREP-Schwelle (>=0.70 = "konfiguriert")
        // ueberschreiten — das war der ganze Punkt des Fixes.
        let mut t = synaptic_a220_telemetry();
        t.syn_flap_lever = 4.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert!(snap.flaps_position >= 0.70);
    }

    /// DLH 2248 (01.10.2026): LVar liest 0.0, die Raste steht auf 4/5 bzw. 5/5
    /// — die Klappen gelten als gesetzt, sonst ist die Landekonfiguration
    /// „nicht bewertbar".
    #[test]
    fn synaptic_a220_faellt_auf_die_hebelraste_zurueck_wenn_der_lvar_null_liest() {
        for (idx, erwartet) in [(5.0, 1.0_f32), (4.0, 0.8), (2.0, 0.4)] {
            let mut t = synaptic_a220_telemetry();
            t.syn_flap_lever = 0.0;
            t.flap_num_positions = 5.0;
            t.flap_handle_index = idx;
            let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
            assert!(
                (snap.flaps_position - erwartet).abs() < 1e-6,
                "Raste {idx}: {}",
                snap.flaps_position
            );
        }
        // Eingefahren bleibt eingefahren.
        let mut t = synaptic_a220_telemetry();
        t.syn_flap_lever = 0.0;
        t.flap_num_positions = 5.0;
        t.flap_handle_index = 0.0;
        assert_eq!(
            telemetry_to_snapshot(t, Simulator::Msfs2024).flaps_position,
            0.0
        );
        // Ein lesender LVar hat Vorrang vor der Raste.
        let mut t = synaptic_a220_telemetry();
        t.syn_flap_lever = 0.6;
        t.flap_num_positions = 5.0;
        t.flap_handle_index = 5.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert!((snap.flaps_position - 0.6).abs() < 1e-6);
        // Ein lesender Klappenwert hat bei JEDEM Muster Vorrang vor der Raste.
        let mut t = Telemetry::default();
        t.flaps_position = 0.25;
        t.flap_num_positions = 5.0;
        t.flap_handle_index = 5.0;
        assert!((telemetry_to_snapshot(t, Simulator::Msfs2024).flaps_position - 0.25).abs() < 1e-6);
    }

    /// Inventur 02.10.2026: Der Rueckgriff gilt fuer jedes Muster, nicht nur
    /// den A220 — die Raste liefert bei allen inventarisierten MSFS-Typen.
    #[test]
    fn klappenwert_faellt_bei_jedem_muster_auf_die_raste_zurueck() {
        let mut t = Telemetry::default();
        t.flaps_position = 0.0;
        t.flap_num_positions = 4.0;
        t.flap_handle_index = 3.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert!((snap.flaps_position - 0.75).abs() < 1e-6);
        // Eingefahren bleibt eingefahren, ohne Raste bleibt der Wert.
        let mut t = Telemetry::default();
        t.flaps_position = 0.0;
        t.flap_num_positions = 4.0;
        t.flap_handle_index = 0.0;
        assert_eq!(
            telemetry_to_snapshot(t, Simulator::Msfs2024).flaps_position,
            0.0
        );
        let mut t = Telemetry::default();
        t.flaps_position = 0.0;
        t.flap_num_positions = 0.0; // SimVar nicht gefuellt
        t.flap_handle_index = 3.0;
        assert_eq!(
            telemetry_to_snapshot(t, Simulator::Msfs2024).flaps_position,
            0.0
        );
    }

    /// P-11.27 (B-033, A220-Auswertung): Die Raste kommt aus den SimVars
    /// `FLAPS NUM HANDLE POSITIONS` / `FLAPS HANDLE INDEX` des Datenblocks,
    /// nie aus dem skalierten `FLAPS HANDLE PERCENT` (`flaps_position`).
    #[test]
    fn raste_kommt_aus_flap_num_positions_nie_aus_flaps_position() {
        let block = |werte: &[(&str, f64)]| {
            let mut buf: Vec<u8> = Vec::new();
            for f in TELEMETRY_FIELDS {
                let v = werte.iter().find(|(n, _)| *n == f.name).map_or(0.0, |(_, v)| *v);
                match f.kind {
                    FieldKind::Float64 => buf.extend_from_slice(&v.to_le_bytes()),
                    FieldKind::Int32 => buf.extend_from_slice(&0i32.to_le_bytes()),
                    FieldKind::String256 => buf.extend_from_slice(&[0u8; 256]),
                }
            }
            telemetry_to_snapshot(Telemetry::from_block(&buf), Simulator::Msfs2024)
        };
        // Skaliert „voll", Raste 3 von 5: die Raste bleibt 3/5.
        let snap = block(&[
            ("FLAPS HANDLE PERCENT", 1.0),
            ("FLAPS NUM HANDLE POSITIONS", 5.0),
            ("FLAPS HANDLE INDEX", 3.0),
        ]);
        assert_eq!((snap.flap_handle_index, snap.flap_num_positions), (Some(3), Some(5)));
        assert!((snap.flaps_position - 1.0).abs() < 1e-6);
        // Ohne Rastenzahl keine Raste — auch nicht aus `flaps_position`.
        let snap = block(&[("FLAPS HANDLE PERCENT", 1.0), ("FLAPS HANDLE INDEX", 3.0)]);
        assert_eq!((snap.flap_handle_index, snap.flap_num_positions), (None, None));
    }

    #[test]
    fn synaptic_a220_ap_master_and_submodes_from_fg_and_dedicated_lvar() {
        let mut t = synaptic_a220_telemetry();
        t.syn_ap_master = 1.0;
        t.syn_fg_heading = 1.0;
        t.syn_fg_altitude = 1.0;
        t.syn_fg_lnav = 1.0;
        t.syn_fg_approach = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_master, Some(true));
        assert_eq!(snap.autopilot_heading, Some(true));
        assert_eq!(snap.autopilot_altitude, Some(true));
        assert_eq!(snap.autopilot_nav, Some(true));
        assert_eq!(snap.autopilot_approach, Some(true));

        // Nothing set → everything false, not None (mirrors A346/A350).
        let t = synaptic_a220_telemetry();
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_master, Some(false));

        // Standard-SimVar gewinnt weiterhin per ODER, falls doch wired.
        let mut t = synaptic_a220_telemetry();
        t.ap_master = true;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autopilot_master, Some(true));
    }

    #[test]
    fn synaptic_a220_autothrottle_from_dedicated_lvar_not_none() {
        // Feldbefund: der Standardwert blieb den ganzen Testflug `None`.
        let mut t = synaptic_a220_telemetry();
        t.syn_at_master = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autothrottle_on, Some(true));

        let t = synaptic_a220_telemetry();
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(
            snap.autothrottle_on,
            Some(false),
            "A220 has its own dedicated LVar, so this is a real known-off, not a None-worthy unknown"
        );
    }

    #[test]
    fn synaptic_a220_seatbelt_and_no_smoking_signs() {
        let mut t = synaptic_a220_telemetry();
        t.syn_seatbelt_sign = 2.0; // ON
        t.syn_no_smoking_sign = 1.0; // AUTO
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.seatbelts_sign, Some(2));
        assert_eq!(snap.no_smoking_sign, Some(1));

        let t = synaptic_a220_telemetry();
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.seatbelts_sign, Some(0)); // OFF, not None — A220 has its own LVar
        assert_eq!(snap.no_smoking_sign, Some(0));
    }

    // Inspector-tool per-watch error attribution. Bug: `InspectorWatch.error`
    // was documented ("set whenever a SIMCONNECT_RECV_EXCEPTION fires for
    // this entry during registration") but nothing ever wrote it — the
    // dispatch loop only logged the exception and looked up the *main
    // telemetry* field table, never touching the inspector state at all.
    // A pilot who mistyped an LVar name in the Inspector tool saw the
    // watch sit forever at "no value", indistinguishable from "sim hasn't
    // sent data yet".

    #[test]
    fn inspector_watch_for_exception_finds_the_matching_watch() {
        let send_ids = vec![(101, 7u32), (102, 8u32), (103, 9u32)];
        assert_eq!(inspector_watch_for_exception(&send_ids, 102), Some(8));
    }

    #[test]
    fn inspector_watch_for_exception_ignores_unrelated_send_ids() {
        // An exception from some other SimConnect call entirely (e.g. the
        // main telemetry definition) must not be misattributed to an
        // inspector watch just because *a* table lookup succeeds.
        let send_ids = vec![(101, 7u32)];
        assert_eq!(inspector_watch_for_exception(&send_ids, 999), None);
    }

    #[test]
    fn inspector_watch_for_exception_empty_table_is_none() {
        assert_eq!(inspector_watch_for_exception(&[], 42), None);
    }

    #[test]
    fn inspector_state_set_error_flags_only_the_matching_watch_id() {
        let mut state = InspectorState::default();
        let good = state.add(
            "PLANE ALTITUDE".to_string(),
            "feet".to_string(),
            WatchKind::Number,
        );
        let bad = state.add(
            "L:TYPO_NOT_A_REAL_LVAR".to_string(),
            "number".to_string(),
            WatchKind::Number,
        );

        state.set_error(bad, "SimConnect exception #3".to_string());

        let bad_watch = state.watches.iter().find(|w| w.id == bad).unwrap();
        assert_eq!(bad_watch.error.as_deref(), Some("SimConnect exception #3"));
        let good_watch = state.watches.iter().find(|w| w.id == good).unwrap();
        assert_eq!(good_watch.error, None);
    }

    // v0.20.x QS: `set_error` used to key on the watch NAME, not its
    // stable `id`. Nothing stops a pilot from adding the same SimVar/
    // LVar name twice (e.g. once as Number, once as Bool, to see which
    // interpretation actually works) — with a name-keyed lookup, an
    // exception belonging to the SECOND watch would land on the FIRST
    // one instead (first match wins), leaving the actually-failing
    // watch stuck at `error: None` forever — the exact bug this whole
    // feature exists to fix, just for the duplicate-name case.
    #[test]
    fn inspector_state_set_error_distinguishes_two_watches_with_the_same_name() {
        let mut state = InspectorState::default();
        let as_number = state.add(
            "L:AMBIGUOUS_LVAR".to_string(),
            "number".to_string(),
            WatchKind::Number,
        );
        let as_bool = state.add(
            "L:AMBIGUOUS_LVAR".to_string(),
            "bool".to_string(),
            WatchKind::Bool,
        );

        // Only the SECOND watch (as_bool) actually failed.
        state.set_error(as_bool, "SimConnect exception #3".to_string());

        let number_watch = state.watches.iter().find(|w| w.id == as_number).unwrap();
        assert_eq!(
            number_watch.error, None,
            "the Number watch never failed — a name-keyed lookup would wrongly flag it too"
        );
        let bool_watch = state.watches.iter().find(|w| w.id == as_bool).unwrap();
        assert_eq!(bool_watch.error.as_deref(), Some("SimConnect exception #3"));
    }

    #[test]
    fn inspector_state_set_error_on_unknown_id_is_a_harmless_noop() {
        // The exception can legitimately arrive after the pilot already
        // removed the watch from the UI — must not panic or affect other
        // entries.
        let mut state = InspectorState::default();
        state.add(
            "PLANE ALTITUDE".to_string(),
            "feet".to_string(),
            WatchKind::Number,
        );
        state.set_error(9999, "SimConnect exception #3".to_string());
        assert!(state.watches.iter().all(|w| w.error.is_none()));
    }

    #[test]
    fn inspector_state_clear_errors_resets_every_watch_for_a_fresh_registration_attempt() {
        let mut state = InspectorState::default();
        let id = state.add(
            "L:TYPO_NOT_A_REAL_LVAR".to_string(),
            "number".to_string(),
            WatchKind::Number,
        );
        state.set_error(id, "SimConnect exception #3".to_string());
        assert!(state.watches[0].error.is_some());

        state.clear_errors();

        assert_eq!(state.watches[0].error, None);
    }

    // ================================================================
    // Audit 26.09.2026 (705 MSFS-2024-Fluege) — Gruppe K. Jeder Test ist
    // mit dem Stand davor rot: dort landeten die Muster auf `Default`,
    // lasen die falsche Wertetabelle oder das Signal fehlte ganz.
    // ================================================================

    const PFAD_738: &str = r"E:\MSFS24_Community\Community\pmdg-aircraft-738\SimObjects\Airplanes\PMDG 737-800\aircraft.cfg";
    const PFAD_77W: &str =
        r"D:\Community\pmdg-aircraft-77w\SimObjects\Airplanes\PMDG 777-300ER\aircraft.cfg";

    fn pmdg737_telemetry() -> Telemetry {
        let mut t = Telemetry::default();
        t.title = "737-800 PAX BW SC".into();
        t.atc_model = "B738".into();
        t
    }

    fn pmdg777_telemetry() -> Telemetry {
        let mut t = Telemetry::default();
        t.title = "777-300ER".into();
        t.atc_model = "B77W".into();
        t
    }

    fn msfs2024_a350() -> Telemetry {
        let mut t = Telemetry::default();
        t.title = "A350-900 (No Cabin)".into();
        t.atc_model = "A359".into();
        t
    }

    fn msfs2024_a380() -> Telemetry {
        let mut t = Telemetry::default();
        t.title = "A380-800 RR Basic".into();
        t.atc_model = "A380-800".into();
        t
    }

    fn phenom_telemetry() -> Telemetry {
        let mut t = Telemetry::default();
        t.title = "FSReborn Phenom 300E Oberon Interior".into();
        t.atc_model = "E55P".into();
        t
    }

    /// A1: die Kette `parse` → Profil nutzt den aircraft.cfg-Pfad.
    #[test]
    fn a1_pmdg_ohne_hersteller_im_titel_wird_ueber_den_pfad_erkannt() {
        let snap = telemetry_to_snapshot_mit_pfad(
            pmdg737_telemetry(),
            Simulator::Msfs2024,
            Some(PFAD_738),
        );
        assert_eq!(snap.aircraft_profile, AircraftProfile::Pmdg737);
        let snap = telemetry_to_snapshot_mit_pfad(
            pmdg777_telemetry(),
            Simulator::Msfs2024,
            Some(PFAD_77W),
        );
        assert_eq!(snap.aircraft_profile, AircraftProfile::Pmdg777);
        // Ohne Pfad kein Titel-Rueckfall — "737-800 …" allein ist mehrdeutig.
        let snap = telemetry_to_snapshot(pmdg737_telemetry(), Simulator::Msfs2024);
        assert_eq!(snap.aircraft_profile, AircraftProfile::Default);
    }

    /// A1 ueber den echten Byte-Pfad (`parse`), nicht nur die Mapping-Stufe.
    #[test]
    fn a1_parse_reicht_den_pfad_bis_zur_erkennung_durch() {
        let total: usize = TELEMETRY_FIELDS.iter().map(|f| f.kind.size()).sum();
        let mut buf = vec![0u8; total];
        let titel = b"777F";
        buf[..titel.len()].copy_from_slice(titel);
        let snap = parse(&buf, Simulator::Msfs2024, Some(PFAD_77W));
        assert_eq!(snap.aircraft_profile, AircraftProfile::Pmdg777);
        assert_eq!(
            snap.cockpit_rohwerte.and_then(|r| r.cfg_pfad).as_deref(),
            Some(PFAD_77W),
            "der Pfad laeuft als Diagnose-Rohwert mit ins Log"
        );
    }

    #[test]
    fn a1_msfs2024_titel_fuer_a350_und_a380() {
        let snap = telemetry_to_snapshot(msfs2024_a350(), Simulator::Msfs2024);
        assert_eq!(snap.aircraft_profile, AircraftProfile::IniA350);
        let snap = telemetry_to_snapshot(msfs2024_a380(), Simulator::Msfs2024);
        assert_eq!(snap.aircraft_profile, AircraftProfile::IniA380);
        // Leeres ATC MODEL (kam im Audit vor) → Profil-Fallback A388.
        let mut t = msfs2024_a380();
        t.atc_model = String::new();
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.aircraft_icao.as_deref(), Some("A388"));
    }

    /// A4: FBW A380X hat eine eigene Autobrake-Tabelle.
    #[test]
    fn a4_fbw_a380x_autobrake_eigene_tabelle() {
        let a380x = |mode: f64| {
            let mut t = Telemetry::default();
            t.title = "FlyByWire A380X (A380-842) No Cabin".into();
            t.atc_model = "A388".into();
            t.fbw_autobrake_armed_mode = mode;
            telemetry_to_snapshot(t, Simulator::Msfs2024).autobrake
        };
        for (roh, want) in [
            (0.0, "DISARM"),
            (1.0, "BTV"),
            (2.0, "LOW"),
            (3.0, "L2"),
            (4.0, "L3"),
            (5.0, "HIGH"),
            (6.0, "RTO"),
        ] {
            assert_eq!(a380x(roh).as_deref(), Some(want), "roh={roh}");
        }
        // Der A32NX behaelt seine Tabelle (2 = MED, nicht LOW).
        let mut t = fbw_telemetry();
        t.fbw_autobrake_armed_mode = 2.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autobrake.as_deref(), Some("MED"));
    }

    /// A5: 0 ist beim A220 RTO und beim MD-11 T.O. — echte Stellungen.
    #[test]
    fn a5_autobrake_null_ist_eine_stellung() {
        for (roh, want) in [
            (0.0, "RTO"),
            (1.0, "OFF"),
            (2.0, "LO"),
            (3.0, "MED"),
            (4.0, "HI"),
        ] {
            let mut t = synaptic_a220_telemetry();
            t.syn_autobrake = roh;
            let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
            assert_eq!(snap.autobrake.as_deref(), Some(want), "A220 roh={roh}");
        }
        for (roh, want) in [
            (0.0, "T.O."),
            (1.0, "OFF"),
            (2.0, "MIN"),
            (3.0, "MED"),
            (4.0, "MAX"),
        ] {
            let mut t = md11_telemetry();
            t.md11_autobrake_sw = roh;
            let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
            assert_eq!(snap.autobrake.as_deref(), Some(want), "MD-11 roh={roh}");
        }
        // Unbelegter Wert faellt auf, statt falsch beschriftet zu werden.
        let mut t = md11_telemetry();
        t.md11_autobrake_sw = 7.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.autobrake.as_deref(), Some("#7"));
    }

    /// A6: Fenix `L:A_FC_SPEEDBRAKE` 0 = ARMED, 1 = RET.
    #[test]
    fn a6_fenix_spoiler_armed_aus_dem_hebel() {
        let mut t = fenix_premium_telemetry();
        t.fnx_speedbrake_handle = 0.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.spoilers_armed, Some(true));
        for roh in [1.0, 2.0, 3.0] {
            let mut t = fenix_premium_telemetry();
            t.fnx_speedbrake_handle = roh;
            let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
            assert_eq!(snap.spoilers_armed, Some(false), "roh={roh}");
        }
    }

    /// A7: Fenix Transponder im PMDG-Vokabular.
    #[test]
    fn a7_fenix_transponder_modus() {
        let xpdr = |op: f64, mode: f64| {
            let mut t = fenix_premium_telemetry();
            t.fnx_xpdr_operation = op;
            t.fnx_xpdr_mode = mode;
            telemetry_to_snapshot(t, Simulator::Msfs2024).xpdr_mode_label
        };
        assert_eq!(
            xpdr(0.0, 2.0).as_deref(),
            Some("STBY"),
            "ATC STBY schlaegt TCAS"
        );
        assert_eq!(xpdr(1.0, 0.0).as_deref(), Some("XPNDR"));
        assert_eq!(xpdr(2.0, 1.0).as_deref(), Some("TA"));
        assert_eq!(xpdr(1.0, 2.0).as_deref(), Some("TA-RA"));
        assert_eq!(
            xpdr(5.0, 2.0),
            None,
            "unbekannte Stellung wird nicht geraten"
        );
    }

    /// A8: iniBuilds A350 (MSFS-2024-Titel) — Spoiler, APU, TCAS.
    #[test]
    fn a8_a350_spoiler_apu_und_tcas() {
        let mut t = msfs2024_a350();
        t.ini_spoilers_armed = 1.0;
        t.apu_switch = true; // Standard-SimVar klemmt laut Audit auf true
        t.ini_apu_master_switch = 0.0;
        t.ini_tcas_mode = 2.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.spoilers_armed, Some(true));
        assert_eq!(
            snap.apu_switch,
            Some(false),
            "Overhead-Schalter ersetzt die SimVar"
        );
        assert_eq!(snap.xpdr_mode_label.as_deref(), Some("TA-RA"));

        let tcas_mit = |roh: f64, zustand: Option<f64>| {
            let mut t = msfs2024_a350();
            t.ini_tcas_mode = roh;
            t.std_transponder_state = zustand;
            telemetry_to_snapshot(t, Simulator::Msfs2024).xpdr_mode_label
        };
        let tcas = |roh: f64| tcas_mit(roh, None);
        // 0 = TCAS aus; STBY nur, wenn der Transponder selbst STBY meldet
        // (gemessen 28.09.2026), sonst ALT — ohne Zustand keine Aussage.
        assert_eq!(tcas_mit(0.0, Some(1.0)).as_deref(), Some("STBY"));
        assert_eq!(tcas_mit(0.0, Some(5.0)).as_deref(), Some("ALT"));
        assert_eq!(tcas(0.0), None);
        assert_eq!(tcas(3.0).as_deref(), Some("TA"));
        assert_eq!(tcas(1.0), None, "1 ist fuer die A350 nicht belegt");

        let mut t = msfs2024_a350();
        t.ini_apu_master_switch = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.apu_switch, Some(true));
    }

    /// A9: iniBuilds A380 — Spoiler, APU, Anschnallzeichen gespiegelt.
    #[test]
    fn a9_a380_spoiler_apu_und_anschnallzeichen() {
        let mut t = msfs2024_a380();
        t.ini_spoilers_armed = 1.0;
        t.spoilers_armed = true;
        t.ini_apu_master_switch = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        // 28.09.2026 mit „Flugzeug vermessen" bestätigt: die LVar geht mit.
        assert_eq!(snap.spoilers_armed, Some(true));
        assert_eq!(snap.apu_switch, Some(true));
        for (roh, want) in [(0.0, 2u8), (1.0, 1), (2.0, 0)] {
            let mut t = msfs2024_a380();
            t.ini_seatbelts_switch = roh;
            let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
            assert_eq!(snap.seatbelts_sign, Some(want), "roh={roh}");
        }
    }

    /// A10: Aerosoft A346 Transponder + APU.
    #[test]
    fn a10_a346_transponder_und_apu() {
        let mut t = a346_telemetry();
        t.a346_xpdr_stby_auto_on = 1.0;
        t.a346_xpdr_tcas_mode = 2.0;
        t.a346_apu_master_on = 1.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.xpdr_mode_label.as_deref(), Some("TA-RA"));
        assert_eq!(snap.apu_switch, Some(true));

        let mut t = a346_telemetry();
        t.apu_switch = true; // Standard-SimVar gilt fuer die A346 nicht mehr
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.xpdr_mode_label.as_deref(), Some("STBY"));
        assert_eq!(snap.apu_switch, Some(false));
    }

    /// A11: MD-11 Transponder-Modusknopf.
    #[test]
    fn a11_md11_transponder() {
        for (roh, want) in [(0.0, "STBY"), (1.0, "XPNDR"), (2.0, "TA"), (3.0, "TA-RA")] {
            let mut t = md11_telemetry();
            t.md11_xpdr_mode_kb = roh;
            let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
            assert_eq!(snap.xpdr_mode_label.as_deref(), Some(want), "roh={roh}");
        }
    }

    /// A12 + A14: Phenom Anschnallzeichen; keine Spoiler, keine APU.
    #[test]
    fn a12_a14_phenom_anschnallzeichen_und_fehlende_bauteile() {
        for (roh, want) in [(0.0, 0u8), (1.0, 2), (2.0, 2)] {
            let mut t = phenom_telemetry();
            t.fsr_pax_switch = roh;
            let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
            assert_eq!(snap.seatbelts_sign, Some(want), "roh={roh}");
        }
        let mut t = phenom_telemetry();
        t.apu_switch = true;
        t.spoilers_armed = true;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(
            snap.spoilers_armed, None,
            "Phenom hat keine armierbaren Spoiler"
        );
        assert_eq!(snap.apu_switch, None, "Phenom hat keine APU");
        assert_eq!(snap.apu_pct_rpm, None);
        assert_eq!(snap.autobrake, None);
    }

    /// A14: A220 — die Doku kennt keinen ARM-Zustand.
    #[test]
    fn a14_a220_spoiler_armed_nicht_messbar() {
        let mut t = synaptic_a220_telemetry();
        t.spoilers_armed = false;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.spoilers_armed, None);
        // Andere Muster behalten ihr gemessenes Nein.
        let snap = telemetry_to_snapshot(md11_telemetry(), Simulator::Msfs2024);
        assert_eq!(snap.spoilers_armed, Some(false));
    }

    /// A13: PMDG 737 ohne SDK-Block — die Schalter-LVars.
    #[test]
    fn a13_pmdg737_ohne_sdk_aus_den_schalter_lvars() {
        let mut t = pmdg737_telemetry();
        t.pmdg737_speedbrake_arm_sw = 1.0;
        t.pmdg737_xpdr_mode_sw = 40.0;
        t.pmdg737_autobrake_sw = 30.0;
        t.pmdg737_fasten_belts_sw = 50.0;
        let snap = telemetry_to_snapshot_mit_pfad(t, Simulator::Msfs2024, Some(PFAD_738));
        assert_eq!(snap.spoilers_armed, Some(true));
        assert_eq!(snap.xpdr_mode_label.as_deref(), Some("TA-RA"));
        assert_eq!(snap.autobrake.as_deref(), Some("2"));
        assert_eq!(snap.seatbelts_sign, Some(1));

        for (roh, want) in [
            (0.0, "RTO"),
            (10.0, "OFF"),
            (20.0, "1"),
            (40.0, "3"),
            (50.0, "MAX"),
        ] {
            let mut t = pmdg737_telemetry();
            t.pmdg737_autobrake_sw = roh;
            let snap = telemetry_to_snapshot_mit_pfad(t, Simulator::Msfs2024, Some(PFAD_738));
            assert_eq!(snap.autobrake.as_deref(), Some(want), "roh={roh}");
        }
        // Schalter mitten im Weg → kein Label statt eines geratenen.
        let mut t = pmdg737_telemetry();
        t.pmdg737_xpdr_mode_sw = 15.0;
        let snap = telemetry_to_snapshot_mit_pfad(t, Simulator::Msfs2024, Some(PFAD_738));
        assert_eq!(snap.xpdr_mode_label, None);
    }

    /// A13: PMDG 777 ohne SDK-Block.
    #[test]
    fn a13_pmdg777_ohne_sdk_aus_den_schalter_lvars() {
        let mut t = pmdg777_telemetry();
        t.pmdg777_speedbrake_lever_sw = 200.0;
        t.pmdg777_xpdr_mode_sw = 20.0;
        t.pmdg777_seat_belts_sw = 100.0;
        let snap = telemetry_to_snapshot_mit_pfad(t, Simulator::Msfs2024, Some(PFAD_77W));
        assert_eq!(snap.spoilers_armed, Some(true));
        assert_eq!(snap.xpdr_mode_label.as_deref(), Some("XPNDR"));
        assert_eq!(snap.seatbelts_sign, Some(2));

        for roh in [0.0, 300.0] {
            let mut t = pmdg777_telemetry();
            t.pmdg777_speedbrake_lever_sw = roh;
            let snap = telemetry_to_snapshot_mit_pfad(t, Simulator::Msfs2024, Some(PFAD_77W));
            assert_eq!(
                snap.spoilers_armed,
                Some(false),
                "roh={roh}: RET bzw. ausgefahren"
            );
        }
    }

    /// Profil-Gate: die neuen LVars beheizt, aber ein C172 bleibt auf dem
    /// Standard-Pfad.
    #[test]
    fn gruppe_k_leakt_nicht_in_fremde_muster() {
        let mut t = Telemetry::default();
        t.title = "Asobo C172".into();
        t.atc_model = "C172".into();
        t.fnx_xpdr_operation = 2.0;
        t.fnx_xpdr_mode = 2.0;
        t.ini_spoilers_armed = 1.0;
        t.ini_apu_master_switch = 1.0;
        t.ini_tcas_mode = 2.0;
        t.ini_seatbelts_switch = 0.0;
        t.a346_xpdr_stby_auto_on = 2.0;
        t.a346_xpdr_tcas_mode = 2.0;
        t.a346_apu_master_on = 1.0;
        t.md11_xpdr_mode_kb = 3.0;
        t.fsr_pax_switch = 2.0;
        t.pmdg737_speedbrake_arm_sw = 1.0;
        t.pmdg737_xpdr_mode_sw = 40.0;
        t.pmdg737_autobrake_sw = 50.0;
        t.pmdg737_fasten_belts_sw = 100.0;
        t.pmdg777_speedbrake_lever_sw = 200.0;
        t.pmdg777_xpdr_mode_sw = 40.0;
        t.pmdg777_seat_belts_sw = 100.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert_eq!(snap.xpdr_mode_label, None);
        assert_eq!(snap.seatbelts_sign, None);
        assert_eq!(snap.spoilers_armed, Some(false));
        assert_eq!(snap.apu_switch, Some(false));
        assert_eq!(snap.autobrake, None);
        // Teil-B-Rohwerte: beim C172 nur Standard-SimVars — hier ohne
        // SEATBELTS/TRANSPONDER STATE, weil `Telemetry::default()` sie als
        // "nicht im Block" (None) fuehrt; ueber `parse` stehen sie drin
        // (siehe `runde2_rohwerte_*`).
        let roh = snap.cockpit_rohwerte.expect("MSFS liefert immer Rohwerte");
        assert_eq!(
            roh.werte.keys().cloned().collect::<Vec<_>>(),
            vec!["AUTO BRAKE SWITCH CB".to_string()]
        );
    }

    // ================================================================
    // Runde 2 (26.09.2026): Belegungen aus Paketen/Hersteller-SDKs.
    // Alle Faelle laufen durch die ECHTE Kette: Byte-Puffer in der
    // Reihenfolge von TELEMETRY_FIELDS → `parse` → Snapshot. Ein Name,
    // der nicht registriert ist, laesst den Puffer-Bau scheitern.
    // ================================================================

    fn runde2_puffer(titel: &str, atc: &str, werte: &[(&str, f64)]) -> Vec<u8> {
        let mut buf = Vec::new();
        let mut getroffen = vec![false; werte.len()];
        let mut wert = |name: &str| -> Option<f64> {
            let mut v = None;
            for (i, (n, w)) in werte.iter().enumerate() {
                if *n == name {
                    v = Some(*w);
                    getroffen[i] = true;
                }
            }
            v
        };
        for f in TELEMETRY_FIELDS {
            match f.kind {
                FieldKind::String256 => {
                    let mut feld = [0u8; 256];
                    let text = match f.name {
                        "TITLE" => titel,
                        "ATC MODEL" => atc,
                        _ => "",
                    };
                    feld[..text.len()].copy_from_slice(text.as_bytes());
                    buf.extend_from_slice(&feld);
                }
                FieldKind::Float64 => {
                    let v = wert(f.name).unwrap_or(0.0);
                    buf.extend_from_slice(&v.to_le_bytes());
                }
                FieldKind::Int32 => {
                    let v = wert(f.name).unwrap_or(0.0) as i32;
                    buf.extend_from_slice(&v.to_le_bytes());
                }
            }
        }
        for (i, (n, _)) in werte.iter().enumerate() {
            assert!(
                getroffen[i] || OPTIONALE_FELDER.iter().any(|f| f.name == *n),
                "{n} ist nicht in TELEMETRY_FIELDS registriert"
            );
        }
        buf
    }

    /// Werte fuer `OPTIONALE_FELDER` aus derselben Liste wie der Puffer —
    /// sie kommen im Adapter aus eigenen Definitionen. Wie im Puffer liefert
    /// der Sim jedes Feld (Default 0), sofern nicht anders angegeben.
    fn optionale_aus(werte: &[(&str, f64)]) -> OptionaleWerte {
        let mut o = OptionaleWerte::default();
        for (i, f) in OPTIONALE_FELDER.iter().enumerate() {
            let v = werte
                .iter()
                .find(|(n, _)| *n == f.name)
                .map_or(0.0, |(_, v)| *v);
            o.einlesen(i, &v.to_le_bytes());
        }
        o
    }

    fn runde2(titel: &str, atc: &str, werte: &[(&str, f64)]) -> SimSnapshot {
        runde3(titel, atc, None, werte)
    }

    // ---- Standard-Anschnallzeichen erst nach einmal AN (26.10.2026) ----

    /// Folge von Bloecken mit EINER Sperre, wie im Adapter.
    fn anschnall_folge(titel: &str, atc: &str, folge: &[(&str, f64)]) -> Vec<Option<u8>> {
        let mut sperre = StandardAnschnallSperre::default();
        folge
            .iter()
            .map(|(name, wert)| {
                let werte = [(*name, *wert)];
                parse_mit_eingaben(
                    &runde2_puffer(titel, atc, &werte),
                    Simulator::Msfs2024,
                    None,
                    &std::collections::BTreeMap::new(),
                    &optionale_aus(&werte),
                    &[],
                    &mut sperre,
                )
                .seatbelts_sign
            })
            .collect()
    }

    const STD_GURT: &str = "CABIN SEATBELTS ALERT SWITCH";

    #[test]
    fn standard_anschnallzeichen_dauerhaft_null_bleibt_unbekannt() {
        // LTU 152 / ICE 520: die SimVar steht den ganzen Flug auf 0 —
        // kein „AUS" mehr, die Kabine wartet auf FL100.
        let f = anschnall_folge(BARON.0, BARON.1, &[(STD_GURT, 0.0); 20]);
        assert!(f.iter().all(Option::is_none), "{f:?}");
    }

    #[test]
    fn standard_anschnallzeichen_einzelner_ausschlag_gibt_nicht_frei() {
        let f = anschnall_folge(
            BARON.0,
            BARON.1,
            &[(STD_GURT, 0.0), (STD_GURT, 1.0), (STD_GURT, 0.0), (STD_GURT, 0.0)],
        );
        assert_eq!(f, vec![None, None, None, None]);
    }

    #[test]
    fn standard_anschnallzeichen_nach_an_zaehlt_aus_wieder_sofort() {
        // FBW A380X bedient die SimVar: AN vor dem Start, AUS im Steigflug
        // → AUS kommt wie bisher als Some(0) an.
        let f = anschnall_folge(
            FBW_EK.0,
            FBW_EK.1,
            &[
                (STD_GURT, 0.0),
                (STD_GURT, 1.0),
                (STD_GURT, 1.0),
                (STD_GURT, 1.0),
                (STD_GURT, 0.0),
            ],
        );
        assert_eq!(f, vec![None, None, Some(2), Some(2), Some(0)]);
    }

    #[test]
    fn anschnall_sperre_beruehrt_profile_mit_eigener_quelle_nicht() {
        // Fenix: eigene LVar, AUS gilt sofort — trotz frischer Sperre.
        let f = anschnall_folge("FenixA320 CFM SL", "A320", &[("L:S_OH_SIGNS", 0.0)]);
        assert_eq!(f, vec![Some(0)]);
    }

    // ---- BlueBird 757 (26.10.2026, Hersteller-Liste) ----

    const BBS_LTU: (&str, &str) = ("BlueBird 757-200 RR LTU D-AMUZ", "B752");

    #[test]
    fn bluebird_757_schilder_aus_den_schaltern() {
        for (roh, soll) in [(0.0, Some(0)), (1.0, Some(1)), (2.0, Some(2)), (1.5, None)] {
            let s = runde2(
                BBS_LTU.0,
                BBS_LTU.1,
                &[
                    ("L:B757_OVHD_SEATBELTS_SWITCH", roh),
                    ("L:B757_OVHD_NO_SMOKING_SWITCH", roh),
                    // Die tote Standard-SimVar zaehlt nicht mehr.
                    (STD_GURT, 0.0),
                ],
            );
            assert_eq!(s.seatbelts_sign, soll, "Gurt {roh}");
            assert_eq!(s.no_smoking_sign, soll, "Rauchen {roh}");
        }
        let s = runde2(BBS_LTU.0, BBS_LTU.1, &[("L:B757_OVHD_SEATBELTS_SWITCH", 2.0)]);
        assert_eq!(s.aircraft_profile, AircraftProfile::BlueBird757);
        assert_eq!(
            s.cockpit_rohwerte
                .as_ref()
                .and_then(|r| r.werte.get("L:B757_OVHD_SEATBELTS_SWITCH"))
                .copied(),
            Some(2.0)
        );
    }

    #[test]
    fn bluebird_757_anschnallzeichen_erst_nach_einmal_an() {
        // Laeuft die LVar ins Leere (0), kein „AUS" nach dem Abheben.
        let f = anschnall_folge(BBS_LTU.0, BBS_LTU.1, &[("L:B757_OVHD_SEATBELTS_SWITCH", 0.0); 10]);
        assert!(f.iter().all(Option::is_none), "{f:?}");
        // Echter Ablauf: AN vor dem Rollen, AUS im Steigflug → sofort.
        let f = anschnall_folge(
            BBS_LTU.0,
            BBS_LTU.1,
            &[
                ("L:B757_OVHD_SEATBELTS_SWITCH", 0.0),
                ("L:B757_OVHD_SEATBELTS_SWITCH", 2.0),
                ("L:B757_OVHD_SEATBELTS_SWITCH", 2.0),
                ("L:B757_OVHD_SEATBELTS_SWITCH", 0.0),
            ],
        );
        assert_eq!(f, vec![None, None, Some(2), Some(0)]);
    }

    #[test]
    fn bluebird_757_lichter_apu_autobrake_transponder() {
        let aus = runde2(BBS_LTU.0, BBS_LTU.1, &[]);
        assert_eq!(aus.light_beacon, Some(false));
        assert_eq!(aus.light_landing, Some(false));
        assert_eq!(aus.light_wing, Some(false));
        assert_eq!(aus.apu_switch, Some(false));
        assert_eq!(aus.autobrake.as_deref(), Some("RTO"));
        assert_eq!(aus.xpdr_mode_label.as_deref(), Some("STBY"));
        let an = runde2(
            BBS_LTU.0,
            BBS_LTU.1,
            &[
                ("L:B757_OVHD_BEACON_LIGHT", 1.0),
                ("L:B757_OVHD_STROBE", 1.0),
                ("L:B757_OVHD_NAV_LIGHTS", 1.0),
                ("L:B757_OVHD_LOGO_BUTTON", 1.0),
                ("L:B757_OVHD_WING_LIGHTS", 1.0),
                ("L:B757_OVHD_NOSE_LANDING_LIGHT", 1.0),
                ("L:B757_OVHD_APU_SWITCH", 2.0),
                ("L:BBS_AUTOBRAKE_KNOB", 7.0),
                ("L:B757_PED_TCAS_MODE_KNOB", 4.0),
            ],
        );
        assert_eq!(an.light_beacon, Some(true));
        assert_eq!(an.light_strobe, Some(true));
        assert_eq!(an.light_nav, Some(true));
        assert_eq!(an.light_logo, Some(true));
        assert_eq!(an.light_wing, Some(true));
        assert_eq!(an.light_landing, Some(true));
        assert_eq!(an.apu_switch, Some(true), "START zaehlt als an");
        assert_eq!(an.autobrake.as_deref(), Some("MAX"));
        assert_eq!(an.xpdr_mode_label.as_deref(), Some("TA-RA"));
        for (knopf, soll) in [(1.0, "OFF"), (2.0, "DISARM"), (3.0, "1"), (6.0, "4")] {
            let s = runde2(BBS_LTU.0, BBS_LTU.1, &[("L:BBS_AUTOBRAKE_KNOB", knopf)]);
            assert_eq!(s.autobrake.as_deref(), Some(soll), "{knopf}");
        }
        // Der alte NAV-Schalter `B757_OVHD_BEACON` ist nicht registriert —
        // ein Beacon aus ihm waere falsch.
        assert!(!TELEMETRY_FIELDS.iter().any(|f| f.name == "L:B757_OVHD_BEACON"));
    }

    #[test]
    fn bluebird_757_autopilot_aus_den_mcp_lampen() {
        let s = runde2(
            BBS_LTU.0,
            BBS_LTU.1,
            &[
                ("L:B757_MCP_CMD_3_BUTTON", 1.0),
                ("L:B757_MCP_HOLD_2_BUTTON", 1.0),
                ("L:B757_MCP_LNAV_BUTTON", 1.0),
            ],
        );
        assert_eq!(s.autopilot_master, Some(true));
        assert_eq!(s.autopilot_altitude, Some(true));
        assert_eq!(s.autopilot_nav, Some(true));
        assert_eq!(s.autopilot_heading, Some(false));
        assert_eq!(s.autopilot_approach, Some(false));
        let s = runde2(BBS_LTU.0, BBS_LTU.1, &[("L:B757_MCP_LOC_BUTTON", 1.0)]);
        assert_eq!(s.autopilot_approach, Some(true), "LOC = Anflug");
        assert_eq!(s.autopilot_master, Some(false));
    }

    #[test]
    fn bluebird_lvars_beruehren_andere_muster_nicht() {
        let werte = [
            ("L:B757_OVHD_SEATBELTS_SWITCH", 2.0),
            ("L:B757_OVHD_BEACON_LIGHT", 1.0),
            ("L:B757_MCP_CMD_1_BUTTON", 1.0),
            ("L:BBS_AUTOBRAKE_KNOB", 7.0),
        ];
        let baron = runde2(BARON.0, BARON.1, &werte);
        assert_eq!(baron.seatbelts_sign, Some(0), "Standard-SimVar, offene Sperre");
        assert_eq!(baron.light_beacon, Some(false));
        assert_eq!(baron.autopilot_master, Some(false));
        assert!(baron.autobrake.as_deref() != Some("MAX"));
        let fss = runde2(FSS_E190.0, FSS_E190.1, &werte);
        assert_eq!(fss.seatbelts_sign, Some(0));
        assert_eq!(fss.autopilot_master, Some(false));
    }

    // ---- Optionale SimVars + Laengenwaechter (Pilot 15, MSFS 2020) ----

    #[test]
    fn hauptdefinition_enthaelt_keine_optionale_simvar() {
        // Eine optionale SimVar in der Hauptdefinition verschiebt bei
        // Ablehnung jedes spaetere Feld (Befund Pilot 15, 16.10.2026).
        for opt in OPTIONALE_FELDER {
            assert!(
                TELEMETRY_FIELDS.iter().all(|f| f.name != opt.name),
                "{} gehoert nicht in TELEMETRY_FIELDS",
                opt.name
            );
        }
        assert_eq!(
            OPTIONALE_FELDER[OPT_FUEL_EX1].name,
            "FUEL TOTAL QUANTITY WEIGHT EX1"
        );
        // Eine optionale Definition traegt genau ein f64 (`einlesen`).
        assert!(OPTIONALE_FELDER
            .iter()
            .all(|f| matches!(f.kind, FieldKind::Float64)));
    }

    /// Hauptblock mit Werten angelehnt an Pilot 15, JBU1500, 14.10.2026.
    fn jbu1500_block() -> Vec<u8> {
        runde2_puffer(
            "Asobo A320 Neo",
            "A20N",
            &[
                ("FUEL TOTAL QUANTITY WEIGHT", 6_600.0),
                ("TOTAL WEIGHT", 140_000.0),
                ("EMPTY WEIGHT", 106_757.0),
                ("AMBIENT WIND DIRECTION", 20.0),
                ("AMBIENT WIND VELOCITY", 15.0),
                ("KOHLSMAN SETTING MB", 1013.0),
                ("AMBIENT TEMPERATURE", 26.0),
                ("LIGHT LANDING", 1.0),
                ("DESIGN SPEED VS0", 110.0),
            ],
        )
    }

    fn mit_optionalen(buf: &[u8], o: &OptionaleWerte) -> SimSnapshot {
        parse_mit_eingaben(
            buf,
            Simulator::Msfs2020,
            None,
            &std::collections::BTreeMap::new(),
            o,
            &[],
            &mut StandardAnschnallSperre::offen(),
        )
    }

    #[test]
    fn msfs2020_ohne_ex1_bleibt_der_hauptblock_unverschoben() {
        // MSFS 2020 lehnt EX1 ab: die optionale Definition liefert nichts.
        let mut o = OptionaleWerte::default();
        o.einlesen(OPT_FUEL_EX1, &[]);
        assert_eq!(o.0[OPT_FUEL_EX1], None);
        let buf = jbu1500_block();
        assert_eq!(buf.len(), blocklaenge(&[]));
        let snap = mit_optionalen(&buf, &o);
        assert_eq!(snap.wind_direction_deg, Some(20.0));
        assert_eq!(snap.wind_speed_kt, Some(15.0));
        assert_eq!(snap.qnh_hpa, Some(1013.0));
        assert_eq!(snap.outside_air_temp_c, Some(26.0));
        let kg = |lb: f32| lb * 0.453_592_37;
        // TOTAL WEIGHT war vorher konstant das Leergewicht.
        assert!((snap.total_weight_kg.unwrap() - kg(140_000.0)).abs() < 1.0);
        assert!((snap.empty_weight_kg.unwrap() - kg(106_757.0)).abs() < 1.0);
        // Kraftstoff ohne EX1 aus der Legacy-SimVar.
        assert!((snap.fuel_total_kg - kg(6_600.0)).abs() < 1.0);
        assert_eq!(snap.light_landing, Some(true));
    }

    #[test]
    fn ex1_aus_der_eigenen_definition_hat_vorrang() {
        let mut o = OptionaleWerte::default();
        o.einlesen(OPT_FUEL_EX1, &7_000.0f64.to_le_bytes());
        assert_eq!(o.0[OPT_FUEL_EX1], Some(7_000.0));
        let snap = mit_optionalen(&jbu1500_block(), &o);
        assert!((snap.fuel_total_kg - 7_000.0 * 0.453_592_37).abs() < 1.0);
    }

    /// Paketbuch wie `register_telemetry` es fuellt: Open ist Paket 1,
    /// das erste registrierte Feld Paket 2 usw. `ohne_kennung`: Felder,
    /// bei denen `GetLastSentPacketID` scheiterte.
    fn paketbuch(ausgelassen: &[usize], ohne_kennung: &[usize]) -> Paketbuch {
        let mut b = Paketbuch::default();
        let mut paket = 2u32;
        for idx in (0..TELEMETRY_FIELDS.len()).filter(|i| !ausgelassen.contains(i)) {
            b.registriert(idx, (!ohne_kennung.contains(&idx)).then_some(paket));
            paket += 1;
        }
        b
    }

    #[test]
    fn paketbuch_ordnet_zu_und_leitet_fehlende_kennungen_ab() {
        let tw = TELEMETRY_FIELDS
            .iter()
            .position(|f| f.name == "TOTAL WEIGHT")
            .unwrap();
        let b = paketbuch(&[], &[]);
        assert_eq!(b.feld(tw as u32 + 2), Some(tw));
        // Paket einer spaeteren Registrierung (Joels send_id 479) ist kein
        // Hauptfeld.
        assert_eq!(b.feld(9_999), None);
        // GetLastSentPacketID scheiterte fuer TOTAL WEIGHT: abgeleitet.
        let ohne = paketbuch(&[], &[tw]);
        assert_eq!(ohne.feld(tw as u32 + 2), Some(tw));
        // Mit ausgelassenem Feld davor verschieben sich die Kennungen.
        let mit_luecke = paketbuch(&[3], &[tw]);
        assert_eq!(mit_luecke.feld(tw as u32 + 1), Some(tw));
        // Ganz ohne Kennungen ist keine Zuordnung moeglich.
        let leer = paketbuch(&[], &(0..TELEMETRY_FIELDS.len()).collect::<Vec<_>>());
        assert_eq!(leer.feld(tw as u32 + 2), None);
    }

    #[test]
    fn abgelehntes_hauptfeld_fuehrt_nicht_zum_dauerausfall() {
        // Ein Sim lehnt DESIGN SPEED VS0 und TOTAL WEIGHT ab. Erste
        // Verbindung: jeder Block zu kurz → verworfen.
        let tx = TELEMETRY_FIELDS
            .iter()
            .position(|f| f.name == "DESIGN SPEED VS0")
            .unwrap();
        let tw = TELEMETRY_FIELDS
            .iter()
            .position(|f| f.name == "TOTAL WEIGHT")
            .unwrap();
        let mut voll = jbu1500_block();
        let ende = voll.len();
        voll.truncate(ende - 8); // DESIGN SPEED VS0 (letztes Feld)
        let start: usize = TELEMETRY_FIELDS[..tw].iter().map(|f| f.kind.size()).sum();
        voll.drain(start..start + 8);
        let kurz = voll;
        let mut w = Blockwaechter::default();
        assert!(matches!(
            w.pruefen(kurz.len(), blocklaenge(&[])),
            Blockpruefung::Verwerfen { .. }
        ));

        // Die Ausnahmen werden ueber das Paketbuch zugeordnet; die naechste
        // Verbindung registriert beide Felder nicht mehr.
        let b = paketbuch(&[], &[]);
        let mut ausgelassen: Vec<usize> = [tx, tw]
            .iter()
            .filter_map(|i| b.feld(*i as u32 + 2))
            .collect();
        ausgelassen.sort_unstable();
        assert_eq!(ausgelassen, {
            let mut v = vec![tx, tw];
            v.sort_unstable();
            v
        });

        // Zweite Verbindung: derselbe (kuerzere) Block wird gelesen.
        let mut w = Blockwaechter::default();
        assert_eq!(
            w.pruefen(kurz.len(), blocklaenge(&ausgelassen)),
            Blockpruefung::Lesen
        );
        let snap = parse_mit_eingaben(
            &kurz,
            Simulator::Msfs2020,
            None,
            &std::collections::BTreeMap::new(),
            &OptionaleWerte::default(),
            &ausgelassen,
            &mut StandardAnschnallSperre::offen(),
        );
        assert_eq!(snap.wind_direction_deg, Some(20.0));
        assert_eq!(snap.wind_speed_kt, Some(15.0));
        assert_eq!(snap.light_landing, Some(true));
        // Die ausgelassenen Felder bleiben leer statt falsch.
        assert_eq!(snap.total_weight_kg, None);
        assert_eq!(snap.design_vs0_kt, None);
    }

    #[test]
    fn synchron_abgelehntes_hauptfeld_wird_ausgelassen() {
        // AddToDataDefinition meldet fuer TOTAL WEIGHT sofort einen Fehler.
        // Frueher brach die Registrierung ab und jede Neuverbindung
        // scheiterte an derselben SimVar.
        let tw = TELEMETRY_FIELDS
            .iter()
            .position(|f| f.name == "TOTAL WEIGHT")
            .unwrap();
        let mut paket = 1u32;
        let r = hauptdefinition_registrieren(&[], |f| {
            if f.name == "TOTAL WEIGHT" {
                return Err(0x8000_4005u32 as i32);
            }
            paket += 1;
            Ok(Some(paket))
        });
        assert_eq!(r.ausgelassen, vec![tw]);
        assert_eq!(r.sofort_abgelehnt, vec![tw]);
        // Das Feld danach hat die naechste Kennung — ohne Luecke.
        assert_eq!(r.pakete.feld(tw as u32 + 2), Some(tw + 1));

        // Der Block, den der Sim dann liefert, wird gelesen, nicht verworfen.
        let start: usize = TELEMETRY_FIELDS[..tw].iter().map(|f| f.kind.size()).sum();
        let mut block = jbu1500_block();
        block.drain(start..start + 8);
        let mut w = Blockwaechter::default();
        assert_eq!(
            w.pruefen(block.len(), blocklaenge(&r.ausgelassen)),
            Blockpruefung::Lesen
        );
        let snap = parse_mit_eingaben(
            &block,
            Simulator::Msfs2020,
            None,
            &std::collections::BTreeMap::new(),
            &OptionaleWerte::default(),
            &r.ausgelassen,
            &mut StandardAnschnallSperre::offen(),
        );
        assert_eq!(snap.wind_direction_deg, Some(20.0));
        assert_eq!(snap.wind_speed_kt, Some(15.0));
        assert_eq!(snap.total_weight_kg, None);

        // Vorab ausgelassene Felder werden gar nicht erst angefragt.
        let mut angefragt = Vec::new();
        let r = hauptdefinition_registrieren(&[tw], |f| {
            angefragt.push(f.name);
            Ok(None)
        });
        assert!(!angefragt.contains(&"TOTAL WEIGHT"));
        assert_eq!(r.ausgelassen, vec![tw]);
        assert!(r.sofort_abgelehnt.is_empty());
    }

    #[test]
    fn tote_verbindung_bricht_die_registrierung_ab() {
        // Feldbefund 13.11.2026: MSFS beendet sich, jedes Feld scheitert.
        let mut aufrufe = 0;
        let r = hauptdefinition_registrieren(&[], |_| {
            aufrufe += 1;
            Err(0x8000_4005u32 as i32)
        });
        assert_eq!(aufrufe, crate::handle_frist::ABRISS_NACH_FEHLERN_IN_FOLGE as usize);
        assert_eq!(
            r.abriss,
            Some(Abriss {
                hr: 0x8000_4005u32 as i32,
                versucht: aufrufe
            })
        );
        // Keine Auslassung: nach dem Neuverbinden kommt jedes Feld wieder.
        assert!(r.ausgelassen.is_empty());
        assert!(r.sofort_abgelehnt.is_empty());
        assert!(r.sofort_hr.is_empty());
    }

    #[test]
    fn abriss_mitten_in_der_registrierung() {
        // Die Pipe stirbt ab dem zehnten Feld; die vorab ausgelassenen
        // bleiben, die drei gescheiterten werden NICHT ausgelassen.
        let mut aufrufe = 0;
        let r = hauptdefinition_registrieren(&[2], |_| {
            aufrufe += 1;
            if aufrufe >= 10 {
                Err(0x8000_4005u32 as i32)
            } else {
                Ok(Some(aufrufe))
            }
        });
        assert_eq!(aufrufe, 12);
        assert_eq!(r.abriss.map(|a| a.versucht), Some(12));
        assert_eq!(r.ausgelassen, vec![2]);
        assert!(r.sofort_abgelehnt.is_empty());
    }

    #[test]
    fn zwei_ablehnungen_in_folge_bleiben_auslassungen() {
        let a = TELEMETRY_FIELDS.iter().position(|f| f.name == "TOTAL WEIGHT").unwrap();
        // Ohne Vorab-Auslassung ist der n-te Aufruf das n-te Feld.
        let mut n = 0;
        let r = hauptdefinition_registrieren(&[], |_| {
            n += 1;
            if n - 1 == a || n - 1 == a + 1 {
                Err(0x8000_4005u32 as i32)
            } else {
                Ok(None)
            }
        });
        assert_eq!(r.abriss, None);
        assert_eq!(r.ausgelassen, vec![a, a + 1]);
        assert_eq!(r.sofort_abgelehnt, vec![a, a + 1]);
        assert_eq!(r.sofort_hr, vec![0x8000_4005u32 as i32; 2]);
    }

    #[test]
    fn verstreute_ablehnungen_bleiben_auslassungen() {
        // Drei Ablehnungen ueber die Registrierung verteilt sind keine
        // tote Verbindung: jeder Erfolg dazwischen setzt die Folge zurueck.
        let mut n = 0;
        let r = hauptdefinition_registrieren(&[], |_| {
            n += 1;
            if [5, 100, 300].contains(&(n - 1)) {
                Err(0x8000_4005u32 as i32)
            } else {
                Ok(None)
            }
        });
        assert_eq!(r.abriss, None);
        assert_eq!(r.ausgelassen, vec![5, 100, 300]);
        assert_eq!(r.sofort_abgelehnt, vec![5, 100, 300]);
    }

    #[test]
    fn vorab_ausgelassenes_feld_zaehlt_nicht_zur_folge() {
        // `a` ist vorab ausgelassen, a+1 und a+2 werden abgelehnt: nur zwei
        // versuchte Fehler in Folge, also kein Abriss.
        let a = 10;
        // Der k-te Aufruf ist Feld k, ab `a` eins weiter (a wird uebersprungen).
        let mut k = 0;
        let r = hauptdefinition_registrieren(&[a], |_| {
            let idx = if k < a { k } else { k + 1 };
            k += 1;
            if idx == a + 1 || idx == a + 2 {
                Err(0x8000_4005u32 as i32)
            } else {
                Ok(None)
            }
        });
        assert_eq!(r.abriss, None);
        assert_eq!(r.ausgelassen, vec![a, a + 1, a + 2]);
        assert_eq!(r.sofort_abgelehnt, vec![a + 1, a + 2]);
    }

    #[test]
    fn transponder_kommt_aus_der_optionalen_definition() {
        assert!(TELEMETRY_FIELDS
            .iter()
            .all(|f| f.name != "TRANSPONDER STATE:1"));
        let mut o = OptionaleWerte::default();
        o.einlesen(OPT_TRANSPONDER_STATE, &4.0f64.to_le_bytes());
        let snap = mit_optionalen(&jbu1500_block(), &o);
        let roh = snap.cockpit_rohwerte.expect("MSFS liefert Rohwerte");
        assert_eq!(roh.werte.get("TRANSPONDER STATE:1"), Some(&4.0));
        // MSFS 2020 lehnt ihn ab: nur er fehlt, der Rest stimmt.
        let snap = mit_optionalen(&jbu1500_block(), &OptionaleWerte::default());
        let roh = snap.cockpit_rohwerte.expect("MSFS liefert Rohwerte");
        assert_eq!(roh.werte.get("TRANSPONDER STATE:1"), None);
        assert_eq!(snap.wind_speed_kt, Some(15.0));
    }

    #[test]
    fn zu_kurzer_block_wird_verworfen_und_gezaehlt() {
        // Ein abgelehntes Datum der Hauptdefinition (hier TOTAL WEIGHT):
        // SimConnect laesst es weg, der Block ist 8 Byte zu kurz.
        let idx = TELEMETRY_FIELDS
            .iter()
            .position(|f| f.name == "TOTAL WEIGHT")
            .unwrap();
        let start: usize = TELEMETRY_FIELDS[..idx].iter().map(|f| f.kind.size()).sum();
        let mut kurz = jbu1500_block();
        kurz.drain(start..start + 8);

        let mut w = Blockwaechter::default();
        assert_eq!(
            w.pruefen(kurz.len(), blocklaenge(&[])),
            Blockpruefung::Verwerfen { erstmals: true }
        );
        assert_eq!(
            w.pruefen(kurz.len(), blocklaenge(&[])),
            Blockpruefung::Verwerfen { erstmals: false }
        );
        assert_eq!((w.verworfen_in_folge, w.verworfen_gesamt), (2, 2));
        // Ein vollstaendiger Block wird gelesen und beendet die Folge,
        // die Gesamtzahl bleibt.
        assert_eq!(
            w.pruefen(blocklaenge(&[]), blocklaenge(&[])),
            Blockpruefung::Lesen
        );
        assert_eq!((w.verworfen_in_folge, w.verworfen_gesamt), (0, 2));
        // Laenger ist unbedenklich (gelesen wird ab Byte 0).
        assert_eq!(
            w.pruefen(blocklaenge(&[]) + 4, blocklaenge(&[])),
            Blockpruefung::Lesen
        );
        // Anhaltend zu kurz: neu verbinden, nie parsen.
        let mut letzte = Blockpruefung::Lesen;
        for _ in 0..NEU_VERBINDEN_NACH_VERWORFENEN {
            letzte = w.pruefen(kurz.len(), blocklaenge(&[]));
            assert_ne!(letzte, Blockpruefung::Lesen);
        }
        assert_eq!(letzte, Blockpruefung::NeuVerbinden);
        // Gegenprobe: genau dieser Block haette geparst den Live-Befund
        // ergeben — Windrichtung = Windstaerke, Windstaerke = QNH.
        let verschoben = mit_optionalen(&kurz, &OptionaleWerte::default());
        assert_eq!(verschoben.wind_direction_deg, Some(15.0));
        assert_eq!(verschoben.wind_speed_kt, Some(1013.0));
    }

    fn runde2_schluessel(snap: &SimSnapshot) -> Vec<String> {
        snap.cockpit_rohwerte
            .as_ref()
            .expect("MSFS liefert immer Rohwerte")
            .werte
            .keys()
            .cloned()
            .collect()
    }

    const IFLY: (&str, &str) = ("iFly 737-MAX8 (178Seat)", "ATCCOM.AC_MODEL B737.0.text");
    const FSL: (&str, &str) = ("FSLabs A321-NEO LEAP DLH D-AIOA", "A21N");
    const MD11: (&str, &str) = ("TFDi Design MD-11", "MD11");
    const A350: (&str, &str) = ("A350-900 (No Cabin)", "A359");
    const A380: (&str, &str) = ("A380-800 RR Basic", "A380-800");
    const ASOBO: (&str, &str) = ("Asobo A320 Neo", "A20N");
    const FBW_A380X: (&str, &str) = ("FlyByWire A380X (A380-842) No Cabin", "A388");
    const HEADWIND: (&str, &str) = ("Headwind A330-900neo", "A339");
    const A32NX: (&str, &str) = ("FlyByWire A32NX", "A20N");
    const A220: (&str, &str) = ("Synaptic A220-300", "BCS3");

    // Sortiert wie die BTreeMap der Rohwerte.
    const STD_ROH: [&str; 5] = [
        "AUTO BRAKE SWITCH CB",
        "CABIN SEATBELTS ALERT SWITCH",
        "LIGHT LANDING ON:1",
        "LIGHT LANDING ON:2",
        "TRANSPONDER STATE:1",
    ];

    #[test]
    fn runde2_ifly_transponder_aus_dem_modusschalter() {
        for (roh, want) in [
            (0.0, Some("ALT-OFF")),
            (10.0, Some("XPNDR")),
            (20.0, Some("TA")),
            (30.0, Some("TA-RA")),
            (15.0, None),
            (40.0, None),
        ] {
            let snap = runde2(IFLY.0, IFLY.1, &[("L:VC_Transponder_Mode_SW_VAL", roh)]);
            assert_eq!(snap.aircraft_profile, AircraftProfile::IflyMax8);
            assert_eq!(snap.xpdr_mode_label.as_deref(), want, "roh={roh}");
        }
    }

    #[test]
    fn runde2_ifly_anschnallzeichen() {
        for (roh, want) in [
            (0.0, Some(0u8)),
            (10.0, Some(1)),
            (20.0, Some(2)),
            (5.0, None),
        ] {
            let snap = runde2(IFLY.0, IFLY.1, &[("L:VC_Fasten_Belts_SW_VAL", roh)]);
            assert_eq!(snap.seatbelts_sign, want, "roh={roh}");
        }
    }

    #[test]
    fn runde2_ifly_spoiler_armed_aus_dem_hebel() {
        // 35 = ARMED-Raste; 0 = DOWN; darueber ausgefahren.
        for (roh, want) in [(35.0, true), (0.0, false), (100.0, false), (224.0, false)] {
            let snap = runde2(IFLY.0, IFLY.1, &[("L:VC_Spoiler_Lever_VAL", roh)]);
            assert_eq!(snap.spoilers_armed, Some(want), "roh={roh}");
        }
        // Die Lampentest-LVar ist kein ARMED-Zustand mehr und nicht
        // registriert.
        assert!(!TELEMETRY_FIELDS
            .iter()
            .any(|f| f.name == "L:VC_FLTCTRL_LIGHT_SPEED_BRAKE_ARMED_VAL"));
    }

    #[test]
    fn runde2_ifly_rohwerte_ohne_ausgewertete_schalter() {
        let snap = runde2(
            IFLY.0,
            IFLY.1,
            &[
                ("L:VC_Transponder_Mode_SW_VAL", 30.0),
                ("L:VC_Fasten_Belts_SW_VAL", 20.0),
            ],
        );
        let mut want: Vec<String> = STD_ROH.map(String::from).to_vec();
        want.extend(["L:VC_Landing_Light_1_SW_VAL", "L:VC_Landing_Light_2_SW_VAL"].map(String::from));
        want.sort();
        assert_eq!(runde2_schluessel(&snap), want);
    }

    #[test]
    fn runde2_a350_anschnallzeichen_und_strobe_gespiegelt() {
        for (roh, want) in [(0.0, 2u8), (1.0, 1), (2.0, 0)] {
            let snap = runde2(
                A350.0,
                A350.1,
                &[
                    ("L:INI_SEATBELTS_SWITCH", roh),
                    ("L:INI_LIGHTS_STROBE", roh),
                ],
            );
            assert_eq!(snap.aircraft_profile, AircraftProfile::IniA350);
            assert_eq!(snap.seatbelts_sign, Some(want), "Belts roh={roh}");
            assert_eq!(snap.strobe_state, Some(want), "Strobe roh={roh}");
        }
        // light_strobe bleibt die Standard-SimVar.
        let snap = runde2(
            A350.0,
            A350.1,
            &[("L:INI_LIGHTS_STROBE", 2.0), ("LIGHT STROBE", 1.0)],
        );
        assert_eq!(snap.light_strobe, Some(true));
        assert_eq!(snap.strobe_state, Some(0));
        // Die A350 bedient CABIN SEATBELTS nicht — die SimVar ueberschreibt
        // den Overhead-Schalter nicht.
        let snap = runde2(
            A350.0,
            A350.1,
            &[
                ("L:INI_SEATBELTS_SWITCH", 2.0),
                ("CABIN SEATBELTS ALERT SWITCH", 1.0),
            ],
        );
        assert_eq!(snap.seatbelts_sign, Some(0));
    }

    #[test]
    fn runde2_a350_autobrake_armed_leuchte() {
        let snap = runde2(A350.0, A350.1, &[("L:INI_AUTOBRAKE_ARMED", 1.0)]);
        assert_eq!(snap.autobrake.as_deref(), Some("ARMED"));
        let snap = runde2(
            A350.0,
            A350.1,
            &[
                ("L:INI_AUTOBRAKE_ARMED", 0.0),
                ("L:INI_AUTOBRAKE_LEVEL", 3.0),
            ],
        );
        assert_eq!(
            snap.autobrake.as_deref(),
            Some("OFF"),
            "keine Stufe erfinden"
        );
    }

    #[test]
    fn runde2_a350_rohwerte() {
        let snap = runde2(
            A350.0,
            A350.1,
            &[
                ("L:INI_AUTOBRAKE_LEVEL", 3.0),
                ("L:INI_AUTOBRAKE_ENGAGED", 1.0),
                ("L:INI_AUTOBRAKE_DISCONNECTED", 1.0),
                ("L:INI_BTV_EXIT_SELECTED", 4.0),
            ],
        );
        let mut want: Vec<String> = STD_ROH.map(String::from).to_vec();
        want.extend(
            [
                "L:INI_AUTOBRAKE_DISCONNECTED",
                "L:INI_AUTOBRAKE_ENGAGED",
                "L:INI_AUTOBRAKE_LEVEL",
                "L:INI_BTV_EXIT_SELECTED",
                "L:INI_FCU_HDG_DASHED",
                "L:INI_LEVEL_OFF_LIGHT",
                "L:INI_LIGHTS_STROBE",
                "L:INI_LIGHTS_WING",
                "L:INI_NO_SMOKING_SWITCH",
                "L:INI_PITCH_MODE",
                "L:INI_ROLL_MODE",
                "L:INI_SEATBELTS_SWITCH",
            ]
            .map(String::from),
        );
        want.sort();
        assert_eq!(runde2_schluessel(&snap), want);
        let roh = snap.cockpit_rohwerte.unwrap();
        assert_eq!(roh.werte.get("L:INI_BTV_EXIT_SELECTED"), Some(&4.0));
    }

    #[test]
    fn runde2_a380_autobrake_nur_roh() {
        let snap = runde2(
            A380.0,
            A380.1,
            &[
                ("L:INI_AUTOBRAKE_ARMED", 1.0),
                ("L:INI_AUTOBRAKE_LEVEL", 2.0),
                ("L:INI_BTV_EXIT_SELECTED", 1.0),
                ("L:INI_LIGHTS_STROBE", 1.0),
            ],
        );
        assert_eq!(snap.aircraft_profile, AircraftProfile::IniA380);
        assert_eq!(snap.autobrake, None, "unbelegt → kein Label");
        assert_eq!(snap.strobe_state, Some(1), "Strobe AUTO");
        let roh = snap.cockpit_rohwerte.unwrap();
        assert_eq!(roh.werte.get("L:INI_AUTOBRAKE_ARMED"), Some(&1.0));
        assert_eq!(roh.werte.get("L:INI_AUTOBRAKE_LEVEL"), Some(&2.0));
        assert_eq!(roh.werte.get("L:INI_BTV_EXIT_SELECTED"), Some(&1.0));
        assert_eq!(roh.werte.get("L:INI_LIGHTS_STROBE"), Some(&1.0));
    }

    #[test]
    fn runde2_fsl_strobe_anschnallzeichen_und_apu() {
        for (roh, want) in [
            (0.0, Some(0u8)),
            (10.0, Some(1)),
            (20.0, Some(2)),
            (15.0, None),
        ] {
            let snap = runde2(
                FSL.0,
                FSL.1,
                &[
                    ("L:VC_OVHD_EXTLT_Strobe_Switch", roh),
                    ("L:VC_OVHD_SIGNS_SeatBelts_Switch", roh),
                ],
            );
            assert_eq!(snap.aircraft_profile, AircraftProfile::FsLabsA321);
            assert_eq!(snap.strobe_state, want, "Strobe roh={roh}");
            assert_eq!(snap.seatbelts_sign, want, "Belts roh={roh}");
        }
        // APU: die "ON"-Legende ersetzt die SimVar in beide Richtungen.
        let snap = runde2(FSL.0, FSL.1, &[("L:VC_OVHD_APU_Master_Button_BOT", 100.0)]);
        assert_eq!(snap.apu_switch, Some(true));
        let snap = runde2(
            FSL.0,
            FSL.1,
            &[
                ("L:VC_OVHD_APU_Master_Button_BOT", 30.0),
                ("APU SWITCH", 1.0),
            ],
        );
        assert_eq!(snap.apu_switch, Some(false));
        assert_eq!(runde2_schluessel(&snap), STD_ROH.map(String::from).to_vec());
    }

    #[test]
    fn md11_landelicht_schalter() {
        for seite in ["L:MD11_OVHD_LTS_LDG_L_SW", "L:MD11_OVHD_LTS_LDG_R_SW"] {
            for (roh, an) in [(0.0, false), (1.0, false), (2.0, true)] {
                assert_eq!(runde2(MD11.0, MD11.1, &[(seite, roh)]).light_landing, Some(an), "{seite} {roh}");
            }
        }
        assert_eq!(runde2(MD11.0, MD11.1, &[("LIGHT LANDING", 1.0)]).light_landing, Some(true));
    }

    #[test]
    fn runde2_md11_anschnallzeichen_und_spoiler_armed() {
        for (roh, want) in [
            (0.0, Some(0u8)),
            (1.0, Some(1)),
            (2.0, Some(2)),
            (1.5, None),
        ] {
            let snap = runde2(MD11.0, MD11.1, &[("L:MD11_OVHD_LTS_SEAT_BELTS_SW", roh)]);
            assert_eq!(snap.aircraft_profile, AircraftProfile::TfdiMd11);
            assert_eq!(snap.seatbelts_sign, want, "roh={roh}");
        }
        for (handle, rng, want) in [
            (1.0, 0.0, true),  // ARMED
            (1.0, 0.4, false), // Hebel gezogen, nicht in der Raste
            (2.0, 0.0, false), // ausgefahren
            (0.0, 0.0, false), // RET
        ] {
            let snap = runde2(
                MD11.0,
                MD11.1,
                &[("L:MD11_SPDBRK_HANDLE", handle), ("L:MD11_SPDBRK_RNG", rng)],
            );
            assert_eq!(snap.spoilers_armed, Some(want), "HANDLE={handle} RNG={rng}");
        }
        let snap = runde2(MD11.0, MD11.1, &[("L:MD11_OVHD_LTS_SEAT_BELTS_SW", 2.0)]);
        assert_eq!(runde2_schluessel(&snap), STD_ROH.map(String::from).to_vec());
    }

    #[test]
    fn runde2_standard_anschnallzeichen_nur_wo_bedient() {
        for (muster, name) in [
            (ASOBO, "Asobo"),
            (FBW_A380X, "FBW A380X"),
            (HEADWIND, "Headwind"),
        ] {
            let an = runde2(muster.0, muster.1, &[("CABIN SEATBELTS ALERT SWITCH", 1.0)]);
            assert_eq!(an.seatbelts_sign, Some(2), "{name} an");
            let aus = runde2(muster.0, muster.1, &[("CABIN SEATBELTS ALERT SWITCH", 0.0)]);
            assert_eq!(aus.seatbelts_sign, Some(0), "{name} aus");
        }
        // Der A32NX bedient die SimVar laut Paket nicht → weiter None.
        let snap = runde2(A32NX.0, A32NX.1, &[("CABIN SEATBELTS ALERT SWITCH", 1.0)]);
        assert_eq!(snap.seatbelts_sign, None);
        // Add-on-Wert gewinnt immer (iFly/MD-11: Schalter OFF, SimVar an).
        let snap = runde2(IFLY.0, IFLY.1, &[("CABIN SEATBELTS ALERT SWITCH", 1.0)]);
        assert_eq!(snap.seatbelts_sign, Some(0));
        let snap = runde2(MD11.0, MD11.1, &[("CABIN SEATBELTS ALERT SWITCH", 1.0)]);
        assert_eq!(snap.seatbelts_sign, Some(0));
    }

    #[test]
    fn runde2_standard_transponder_nur_wo_bedient() {
        for (roh, want) in [
            (0.0, "OFF"),
            (1.0, "STBY"),
            (2.0, "TEST"),
            (3.0, "ON"),
            (4.0, "ALT"),
            (5.0, "GND"),
        ] {
            let snap = runde2(ASOBO.0, ASOBO.1, &[("TRANSPONDER STATE:1", roh)]);
            assert_eq!(snap.aircraft_profile, AircraftProfile::Default);
            assert_eq!(snap.xpdr_mode_label.as_deref(), Some(want), "roh={roh}");
        }
        let snap = runde2(FBW_A380X.0, FBW_A380X.1, &[("TRANSPONDER STATE:1", 4.0)]);
        assert_eq!(snap.xpdr_mode_label.as_deref(), Some("ALT"));
        // A32NX: am 28.09.2026 gemessen, der Standard geht mit (ALT=4).
        let snap = runde2(A32NX.0, A32NX.1, &[("TRANSPONDER STATE:1", 4.0)]);
        assert_eq!(snap.xpdr_mode_label.as_deref(), Some("ALT"));
        // Headwind, A340, Phenom: aus den Fluegen belegt (22.12.2026).
        for m in [
            HEADWIND,
            ("iniBuilds A340-300", "A343"),
            ("FSReborn Phenom 300E Oberon Interior", "E55P"),
        ] {
            let snap = runde2(m.0, m.1, &[("TRANSPONDER STATE:1", 4.0)]);
            assert_eq!(snap.xpdr_mode_label.as_deref(), Some("ALT"), "{}", m.0);
        }
        // Add-on-Label gewinnt.
        let snap = runde2(
            IFLY.0,
            IFLY.1,
            &[
                ("TRANSPONDER STATE:1", 4.0),
                ("L:VC_Transponder_Mode_SW_VAL", 30.0),
            ],
        );
        assert_eq!(snap.xpdr_mode_label.as_deref(), Some("TA-RA"));
    }

    #[test]
    fn runde2_a220_apu_ersetzt_die_standard_simvar() {
        // `APU SWITCH` hing beim A220 im Audit fest (71 Fluege) — der
        // offizielle LVar entscheidet in beide Richtungen.
        for (roh, want) in [(0.0, false), (1.0, true), (2.0, true)] {
            let snap = runde2(
                A220.0,
                A220.1,
                &[("L:A22X APU Switch", roh), ("APU SWITCH", 1.0)],
            );
            assert_eq!(snap.aircraft_profile, AircraftProfile::SynapticA220);
            assert_eq!(snap.apu_switch, Some(want), "roh={roh}");
        }
    }

    /// Fehlen die beiden Standard-SimVars im Block (von SimConnect
    /// abgelehnt, Puffer endet davor), meldet der Rueckfall NICHTS — kein
    /// erfundenes "OFF".
    #[test]
    fn runde2_abgeschnittener_block_erfindet_kein_off() {
        let mut buf = runde2_puffer(ASOBO.0, ASOBO.1, &[]);
        // Schwanz: CABIN SEATBELTS, LIGHT LANDING ON:1/:2, DESIGN SPEED VS0,
        // TRANSPONDER STATE, dahinter 6 VATSIM-Funkfelder (+48).
        buf.truncate(buf.len() - 88);
        let snap = parse(&buf, Simulator::Msfs2024, None);
        assert_eq!(snap.aircraft_profile, AircraftProfile::Default);
        assert_eq!(snap.seatbelts_sign, None);
        assert_eq!(snap.xpdr_mode_label, None);
        assert_eq!(
            runde2_schluessel(&snap),
            vec!["AUTO BRAKE SWITCH CB".to_string()]
        );
    }

    /// Bordbuch: Sim-Uhrzeit aus den ZULU-Feldern; fehlender Block → None.
    #[test]
    fn sim_zeit_aus_den_zulu_feldern() {
        let z = sim_zeit_aus(2026.0, 269.0, 13.5 * 3600.0).expect("zeit");
        assert_eq!(z.to_rfc3339(), "2026-09-26T13:30:00+00:00");
        assert_eq!(sim_zeit_aus(0.0, 0.0, 0.0), None);
        assert_eq!(sim_zeit_aus(2026.0, 0.0, 10.0), None);
        let buf = runde2_puffer(
            ASOBO.0,
            ASOBO.1,
            &[
                ("ZULU YEAR", 2026.0),
                ("ZULU DAY OF YEAR", 1.0),
                ("ZULU TIME", 60.0),
            ],
        );
        let snap = parse(&buf, Simulator::Msfs2024, None);
        assert_eq!(
            snap.sim_zeit_utc.map(|z| z.to_rfc3339()).as_deref(),
            Some("2026-01-01T00:01:00+00:00")
        );
    }

    /// QS 26.09.2026: lehnt MSFS 2020 nur TRANSPONDER STATE ab (letztes
    /// Feld), bleiben die Landelichter richtig und der Transponder leer —
    /// kein Landelicht-Wert, der als Transponder gelesen wird.
    #[test]
    fn nur_transponder_abgelehnt_laesst_landelichter_stehen() {
        let buf = runde2_puffer(
            ASOBO.0,
            ASOBO.1,
            &[("LIGHT LANDING ON:1", 1.0), ("LIGHT LANDING ON:2", 0.0)],
        );
        // Seit 16.10.2026 steht der Transponder gar nicht mehr im
        // Hauptblock (`OPTIONALE_FELDER`) — fehlt er, bleibt er None.
        let t = Telemetry::from_block(&buf);
        assert_eq!(t.std_light_landing_on_1, Some(1.0));
        assert_eq!(t.std_light_landing_on_2, Some(0.0));
        assert_eq!(t.std_transponder_state, None);
    }

    // ================================================================
    // Runde 3 (26.09.2026): indizierte Landelichter, FSS E-Jets, FBW
    // A380X ueber ICAO/Pfad. Wieder durch die echte Kette Byte-Puffer →
    // `parse` → Snapshot.
    // ================================================================

    fn runde3(titel: &str, atc: &str, pfad: Option<&str>, werte: &[(&str, f64)]) -> SimSnapshot {
        parse_mit_eingaben(
            &runde2_puffer(titel, atc, werte),
            Simulator::Msfs2024,
            pfad,
            &std::collections::BTreeMap::new(),
            &optionale_aus(werte),
            &[],
            &mut StandardAnschnallSperre::offen(),
        )
    }

    const BARON: (&str, &str) = ("Black Square Baron BE58 D-GBSQ", "BE58");
    const FSS_E190: (&str, &str) = ("FSS Embraer E190 Air France HOP F-HBLA", "E190");
    const FSS_E175: (&str, &str) = ("FSS Embraer E175 American LW", "E175");
    const FBW_EK: (&str, &str) = ("FBW Emirates (circa 2008) A6-EDA", "A388");
    const PFAD_FBW_A380X: &str = r"C:\Community\flybywire-aircraft-a380-842\SimObjects\AirPlanes\FlyByWire_A380X\aircraft.cfg";
    const PFAD_FBW_A380_ALT: &str = r"C:\Community\flybywire-aircraft-a380-842\SimObjects\AirPlanes\FlyByWire_A380_842_LUFTHANSA-AIMK\aircraft.cfg";
    const PFAD_INI_A380: &str =
        r"C:\Community\inibuilds-a380\SimObjects\Airplanes\A380\aircraft.cfg";

    #[test]
    fn runde3_indizierte_landelichter_black_square() {
        // Black Square schaltet links `(1 K:LANDING_LIGHTS_SET)` und rechts
        // `(2 …)` — `LIGHT LANDING` ohne Index bleibt dabei aus.
        for (l1, l2, want) in [
            (1.0, 0.0, true),
            (0.0, 1.0, true),
            (1.0, 1.0, true),
            (0.0, 0.0, false),
        ] {
            let snap = runde3(
                BARON.0,
                BARON.1,
                None,
                &[
                    ("LIGHT LANDING", 0.0),
                    ("LIGHT LANDING ON:1", l1),
                    ("LIGHT LANDING ON:2", l2),
                ],
            );
            assert_eq!(snap.aircraft_profile, AircraftProfile::Default);
            assert_eq!(snap.light_landing, Some(want), "ON:1={l1} ON:2={l2}");
            let roh = snap.cockpit_rohwerte.unwrap();
            assert_eq!(roh.werte.get("LIGHT LANDING ON:1"), Some(&l1));
            assert_eq!(roh.werte.get("LIGHT LANDING ON:2"), Some(&l2));
        }
        // Die unindizierte SimVar zaehlt weiter allein.
        let snap = runde3(BARON.0, BARON.1, None, &[("LIGHT LANDING", 1.0)]);
        assert_eq!(snap.light_landing, Some(true));
    }

    #[test]
    fn runde3_landelichter_ohne_index_im_block_erfinden_nichts() {
        // Block endet vor den indizierten Werten (abgelehnt; dahinter nur
        // noch DESIGN SPEED VS0, TRANSPONDER STATE und die 6 Funkfelder,
        // zusammen +48): nur `LIGHT LANDING`
        // zaehlt, keine Rohwerte dafuer.
        let mut buf = runde2_puffer(BARON.0, BARON.1, &[("LIGHT LANDING", 1.0)]);
        buf.truncate(buf.len() - 80);
        let snap = parse(&buf, Simulator::Msfs2024, None);
        assert_eq!(snap.light_landing, Some(true));
        assert!(!runde2_schluessel(&snap)
            .iter()
            .any(|k| k.starts_with("LIGHT LANDING")));
        let mut buf = runde2_puffer(BARON.0, BARON.1, &[]);
        buf.truncate(buf.len() - 80);
        let snap = parse(&buf, Simulator::Msfs2024, None);
        assert_eq!(snap.light_landing, Some(false));
    }

    #[test]
    fn runde3_addon_landelicht_hat_vorrang_vor_den_indizierten() {
        // Fenix: Landelichter eingefahren, Standard-Kreis meldet an → der
        // Overhead-Schalter gewinnt.
        let snap = runde3(
            "FenixA320 Lufthansa D-AIUA",
            "A320",
            None,
            &[
                ("L:S_OH_EXT_LT_LANDING_L", 0.0),
                ("L:S_OH_EXT_LT_LANDING_R", 0.0),
                ("LIGHT LANDING ON:1", 1.0),
            ],
        );
        assert!(snap.aircraft_profile.is_fenix());
        assert_eq!(snap.light_landing, Some(false));
        // FSS genauso.
        let snap = runde3(FSS_E190.0, FSS_E190.1, None, &[("LIGHT LANDING ON:2", 1.0)]);
        assert_eq!(snap.light_landing, Some(false));
    }

    #[test]
    fn runde3_fss_ejet_aussenlicht() {
        for muster in [FSS_E190, FSS_E175] {
            let snap = runde3(muster.0, muster.1, None, &[]);
            assert_eq!(
                snap.aircraft_profile,
                AircraftProfile::FssEjet,
                "{}",
                muster.0
            );
        }
        // Standard-SimVars an, Schalter aus → aus.
        let snap = runde3(
            FSS_E190.0,
            FSS_E190.1,
            None,
            &[
                ("LIGHT BEACON", 1.0),
                ("LIGHT STROBE", 1.0),
                ("LIGHT NAV", 1.0),
                ("LIGHT LANDING", 1.0),
                ("LIGHT TAXI", 1.0),
            ],
        );
        assert_eq!(snap.light_beacon, Some(false));
        assert_eq!(snap.light_strobe, Some(false));
        assert_eq!(snap.light_nav, Some(false));
        assert_eq!(snap.light_landing, Some(false));
        assert_eq!(snap.light_taxi, Some(false));
        // Jeder Schalter einzeln (0 = Off, sonst On — auch Stellung 2).
        let snap = runde3(
            FSS_E190.0,
            FSS_E190.1,
            None,
            &[
                ("L:FSS_EXX_OVHD_EXLT_RED_BCN_SWITCH", 1.0),
                ("L:FSS_EXX_OVHD_EXLT_STROBE_SWITCH", 2.0),
                ("L:FSS_EXX_OVHD_EXLT_NAV_SWITCH", 1.0),
            ],
        );
        assert_eq!(snap.light_beacon, Some(true));
        assert_eq!(snap.light_strobe, Some(true));
        assert_eq!(snap.light_nav, Some(true));
        for name in [
            "L:FSS_EXX_OVHD_EXLT_LANDING_L_SWITCH",
            "L:FSS_EXX_OVHD_EXLT_LANDING_R_SWITCH",
            "L:FSS_EXX_OVHD_EXLT_LANDING_NOSE_SWITCH",
        ] {
            let snap = runde3(FSS_E175.0, FSS_E175.1, None, &[(name, 1.0)]);
            assert_eq!(snap.light_landing, Some(true), "{name}");
            assert_eq!(snap.light_taxi, Some(false), "{name}");
        }
        for name in [
            "L:FSS_EXX_OVHD_EXLT_TAXI_NOSE_SWITCH",
            "L:FSS_EXX_OVHD_EXLT_TAXI_SIDE_SWITCH",
        ] {
            let snap = runde3(FSS_E175.0, FSS_E175.1, None, &[(name, 1.0)]);
            assert_eq!(snap.light_taxi, Some(true), "{name}");
            assert_eq!(snap.light_landing, Some(false), "{name}");
        }
    }

    #[test]
    fn runde3_fss_ejet_systemschalter() {
        // Anschnallzeichen: 0 = Off, sonst On; die Standard-SimVar zaehlt nicht.
        for (roh, want) in [(0.0, 0u8), (1.0, 2), (2.0, 2)] {
            let snap = runde3(
                FSS_E190.0,
                FSS_E190.1,
                None,
                &[
                    ("L:FSS_EXX_OVHD_PSGR_FSTN_BELT_SWITCH", roh),
                    ("CABIN SEATBELTS ALERT SWITCH", 1.0 - roh.min(1.0)),
                ],
            );
            assert_eq!(snap.seatbelts_sign, Some(want), "Belts roh={roh}");
        }
        // APU 0=Off 1=On 2=Start ersetzt `APU SWITCH`.
        for (roh, simvar, want) in [(0.0, 1.0, false), (1.0, 0.0, true), (2.0, 0.0, true)] {
            let snap = runde3(
                FSS_E190.0,
                FSS_E190.1,
                None,
                &[("L:FSS_EXX_OVHD_APU_MASTER", roh), ("APU SWITCH", simvar)],
            );
            assert_eq!(snap.apu_switch, Some(want), "APU roh={roh}");
        }
        // Autobrake 0=RTO 1=OFF 2=LO 3=MED 4=HI, Unbekanntes roh.
        for (roh, want) in [
            (0.0, "RTO"),
            (1.0, "OFF"),
            (2.0, "LO"),
            (3.0, "MED"),
            (4.0, "HI"),
            (5.0, "#5"),
        ] {
            let snap = runde3(
                FSS_E175.0,
                FSS_E175.1,
                None,
                &[("L:FSS_EXX_AUTOBRAKE", roh)],
            );
            assert_eq!(snap.autobrake.as_deref(), Some(want), "Autobrake roh={roh}");
        }
        // Parkbremse: der Hebel entscheidet in beide Richtungen.
        for (hebel, simvar, want) in [(1.0, 0.0, true), (0.0, 1.0, false)] {
            let snap = runde3(
                FSS_E190.0,
                FSS_E190.1,
                None,
                &[
                    ("L:FSS_EXX_PARKBRAKE_BV_LEVER", hebel),
                    ("BRAKE PARKING POSITION", simvar),
                ],
            );
            assert_eq!(snap.parking_brake, want, "Hebel={hebel}");
        }
        // Spoiler ARMED: keine LVar → None, auch wenn die SimVar an ist.
        let snap = runde3(FSS_E190.0, FSS_E190.1, None, &[("SPOILERS ARMED", 1.0)]);
        assert_eq!(snap.spoilers_armed, None);
        // Transponder: Standard-Rueckfall erlaubt.
        let snap = runde3(
            FSS_E190.0,
            FSS_E190.1,
            None,
            &[("TRANSPONDER STATE:1", 4.0)],
        );
        assert_eq!(snap.xpdr_mode_label.as_deref(), Some("ALT"));
    }

    #[test]
    fn runde3_fss_ejet_autopilot_aus_fgp_lampen() {
        // Standard-SimVars aus (wie in der E195-Messung 19.10.2026), Lampe an → an.
        let snap = runde3(
            FSS_E190.0,
            FSS_E190.1,
            None,
            &[("L:FSS_EXX_FGC_LT_AP", 1.0)],
        );
        assert_eq!(snap.autopilot_master, Some(true));
        assert_eq!(snap.autopilot_heading, Some(false));
        for (name, feld) in [
            ("L:FSS_EXX_FGC_LT_HDG", 0),
            ("L:FSS_EXX_FGC_LT_Alt", 1),
            ("L:FSS_EXX_FGC_LT_NAV", 2),
            ("L:FSS_EXX_FGC_LT_APP", 3),
        ] {
            let snap = runde3(FSS_E175.0, FSS_E175.1, None, &[(name, 1.0)]);
            let modi = [
                snap.autopilot_heading,
                snap.autopilot_altitude,
                snap.autopilot_nav,
                snap.autopilot_approach,
            ];
            for (i, m) in modi.iter().enumerate() {
                assert_eq!(*m, Some(i == feld), "{name} → Modus {i}");
            }
            assert_eq!(snap.autopilot_master, Some(false), "{name}");
        }
        // Alles aus → aus; die Standard-SimVar zählt weiter per ODER.
        let snap = runde3(FSS_E190.0, FSS_E190.1, None, &[]);
        assert_eq!(snap.autopilot_master, Some(false));
        let snap = runde3(FSS_E190.0, FSS_E190.1, None, &[("AUTOPILOT MASTER", 1.0)]);
        assert_eq!(snap.autopilot_master, Some(true));
        // Die Lampen gehören nur dem E-Jet: ein anderes Muster ignoriert sie.
        let snap = runde3(BARON.0, BARON.1, None, &[("L:FSS_EXX_FGC_LT_AP", 1.0)]);
        assert_eq!(snap.autopilot_master, Some(false));
    }

    #[test]
    fn runde3_fbw_a380x_ohne_titelmarker_bekommt_die_a380_tabelle() {
        // Livery ohne Marker, nur ueber den Paketpfad erkannt (beide
        // belegten Pfadformen). 2 = LOW beim A380X, beim A32NX waere es MED.
        for pfad in [PFAD_FBW_A380X, PFAD_FBW_A380_ALT] {
            let snap = runde3(
                FBW_EK.0,
                FBW_EK.1,
                Some(pfad),
                &[
                    ("L:A32NX_AUTOBRAKES_ARMED_MODE", 2.0),
                    ("TRANSPONDER STATE:1", 4.0),
                    ("CABIN SEATBELTS ALERT SWITCH", 1.0),
                ],
            );
            assert_eq!(snap.aircraft_profile, AircraftProfile::FbwA32nx, "{pfad}");
            assert_eq!(snap.autobrake.as_deref(), Some("LOW"), "{pfad}");
            assert_eq!(snap.xpdr_mode_label.as_deref(), Some("ALT"), "{pfad}");
            assert_eq!(snap.seatbelts_sign, Some(2), "{pfad}");
        }
        // FBW-Marker im Titel, aber kein "a380": ICAO A388 genuegt.
        let snap = runde3(
            "FlyByWire Emirates A6-EDA",
            "A388",
            None,
            &[("L:A32NX_AUTOBRAKES_ARMED_MODE", 2.0)],
        );
        assert_eq!(snap.aircraft_profile, AircraftProfile::FbwA32nx);
        assert_eq!(snap.autobrake.as_deref(), Some("LOW"));
        // Rest-Pfad des A380X unter einem A32NX: bleibt A32NX-Tabelle.
        let snap = runde3(
            A32NX.0,
            A32NX.1,
            Some(PFAD_FBW_A380X),
            &[("L:A32NX_AUTOBRAKES_ARMED_MODE", 2.0)],
        );
        assert_eq!(snap.autobrake.as_deref(), Some("MED"));
        // iniBuilds-A380-Pfad ist kein FBW: der Marker-lose FBW-Titel wird
        // dort zur iniBuilds (Pfadregel), nie zur A380X-Tabelle.
        let snap = runde3(
            FBW_EK.0,
            FBW_EK.1,
            Some(PFAD_INI_A380),
            &[("L:A32NX_AUTOBRAKES_ARMED_MODE", 2.0)],
        );
        assert_eq!(snap.aircraft_profile, AircraftProfile::IniA380);
        assert_ne!(snap.autobrake.as_deref(), Some("LOW"));
    }

    // ---- MSFS-2024-Input-Events (B:), gemessen 26.09.2026 ----
    //
    // Durch die echte Kette: Datenblock wie vom Simulator + die Werte, die
    // der Adapter aus den Input-Event-Abos haelt (`parse_mit_eingaben`).

    fn mit_b(muster: (&str, &str), werte: &[(&str, f64)], b: &[(&str, f64)]) -> SimSnapshot {
        let eingaben = b.iter().map(|(n, v)| (n.to_string(), *v)).collect();
        parse_mit_eingaben(
            &runde2_puffer(muster.0, muster.1, werte),
            Simulator::Msfs2024,
            None,
            &eingaben,
            &optionale_aus(werte),
            &[],
            &mut StandardAnschnallSperre::offen(),
        )
    }

    const FA50: (&str, &str) = ("Contrail Falcon 50 - HB-IET", "FA50");

    /// Contrail FA50, Messung Michael K 28.09.2026.
    #[test]
    fn b_fa50_anschnall_tcas_apu_gemessen() {
        let snap = mit_b(FA50, &[], &[("OVHD_INT_LT_BELTS", 1.0)]);
        assert_eq!(snap.aircraft_profile, AircraftProfile::ContrailFa50);
        assert_eq!(snap.seatbelts_sign, Some(2));
        assert_eq!(
            mit_b(FA50, &[], &[("OVHD_INT_LT_BELTS", 0.0)]).seatbelts_sign,
            Some(0)
        );
        assert_eq!(
            mit_b(FA50, &[], &[]).seatbelts_sign,
            None,
            "ohne Event nichts erfinden"
        );

        let xpdr = |state: f64, knopf: f64| {
            mit_b(
                FA50,
                &[("TRANSPONDER STATE:1", state)],
                &[("PDSTL_KNOB_MODE_SELECTOR", knopf)],
            )
            .xpdr_mode_label
        };
        assert_eq!(xpdr(1.0, 0.0).as_deref(), Some("STBY"));
        assert_eq!(xpdr(4.0, 3.0).as_deref(), Some("ALT"));
        assert_eq!(xpdr(4.0, 2.0).as_deref(), Some("TA"));
        assert_eq!(xpdr(4.0, 1.0).as_deref(), Some("TA-RA"));

        assert!(
            mit_b(FA50, &[], &[("CP_COSIDE_SYS_APU_BUTTON_MASTER", 1.0)]).apu_switch == Some(true)
        );
        assert!(
            mit_b(FA50, &[], &[("CP_COSIDE_SYS_APU_BUTTON_MASTER", 0.0)]).apu_switch == Some(false)
        );
    }

    /// iniBuilds A380, Luftmessung Thomas 28.09.2026.
    #[test]
    fn a380_autopilot_aus_den_fcu_leds_gemessen() {
        let ap = |werte: &[(&str, f64)]| {
            let s = mit_b(A380, werte, &[]);
            assert_eq!(s.aircraft_profile, AircraftProfile::IniA380);
            (
                s.autopilot_master,
                s.autopilot_heading,
                s.autopilot_nav,
                s.autopilot_approach,
            )
        };
        let (t, f) = (Some(true), Some(false));
        // Reiseflug: AP1 an, NAV (HDG-Fenster gestrichelt).
        assert_eq!(
            ap(&[("L:INI_ap1_on", 1.0), ("L:INI_FCU_HDG_DASHED", 1.0)]),
            (t, f, t, f)
        );
        // HDG gewählt.
        assert_eq!(
            ap(&[("L:INI_ap1_on", 1.0), ("L:INI_FCU_HDG_DASHED", 0.0)]),
            (t, t, f, f)
        );
        // Nur AP2, APPR gedrückt: Anflug statt NAV.
        assert_eq!(
            ap(&[
                ("L:INI_ap2_on", 1.0),
                ("L:INI_FCU_HDG_DASHED", 1.0),
                ("L:INI_MCU_LAND_LIGHT", 1.0)
            ]),
            (t, f, f, t)
        );
        // AP aus: keine Modi aus dem gestrichelten Fenster.
        assert_eq!(ap(&[("L:INI_FCU_HDG_DASHED", 0.0)]), (f, f, f, f));
    }

    #[test]
    fn b_a380_strobe_gemessen_2_1_0_wird_0_1_2() {
        for (roh, want) in [(2.0, 0u8), (1.0, 1), (0.0, 2)] {
            let snap = mit_b(A380, &[], &[("AIRLINER_LIGHTS_EXT_STROBE", roh)]);
            assert_eq!(snap.aircraft_profile, AircraftProfile::IniA380);
            assert_eq!(snap.strobe_state, Some(want), "B roh={roh}");
        }
        // Ohne Event die LVar, aber keine 0 vor der ersten anderen Stellung.
        let snap = mit_b(A380, &[("L:INI_LIGHTS_STROBE", 0.0)], &[]);
        assert_eq!(snap.strobe_state, None);
    }

    #[test]
    fn b_anschnallzeichen_a380_a350_vorrang_vor_lvar() {
        for muster in [A380, A350] {
            for (roh, want) in [(0.0, 2u8), (1.0, 1), (2.0, 0)] {
                // LVar sagt das Gegenteil (0 = ON) — das Event gewinnt.
                let snap = mit_b(
                    muster,
                    &[("L:INI_SEATBELTS_SWITCH", 2.0 - roh)],
                    &[("AIRLINER_SIGNS_SEAT_BELTS", roh)],
                );
                assert_eq!(snap.seatbelts_sign, Some(want), "{} B roh={roh}", muster.0);
            }
            // Ohne Event: LVar als Rueckfall.
            let snap = mit_b(muster, &[("L:INI_SEATBELTS_SWITCH", 1.0)], &[]);
            assert_eq!(snap.seatbelts_sign, Some(1), "{} Rueckfall", muster.0);
        }
        // A350-Strobe: Event vor LVar.
        let snap = mit_b(
            A350,
            &[("L:INI_LIGHTS_STROBE", 0.0)],
            &[("AIRLINER_LIGHTS_EXT_STROBE", 2.0)],
        );
        assert_eq!(snap.strobe_state, Some(0));
    }

    #[test]
    fn b_a380_cabin_seatbelts_simvar_ist_keine_quelle() {
        // Gemessen: der A380 bedient `CABIN SEATBELTS ALERT SWITCH` nicht.
        let snap = mit_b(
            A380,
            &[
                ("L:INI_SEATBELTS_SWITCH", 2.0),
                ("CABIN SEATBELTS ALERT SWITCH", 1.0),
            ],
            &[],
        );
        assert_eq!(snap.seatbelts_sign, Some(0));
        let snap = mit_b(
            A380,
            &[("CABIN SEATBELTS ALERT SWITCH", 1.0)],
            &[("AIRLINER_SIGNS_SEAT_BELTS", 2.0)],
        );
        assert_eq!(snap.seatbelts_sign, Some(0));
    }

    #[test]
    fn b_a380_autobrake_knopf_und_rto() {
        for (roh, want) in [
            (0.0, "DISARM"),
            (1.0, "BTV"),
            (2.0, "LO"),
            (3.0, "L2"),
            (4.0, "L3"),
            (5.0, "HI"),
        ] {
            let snap = mit_b(A380, &[], &[("AIRLINER_MIP_LG_ABRK_KNOB", roh)]);
            assert_eq!(snap.autobrake.as_deref(), Some(want), "Knopf roh={roh}");
        }
        // RTO scharf (am Boden gemessen: Stufe 4, Taste 1, Knopf 0) → RTO.
        let snap = mit_b(
            A380,
            &[("L:INI_AUTOBRAKE_LEVEL", 4.0)],
            &[
                ("AIRLINER_MIP_LG_ABRK_KNOB", 0.0),
                ("AIRLINER_MIP_LG_ABRK_RTO", 1.0),
            ],
        );
        assert_eq!(snap.autobrake.as_deref(), Some("RTO"));
        // AIB 422 (28.09.2026): nach dem Start Stufe 0, Knopf DISARM, die
        // Taste haengt auf 1 → DISARM, nicht RTO.
        let snap = mit_b(
            A380,
            &[("L:INI_AUTOBRAKE_LEVEL", 0.0)],
            &[
                ("AIRLINER_MIP_LG_ABRK_KNOB", 0.0),
                ("AIRLINER_MIP_LG_ABRK_RTO", 1.0),
            ],
        );
        assert_eq!(snap.autobrake.as_deref(), Some("DISARM"));
        // Stufe aus der LVar, gemessen: 1 BTV, 5 LO, 6 L2, 7 L3, 8 HI.
        for (lv, knopf, want) in [
            (1.0, 1.0, "BTV"),
            (5.0, 2.0, "LO"),
            (6.0, 3.0, "L2"),
            (7.0, 4.0, "L3"),
            (8.0, 5.0, "HI"),
        ] {
            let snap = mit_b(
                A380,
                &[("L:INI_AUTOBRAKE_LEVEL", lv)],
                &[("AIRLINER_MIP_LG_ABRK_KNOB", knopf)],
            );
            assert_eq!(snap.autobrake.as_deref(), Some(want), "Stufe {lv}");
        }
        // UAE 424 (27.09.2026): RTO blieb den ganzen Flug auf 1, der Pilot
        // stellte im Anflug L2 (Knopf 3) — die Landestufe gilt.
        let snap = mit_b(
            A380,
            &[],
            &[
                ("AIRLINER_MIP_LG_ABRK_KNOB", 3.0),
                ("AIRLINER_MIP_LG_ABRK_RTO", 1.0),
            ],
        );
        assert_eq!(snap.autobrake.as_deref(), Some("L2"));
        let snap = mit_b(
            A380,
            &[],
            &[
                ("AIRLINER_MIP_LG_ABRK_KNOB", 3.0),
                ("AIRLINER_MIP_LG_ABRK_RTO", 0.0),
            ],
        );
        assert_eq!(snap.autobrake.as_deref(), Some("L2"));
        // Unbekannte Stellung / kein Event: nichts erfinden.
        let snap = mit_b(A380, &[], &[("AIRLINER_MIP_LG_ABRK_KNOB", 6.0)]);
        assert_eq!(snap.autobrake, None);
        let snap = mit_b(A380, &[("L:INI_AUTOBRAKE_ARMED", 1.0)], &[]);
        assert_eq!(snap.autobrake, None);
    }

    #[test]
    fn b_a350_ldg_auto_brk_vor_lvar() {
        let snap = mit_b(
            A350,
            &[("L:INI_AUTOBRAKE_ARMED", 0.0)],
            &[("AIRLINER_LDG_AUTO_BRK", 1.0)],
        );
        assert_eq!(snap.autobrake.as_deref(), Some("ARMED"));
        let snap = mit_b(
            A350,
            &[("L:INI_AUTOBRAKE_ARMED", 1.0)],
            &[("AIRLINER_LDG_AUTO_BRK", 0.0)],
        );
        assert_eq!(snap.autobrake.as_deref(), Some("OFF"));
        let snap = mit_b(A350, &[("L:INI_AUTOBRAKE_ARMED", 1.0)], &[]);
        assert_eq!(snap.autobrake.as_deref(), Some("ARMED"), "Rueckfall LVar");
    }

    #[test]
    fn b_a380_apu_vor_lvar() {
        let snap = mit_b(
            A380,
            &[("L:INI_APU_MASTER_SWITCH", 1.0), ("APU SWITCH", 1.0)],
            &[("AIRLINER_APU_MASTER_SWITCH", 0.0)],
        );
        assert_eq!(snap.apu_switch, Some(false));
        let snap = mit_b(
            A380,
            &[("L:INI_APU_MASTER_SWITCH", 0.0)],
            &[("AIRLINER_APU_MASTER_SWITCH", 1.0)],
        );
        assert_eq!(snap.apu_switch, Some(true));
        let snap = mit_b(A380, &[("L:INI_APU_MASTER_SWITCH", 1.0)], &[]);
        assert_eq!(snap.apu_switch, Some(true), "Rueckfall LVar");
    }

    #[test]
    fn b_a220_beacon_als_oder() {
        let beacon = |simvar: f64, b: f64| {
            mit_b(
                A220,
                &[("LIGHT BEACON", simvar)],
                &[("AIRLINER_OVH_LTS_BEACON", b)],
            )
            .light_beacon
        };
        assert_eq!(beacon(0.0, 1.0), Some(true));
        assert_eq!(beacon(1.0, 0.0), Some(true));
        assert_eq!(beacon(0.0, 0.0), Some(false));
    }

    #[test]
    fn b_transponder_state_fuer_a380_und_a220() {
        let xpdr = |muster: (&str, &str), roh: f64| {
            mit_b(muster, &[("TRANSPONDER STATE:1", roh)], &[]).xpdr_mode_label
        };
        // Gemessen A380: STBY=1, AUTO am Boden=5.
        assert_eq!(xpdr(A380, 1.0).as_deref(), Some("STBY"));
        assert_eq!(xpdr(A380, 5.0).as_deref(), Some("GND"));
        // Gemessen A220: STBY=1, ALT OFF=3, ALT ON/TA/TA-RA=4 — kein TA-Label.
        assert_eq!(xpdr(A220, 1.0).as_deref(), Some("STBY"));
        assert_eq!(xpdr(A220, 3.0).as_deref(), Some("ON"));
        assert_eq!(xpdr(A220, 4.0).as_deref(), Some("ALT"));
        assert_eq!(
            mit_b(A220, &[], &[]).aircraft_profile,
            AircraftProfile::SynapticA220
        );
    }

    /// FBW A32NX, gemessen 28.09.2026 mit „Flugzeug vermessen" (Pilot
    /// Thorben2406, „Airbus A320neo FlyByWire"): Parkbremse und APU nur ueber
    /// die Hebel-/Schalter-LVars, TCAS ueber den eigenen Schalter, Strobe
    /// OFF/AUTO/ON gespiegelt. Werte 1:1 aus der Messung.
    /// 17.10.2026: Parkbremse für die ganze FBW-Familie aus dem Hebel —
    /// A380X (Variable im Paket-Scan belegt) und Headwind A330neo, auch eine
    /// Lackierung ohne Marker mit ICAO A330, die nur am Ordner erkannt wird.
    /// Mit der Standard-SimVar meldeten beide in 30 Tagen nie „gesetzt"
    /// (Korpus: A380X 619/619 Stillstands-Takte am Boden „gelöst", Headwind
    /// 6 Flüge ebenso; iniBuilds A380 und Aerosoft A339 korrekt). Fehlt die
    /// LVar bei Headwind, bleibt es bei 0 — schlechter als bisher wird es nicht.
    #[test]
    fn fbw_familie_parkbremse_aus_dem_hebel() {
        let faelle: [(&str, &str, Option<&str>); 3] = [
            ("FlyByWire A380X (A380-842) No Cabin", "A388", None),
            (HEADWIND.0, HEADWIND.1, None),
            (
                "Airbus A330-900neo Condor",
                "A330",
                Some("SimObjects\\Airplanes\\Headwind_A330neo\\aircraft.CFG"),
            ),
        ];
        for (titel, atc, pfad) in faelle {
            let gesetzt = runde3(
                titel,
                atc,
                pfad,
                &[
                    ("L:A32NX_PARK_BRAKE_LEVER_POS", 1.0),
                    ("BRAKE PARKING POSITION", 0.0),
                ],
            );
            assert!(gesetzt.parking_brake, "{titel}: Hebel gesetzt");
            let geloest = runde3(
                titel,
                atc,
                pfad,
                &[
                    ("L:A32NX_PARK_BRAKE_LEVER_POS", 0.0),
                    ("BRAKE PARKING POSITION", 1.0),
                ],
            );
            assert!(!geloest.parking_brake, "{titel}: Hebel gelöst");
        }
    }

    #[test]
    fn fbw_a32nx_gemessen_parkbremse_apu_transponder_strobe() {
        // Parkbremse gesetzt/geloest — die Standard-SimVar sagt das Gegenteil
        // und wird ignoriert.
        let gesetzt = runde2(
            A32NX.0,
            A32NX.1,
            &[
                ("L:A32NX_PARK_BRAKE_LEVER_POS", 1.0),
                ("BRAKE PARKING POSITION", 0.0),
            ],
        );
        assert!(gesetzt.parking_brake);
        let geloest = runde2(
            A32NX.0,
            A32NX.1,
            &[
                ("L:A32NX_PARK_BRAKE_LEVER_POS", 0.0),
                ("BRAKE PARKING POSITION", 1.0),
            ],
        );
        assert!(!geloest.parking_brake);
        // APU
        let an = runde2(
            A32NX.0,
            A32NX.1,
            &[
                ("L:A32NX_OVHD_APU_MASTER_SW_PB_IS_ON", 1.0),
                ("APU SWITCH", 0.0),
            ],
        );
        assert_eq!(an.apu_switch, Some(true));
        let aus = runde2(
            A32NX.0,
            A32NX.1,
            &[
                ("L:A32NX_OVHD_APU_MASTER_SW_PB_IS_ON", 0.0),
                ("APU SWITCH", 1.0),
            ],
        );
        assert_eq!(aus.apu_switch, Some(false));
        // Transponder: STBY / ALT / AUTO / TA ONLY / TA-RA wie gemessen
        // (Standard 1/4/5/4/4, TCAS 0/0/0/1/2).
        for (zustand, tcas, want) in [
            (1.0, 0.0, "STBY"),
            (4.0, 0.0, "ALT"),
            (5.0, 0.0, "GND"),
            (4.0, 1.0, "TA"),
            (4.0, 2.0, "TA-RA"),
        ] {
            let snap = runde2(
                A32NX.0,
                A32NX.1,
                &[
                    ("TRANSPONDER STATE:1", zustand),
                    ("L:A32NX_SWITCH_TCAS_POSITION", tcas),
                ],
            );
            assert_eq!(
                snap.xpdr_mode_label.as_deref(),
                Some(want),
                "zustand={zustand} tcas={tcas}"
            );
        }
        // Strobe OFF/AUTO/ON → roh 2/1/0 → Snapshot 0/1/2.
        for (roh, want) in [(2.0, 0u8), (1.0, 1), (0.0, 2)] {
            let snap = runde2(A32NX.0, A32NX.1, &[("L:LIGHTING_STROBE_0", roh)]);
            assert_eq!(snap.strobe_state, Some(want), "strobe roh={roh}");
        }
        // A380X und Headwind lesen seit 17.10.2026 ebenfalls den Hebel, siehe
        // `fbw_familie_parkbremse_aus_dem_hebel`.
    }

    /// Gemessen 28.09.2026 („Flugzeug vermessen", iniBuilds A380 in MSFS
    /// 2024): nur `L:INI_SPOILERS_ARMED` geht mit dem Hebel, 0/1/0.
    #[test]
    fn b_a380_spoiler_armed_aus_der_lvar() {
        let snap = mit_b(A380, &[("L:INI_SPOILERS_ARMED", 1.0)], &[]);
        assert_eq!(snap.spoilers_armed, Some(true));
        let snap = mit_b(A380, &[("L:INI_SPOILERS_ARMED", 0.0)], &[]);
        assert_eq!(snap.spoilers_armed, Some(false));
        // Die A350 behaelt ihre LVar.
        let snap = mit_b(A350, &[("L:INI_SPOILERS_ARMED", 1.0)], &[]);
        assert_eq!(snap.spoilers_armed, Some(true));
    }

    #[test]
    fn b_rohwerte_nur_positivliste_mit_praefix() {
        let snap = mit_b(
            A380,
            &[],
            &[
                ("AIRLINER_LIGHTS_EXT_STROBE", 2.0),
                ("AIRLINER_MIP_LG_ABRK_KNOB", 5.0),
                ("AIRLINER_NICHT_GELISTET", 1.0),
            ],
        );
        let roh = snap.cockpit_rohwerte.unwrap();
        assert_eq!(roh.werte.get("B:AIRLINER_LIGHTS_EXT_STROBE"), Some(&2.0));
        assert_eq!(roh.werte.get("B:AIRLINER_MIP_LG_ABRK_KNOB"), Some(&5.0));
        assert!(!roh.werte.contains_key("B:AIRLINER_NICHT_GELISTET"));
        // Ohne Events keine B:-Schluessel.
        let snap = mit_b(A380, &[], &[]);
        assert!(!snap
            .cockpit_rohwerte
            .unwrap()
            .werte
            .keys()
            .any(|k| k.starts_with("B:")));
    }

    // ---- iniBuilds A330 (MSFS 2024), gemessen 26.09.2026 ----

    const A330: (&str, &str) = ("A330-300 (RR)", "");

    #[test]
    fn a330_strobe_gemessen_2_1_0_wird_0_1_2() {
        for (roh, want) in [(2.0, 0u8), (1.0, 1), (0.0, 2)] {
            let snap = runde2(A330.0, A330.1, &[("L:INI_STROBE_LIGHT_SWITCH", roh)]);
            assert_eq!(snap.aircraft_profile, AircraftProfile::IniA330);
            assert_eq!(snap.strobe_state, Some(want), "roh={roh}");
        }
        let snap = runde2(A330.0, A330.1, &[("L:INI_STROBE_LIGHT_SWITCH", 3.0)]);
        assert_eq!(snap.strobe_state, None);
    }

    #[test]
    fn a330_anschnallzeichen_zweistufig_andere_richtung() {
        // 0=OFF 1=ON — anders herum als A350/A380 (dort 0=ON).
        let belts =
            |roh: f64| runde2(A330.0, A330.1, &[("L:INI_SEATBELTS_SWITCH", roh)]).seatbelts_sign;
        assert_eq!(belts(0.0), Some(0));
        assert_eq!(belts(1.0), Some(2));
        assert_eq!(belts(2.0), None, "keine dritte Stellung");
        // Die A350 behaelt ihre Richtung.
        let snap = runde2(A350.0, A350.1, &[("L:INI_SEATBELTS_SWITCH", 0.0)]);
        assert_eq!(snap.seatbelts_sign, Some(2));
    }

    #[test]
    fn a330_transponder_und_tcas() {
        let xpdr = |stby: f64, tcas: f64| {
            runde2(
                A330.0,
                A330.1,
                &[
                    ("L:INI_TCAS_STBY_STATE", stby),
                    ("L:INI_tcas_mode_pedestal", tcas),
                ],
            )
            .xpdr_mode_label
        };
        assert_eq!(xpdr(0.0, 2.0).as_deref(), Some("STBY"));
        assert_eq!(xpdr(1.0, 0.0).as_deref(), Some("XPNDR"));
        assert_eq!(xpdr(2.0, 1.0).as_deref(), Some("TA"));
        assert_eq!(xpdr(2.0, 2.0).as_deref(), Some("TA-RA"));
        // A350: 2 = TA/RA, 3 = TA — die A330-Tabelle leakt nicht.
        let snap = runde2(A350.0, A350.1, &[("L:INI_tcas_mode_pedestal", 1.0)]);
        assert_eq!(snap.xpdr_mode_label, None);
        // A350, gemessen 28.09.2026 (Thorben): TCAS 0 heisst nur mit
        // Transponder-STBY „STBY“; bei ALT ohne TCAS ist der Transponder an.
        for (tcas, zustand, want) in [
            (0.0, 1.0, Some("STBY")),
            (0.0, 5.0, Some("ALT")),
            (3.0, 5.0, Some("TA")),
            (2.0, 5.0, Some("TA-RA")),
        ] {
            let snap = runde2(
                A350.0,
                A350.1,
                &[
                    ("L:INI_tcas_mode_pedestal", tcas),
                    ("TRANSPONDER STATE:1", zustand),
                ],
            );
            assert_eq!(
                snap.xpdr_mode_label.as_deref(),
                want,
                "tcas={tcas} zustand={zustand}"
            );
        }
        // Rueckfall Standard-SimVar, wenn die LVars nichts Belegtes liefern
        // (gemessen: STBY=1, AUTO am Boden=5, ON=4).
        for (roh, want) in [(1.0, "STBY"), (5.0, "GND"), (4.0, "ALT")] {
            let snap = runde2(
                A330.0,
                A330.1,
                &[("L:INI_TCAS_STBY_STATE", 7.0), ("TRANSPONDER STATE:1", roh)],
            );
            assert_eq!(snap.xpdr_mode_label.as_deref(), Some(want), "roh={roh}");
        }
    }

    #[test]
    fn a330_spoiler_apu_beacon_autobrake() {
        let snap = runde2(
            A330.0,
            A330.1,
            &[
                ("L:INI_SPOILERS_ARMED", 1.0),
                ("L:INI_APU_MASTER_SWITCH", 1.0),
                ("LIGHT BEACON", 1.0),
            ],
        );
        assert_eq!(snap.spoilers_armed, Some(true));
        assert_eq!(snap.apu_switch, Some(true));
        assert_eq!(snap.light_beacon, Some(true));
        assert_eq!(snap.autobrake, None, "Autobrake nicht lesbar");
        let snap = runde2(
            A330.0,
            A330.1,
            &[
                ("L:INI_SPOILERS_ARMED", 0.0),
                ("L:INI_APU_MASTER_SWITCH", 0.0),
                ("APU SWITCH", 1.0),
            ],
        );
        assert_eq!(snap.spoilers_armed, Some(false));
        assert_eq!(snap.apu_switch, Some(false), "LVar ersetzt die SimVar");
    }

    #[test]
    fn a330_erkennung_ueber_den_pfad_in_der_kette() {
        let pfad = "C:\\x\\StreamedPackages\\fs24-microsoft-aircraft-a330\\SimObjects\\Airplanes\\A330-200\\aircraft.cfg";
        let snap = parse(
            &runde2_puffer(
                "Airline A330 D-AXXX",
                "",
                &[("L:INI_STROBE_LIGHT_SWITCH", 2.0)],
            ),
            Simulator::Msfs2024,
            Some(pfad),
        );
        assert_eq!(snap.aircraft_profile, AircraftProfile::IniA330);
        assert_eq!(snap.strobe_state, Some(0));
        // Headwind A339 bleibt FBW, auch mit A330-Rest-Pfad.
        let snap = parse(
            &runde2_puffer("A330-941", "A339", &[]),
            Simulator::Msfs2024,
            Some(pfad),
        );
        assert_eq!(snap.aircraft_profile, AircraftProfile::FbwA32nx);
    }

    #[test]
    fn b_profile_ohne_input_events_unveraendert() {
        // Dieselben Events an Mustern, fuer die sie nicht gelten, aendern
        // nichts an der Deutung (nur die Rohwerte laufen mit).
        let alle: Vec<(&str, f64)> = crate::eingabe_events::POSITIVLISTE
            .iter()
            .map(|n| (*n, 1.0))
            .collect();
        for muster in [ASOBO, FSL, IFLY, MD11, A32NX, FBW_A380X] {
            let ohne = mit_b(muster, &[("LIGHT BEACON", 0.0)], &[]);
            let mit = mit_b(muster, &[("LIGHT BEACON", 0.0)], &alle);
            assert_eq!(mit.strobe_state, ohne.strobe_state, "{}", muster.0);
            assert_eq!(mit.seatbelts_sign, ohne.seatbelts_sign, "{}", muster.0);
            assert_eq!(mit.autobrake, ohne.autobrake, "{}", muster.0);
            assert_eq!(mit.apu_switch, ohne.apu_switch, "{}", muster.0);
            assert_eq!(mit.light_beacon, ohne.light_beacon, "{}", muster.0);
            assert_eq!(mit.xpdr_mode_label, ohne.xpdr_mode_label, "{}", muster.0);
            assert_eq!(mit.spoilers_armed, ohne.spoilers_armed, "{}", muster.0);
        }
        // `parse` ohne Events ist `parse_mit_eingaben` mit leerer Liste.
        let buf = runde2_puffer(A350.0, A350.1, &[("L:INI_SEATBELTS_SWITCH", 1.0)]);
        let a = parse(&buf, Simulator::Msfs2024, None);
        let b = parse_mit_eingaben(
            &buf,
            Simulator::Msfs2024,
            None,
            &std::collections::BTreeMap::new(),
            &OptionaleWerte::default(),
            &[],
            &mut StandardAnschnallSperre::offen(),
        );
        assert_eq!(a.seatbelts_sign, b.seatbelts_sign);
        assert_eq!(a.cockpit_rohwerte, b.cockpit_rohwerte);
    }

    /// Pflichtenheft P-16.01: je Regel aus Anhang C (Bereiche „Sim-Anbindung
    /// MSFS" und „Profile je Add-on") ein Test, benannt nach der Regelnummer.
    /// Alle laufen durch die echte Kette Datenblock → `parse_mit_eingaben`
    /// (Feldnamen aus `TELEMETRY_FIELDS`, ein Tippfehler im Namen bricht den
    /// Puffer-Bau) oder pruefen die Tabelle selbst, wo die Regel strukturell ist.
    mod anhang_c {
        use super::*;

        const FENIX: (&str, &str) = ("FenixA320 CFM WF", "A320");
        const A346: (&str, &str) = ("Aerosoft A346 Pro", "A346");
        const PHENOM: (&str, &str) = ("FSReborn Phenom 300E Oberon Interior", "E55P");
        const A340: (&str, &str) = ("iniBuilds A340-300", "A343");
        const PMDG737: (&str, &str) = ("737-800 PAX BW SC", "B738");
        const PMDG777: (&str, &str) = ("777-300ER", "B77W");

        fn s(m: (&str, &str), w: &[(&str, f64)]) -> SimSnapshot {
            runde2(m.0, m.1, w)
        }

        fn feld_index(name: &str) -> usize {
            TELEMETRY_FIELDS
                .iter()
                .position(|f| f.name == name)
                .unwrap_or_else(|| panic!("{name} fehlt in TELEMETRY_FIELDS"))
        }

        fn hat_feld(name: &str) -> bool {
            TELEMETRY_FIELDS.iter().any(|f| f.name == name)
        }

        // ---------------- Sim-Anbindung MSFS ----------------

        #[test]
        fn s4_003_angezeigte_und_druckhoehe_neben_geometrischer() {
            let snap = s(
                ASOBO,
                &[
                    ("PLANE ALTITUDE", 5_000.0),
                    ("INDICATED ALTITUDE", 5_120.0),
                    ("PRESSURE ALTITUDE", 4_880.0),
                ],
            );
            assert_eq!(snap.altitude_msl_ft, 5_000.0);
            assert_eq!(snap.altitude_indicated_ft, Some(5_120.0));
            assert_eq!(snap.altitude_pressure_ft, Some(4_880.0));
            // Nicht geliefert (0) heisst nicht gemessen, nicht 0 ft.
            let leer = s(ASOBO, &[("PLANE ALTITUDE", 5_000.0)]);
            assert_eq!(leer.altitude_indicated_ft, None);
            assert_eq!(leer.altitude_pressure_ft, None);
        }

        #[test]
        fn s4_005_fahrwerk_klappen_spoiler_in_percent_over_100() {
            for name in ["GEAR POSITION", "FLAPS HANDLE PERCENT", "SPOILERS HANDLE POSITION"] {
                assert_eq!(
                    TELEMETRY_FIELDS[feld_index(name)].unit,
                    "percent over 100",
                    "{name}"
                );
            }
            let snap = s(ASOBO, &[("GEAR POSITION", 1.0), ("FLAPS HANDLE PERCENT", 0.5)]);
            assert_eq!(snap.gear_position, 1.0);
            assert_eq!(snap.flaps_position, 0.5);
        }

        #[test]
        fn s4_006_n1_ist_letzte_stufe_hinter_combustion_und_ex1() {
            // Combustion meldet eins, N1 laeuft auf zwei: Combustion gewinnt.
            let snap = s(
                ASOBO,
                &[
                    ("GENERAL ENG COMBUSTION:1", 1.0),
                    ("TURB ENG N1:1", 22.0),
                    ("TURB ENG N1:2", 22.0),
                ],
            );
            assert_eq!(snap.engines_running, 1);
            // Nur EX1 auf Triebwerk 2: zaehlt, N1 bleibt ungenutzt.
            let snap = s(
                ASOBO,
                &[("GENERAL ENG COMBUSTION EX1:2", 1.0), ("TURB ENG N1:1", 22.0)],
            );
            assert_eq!(snap.engines_running, 1);
            // Weder noch: N1 ueber Leerlauf zaehlt, ohne Profil-Gate.
            for m in [ASOBO, BARON] {
                let snap = s(m, &[("TURB ENG N1:1", 22.0), ("TURB ENG N1:2", 23.0)]);
                assert_eq!(snap.engines_running, 2);
            }
        }

        #[test]
        fn s4_007_n1_kommt_in_prozent_0_bis_100() {
            for i in 1..=4 {
                let name = format!("TURB ENG N1:{i}");
                assert_eq!(TELEMETRY_FIELDS[feld_index(&name)].unit, "Percent");
            }
            // 22 % Leerlauf laeuft, ein Wert wie 0,22 (Anteil) nicht.
            assert_eq!(s(ASOBO, &[("TURB ENG N1:1", 22.0)]).engines_running, 1);
            assert_eq!(s(ASOBO, &[("TURB ENG N1:1", 0.22)]).engines_running, 0);
        }

        #[test]
        fn s4_010_pushback_state_enum_0_bis_3() {
            for roh in [0.0, 1.0, 2.0, 3.0] {
                let snap = s(ASOBO, &[("PUSHBACK STATE", roh)]);
                assert_eq!(snap.pushback_state, Some(roh as u8));
            }
            assert_eq!(s(ASOBO, &[("PUSHBACK STATE", 4.0)]).pushback_state, None);
            assert_eq!(s(ASOBO, &[("PUSHBACK STATE", -1.0)]).pushback_state, None);
        }

        #[test]
        fn s4_049_cockpit_belegungen_nur_im_profil() {
            // Ein Muster ohne Profil mit allen neuen Profil-LVars gesetzt:
            // keine davon darf in den Snapshot durchschlagen.
            let snap = s(
                BARON,
                &[
                    ("L:S_OH_SIGNS", 1.0),
                    ("L:INI_SEATBELTS_SWITCH", 0.0),
                    ("L:S_XPDR_OPERATION", 2.0),
                    ("L:S_XPDR_MODE", 2.0),
                    ("L:md11_ped_xpndr_mode_kb", 3.0),
                    ("L:INI_SPOILERS_ARMED", 1.0),
                    ("L:switch_343_73X", 1.0),
                    ("L:S_OH_ELEC_APU_MASTER", 1.0),
                    ("L:INI_APU_MASTER_SWITCH", 1.0),
                    ("L:FSS_EXX_OVHD_APU_MASTER", 1.0),
                ],
            );
            assert_eq!(snap.aircraft_profile, AircraftProfile::Default);
            // Es gelten die Standard-SimVars (hier 0), nicht die LVars.
            assert_eq!(snap.seatbelts_sign, Some(0));
            assert_eq!(snap.xpdr_mode_label.as_deref(), Some("OFF"));
            assert_eq!(snap.spoilers_armed, Some(false));
            assert_eq!(snap.apu_switch, Some(false));
        }

        #[test]
        fn s4_070_riskante_standard_simvars_hinter_allen_lvars() {
            let letzte_lvar = TELEMETRY_FIELDS
                .iter()
                .rposition(|f| f.name.starts_with("L:"))
                .unwrap();
            for name in [
                "SEMIBODY LOADFACTOR Y",
                "AUTO BRAKE SWITCH CB",
                "CABIN SEATBELTS ALERT SWITCH",
                "LIGHT LANDING ON:1",
                "LIGHT LANDING ON:2",
                "DESIGN SPEED VS0",
            ] {
                assert!(feld_index(name) > letzte_lvar, "{name} steht vor einer LVar");
            }
            // TRANSPONDER STATE:1 steht gar nicht im Hauptblock (eigene Definition).
            assert!(!hat_feld("TRANSPONDER STATE:1"));
        }

        #[test]
        fn s4_074_optionale_werte_nur_endlich() {
            let mut o = OptionaleWerte::default();
            o.einlesen(OPT_FUEL_EX1, &f64::NAN.to_le_bytes());
            assert_eq!(o.0[OPT_FUEL_EX1], None);
            o.einlesen(OPT_FUEL_EX1, &f64::INFINITY.to_le_bytes());
            assert_eq!(o.0[OPT_FUEL_EX1], None);
            o.einlesen(OPT_FUEL_EX1, &1_234.5_f64.to_le_bytes());
            assert_eq!(o.0[OPT_FUEL_EX1], Some(1_234.5));
            // Zu kurz gelieferte Bytes ergeben ebenfalls nichts.
            o.einlesen(OPT_TRANSPONDER_STATE, &[1, 2, 3]);
            assert_eq!(o.0[OPT_TRANSPONDER_STATE], None);
        }

        #[test]
        fn s4_076_ableitung_scheitert_wenn_das_ziel_eine_eigene_kennung_hat() {
            let mut b = Paketbuch::default();
            b.registriert(0, Some(10));
            b.registriert(1, Some(20));
            b.registriert(2, None);
            // Direkt bekannt.
            assert_eq!(b.feld(20), Some(1));
            // Abgeleitet vom Nachbarn: Kennung 12 = zwei Plaetze nach 10.
            assert_eq!(b.feld(12), Some(2));
            // Kennung 11 zeigt auf Feld 1, das eine EIGENE andere Kennung
            // (20) hat — die Ableitung passt nicht.
            assert_eq!(b.feld(11), None);
        }

        #[test]
        fn s4_080_tabellenende_ohne_wert_bleibt_none() {
            let werte = [
                ("SEMIBODY LOADFACTOR Y", 1.3),
                ("CABIN SEATBELTS ALERT SWITCH", 1.0),
                ("LIGHT LANDING ON:1", 1.0),
                ("DESIGN SPEED VS0", 110.0),
                ("LIGHT LANDING", 0.0),
            ];
            let voll = runde2_puffer(ASOBO.0, ASOBO.1, &werte);
            let ende = TELEMETRY_FIELDS[..feld_index("SEMIBODY LOADFACTOR Y")]
                .iter()
                .map(|f| f.kind.size())
                .sum::<usize>();
            let parse_ab = |buf: &[u8]| {
                parse_mit_eingaben(
                    buf,
                    Simulator::Msfs2024,
                    None,
                    &std::collections::BTreeMap::new(),
                    &OptionaleWerte::default(),
                    &[],
                    &mut StandardAnschnallSperre::offen(),
                )
            };
            let ganz = parse_ab(&voll);
            assert!((ganz.g_semibody.unwrap() - 1.3).abs() < 1e-6);
            assert_eq!(ganz.design_vs0_kt, Some(110.0));
            assert_eq!(ganz.light_landing, Some(true));
            // Block endet vor dem Tabellenende: nichts erfinden.
            let kurz = parse_ab(&voll[..ende]);
            assert_eq!(kurz.g_semibody, None, "keine erfundene 0 g");
            assert_eq!(kurz.design_vs0_kt, None);
            assert_eq!(kurz.seatbelts_sign, None, "kein erfundenes OFF");
            assert_eq!(kurz.light_landing, Some(false), "nur LIGHT LANDING zaehlt");
            let zwei = runde2_puffer(ASOBO.0, ASOBO.1, &[("LIGHT LANDING ON:2", 1.0)]);
            assert_eq!(parse_ab(&zwei).light_landing, Some(true));
            assert_eq!(parse_ab(&zwei[..ende]).light_landing, Some(false));
            // Optionaler Transponder-State ohne Wert: kein erfundenes OFF.
            assert_eq!(parse_ab(&voll).xpdr_mode_label, None);
        }

        #[test]
        fn s4_081_transponder_state_enum() {
            for (roh, want) in [
                (0.0, "OFF"),
                (1.0, "STBY"),
                (2.0, "TEST"),
                (3.0, "ON"),
                (4.0, "ALT"),
                (5.0, "GND"),
            ] {
                let snap = s(ASOBO, &[("TRANSPONDER STATE:1", roh)]);
                assert_eq!(snap.xpdr_mode_label.as_deref(), Some(want), "roh={roh}");
            }
            assert_eq!(s(ASOBO, &[("TRANSPONDER STATE:1", 6.0)]).xpdr_mode_label, None);
        }

        #[test]
        fn s4_082_input_events_nur_im_profilzweig_gedeutet() {
            let b = [("AIRLINER_LIGHTS_EXT_STROBE", 0.0)];
            // A350: Event gedeutet (0=ON → 2) und vor der LVar (2=OFF).
            let snap = mit_b(A350, &[("L:INI_LIGHTS_STROBE", 2.0)], &b);
            assert_eq!(snap.strobe_state, Some(2));
            // Muster ohne diesen Zweig: dasselbe Event bleibt ungedeutet.
            assert_eq!(mit_b(ASOBO, &[], &b).strobe_state, None);
            // Ohne Event (MSFS 2020) gilt bei der A350 die LVar.
            assert_eq!(mit_b(A350, &[("L:INI_LIGHTS_STROBE", 2.0)], &[]).strobe_state, Some(0));
            let apu = [("AIRLINER_APU_MASTER_SWITCH", 1.0)];
            assert_eq!(mit_b(A380, &[], &apu).apu_switch, Some(true));
            assert_eq!(mit_b(A350, &[], &apu).apu_switch, Some(false), "Event nur im A380-Zweig");
        }

        #[test]
        fn s4_099_unbekannte_modus_lvar_roh_als_raute() {
            let snap = s(A340, &[("L:INI_ROLL_MODE", 7.0)]);
            assert_eq!(snap.fma_lateral_mode.as_deref(), Some("#7"));
            assert_eq!(s(A340, &[("L:INI_ROLL_MODE", 0.0)]).fma_lateral_mode, None);
        }

        #[test]
        fn s4_190_msfs_pitch_wird_gedreht() {
            let snap = s(ASOBO, &[("PLANE PITCH DEGREES", -11.2)]);
            assert!((snap.pitch_deg - 11.2).abs() < 1e-4, "Nase hoch = positiv");
            let snap = s(ASOBO, &[("PLANE PITCH DEGREES", 3.0)]);
            assert!((snap.pitch_deg + 3.0).abs() < 1e-4);
        }

        #[test]
        fn s4_193_semibody_und_ereignisfelder_nicht_aus_dem_tick() {
            let snap = s(ASOBO, &[("SEMIBODY LOADFACTOR Y", 1.4), ("G FORCE", 1.1)]);
            assert!((snap.g_semibody.unwrap() - 1.4).abs() < 1e-6);
            assert!((snap.g_force - 1.1).abs() < 1e-6);
            // Pause, Absturz und Bildrate kommen aus Ereignissen im Adapter.
            assert!(!snap.paused);
            assert!(!snap.crashed);
            assert_eq!(snap.crash_source, None);
            assert_eq!(snap.sim_bildrate_hz, None);
        }

        #[test]
        fn s4_202_fahrwerkstyp_simvars_nicht_verdrahtet() {
            for name in [
                "IS GEAR SKIDS",
                "IS GEAR FLOATS",
                "IS GEAR WHEELS",
                "CONTACT POINT IS ON GROUND",
                "GEAR WATER DEPTH",
                "WATER RUDDER HANDLE POSITION",
            ] {
                assert!(!hat_feld(name), "{name} ist ohne In-Sim-Pruefung verdrahtet");
            }
            let snap = s(ASOBO, &[("SIM ON GROUND", 1.0)]);
            assert_eq!(snap.gear_is_skid, None);
            assert_eq!(snap.gear_is_floats, None);
            assert_eq!(snap.gear_is_wheels, None);
            assert_eq!(snap.contact_point_on_ground, None);
            assert_eq!(snap.gear_water_depth_m, None);
            assert_eq!(snap.water_rudder_present, None);
        }

        #[test]
        fn s4_203_streamer_und_pmdg_felder_bleiben_leer() {
            for m in [ASOBO, IFLY, A220, FENIX] {
                let snap = s(
                    m,
                    &[
                        ("L:A22X Aural Glideslope", 0.0),
                        ("L:VC_WARNING_LIGHT_CABIN_ALTITUDE_L_LIGHT_VAL", 1.0),
                    ],
                );
                assert_eq!(snap.shadow_phase, None);
                assert_eq!(snap.shadow_segment, None);
                assert_eq!(snap.fuel_per_tank_kg, None);
                assert_eq!(snap.stab_out_of_trim, None);
                assert_eq!(snap.minimums_baro_ft, None);
            }
            // Kabinenhoehe nativ nur beim iFly.
            let lampe = [("L:VC_WARNING_LIGHT_CABIN_ALTITUDE_L_LIGHT_VAL", 1.0)];
            assert_eq!(s(IFLY, &lampe).cabin_altitude_warning, Some(true));
            assert_eq!(s(FENIX, &lampe).cabin_altitude_warning, None);
        }


        #[test]
        #[should_panic(expected = "ist nicht in TELEMETRY_FIELDS registriert")]
        fn s5_102_tests_laufen_durch_die_echte_kette_unbekannter_name_scheitert() {
            // Ein Tippfehler im Feldnamen darf keinen gruenen Test erzeugen.
            let _ = s(ASOBO, &[("L:A22X Spoiler Lever", 1.0)]);
        }

        #[test]
        fn s5_102_optionale_felder_sind_im_puffer_erlaubt() {
            let snap = s(ASOBO, &[("TRANSPONDER STATE:1", 4.0)]);
            assert_eq!(snap.xpdr_mode_label.as_deref(), Some("ALT"));
        }
        // ---------------- Profile je Add-on ----------------

        #[test]
        fn s4_011_fbw_lvars_nur_beim_fbw_profil() {
            let w = [
                ("L:A32NX_TOTAL_FUEL_QUANTITY", 5_000.0),
                ("FUEL TOTAL QUANTITY WEIGHT", 2_000.0),
                ("L:A32NX_TRANSPONDER_CODE", 2_523.0),
                ("L:A32NX_AUTOPILOT_ACTIVE", 1.0),
            ];
            let fbw = s(A32NX, &w);
            assert_eq!(fbw.fuel_total_kg, 5_000.0, "LVar ist schon kg");
            assert_eq!(fbw.transponder_code, Some(2_523));
            assert_eq!(fbw.autopilot_master, Some(true));
            let asobo = s(ASOBO, &w);
            assert!((asobo.fuel_total_kg - 907.18).abs() < 0.1, "Standard in lb");
            assert_eq!(asobo.transponder_code, None);
            assert_eq!(asobo.autopilot_master, Some(false));
        }

        #[test]
        fn s4_012_fenix_fcu_tasten_sind_kein_zustand_bleiben_aber_im_layout() {
            for name in ["L:S_FCU_AP1", "L:S_FCU_AP2", "L:S_FCU_APPR", "L:S_FCU_ATHR"] {
                assert!(hat_feld(name), "{name} muss im Layout bleiben");
            }
            let tasten = s(
                FENIX,
                &[
                    ("L:S_FCU_AP1", 1.0),
                    ("L:S_FCU_AP2", 1.0),
                    ("L:S_FCU_APPR", 1.0),
                    ("L:S_FCU_ATHR", 1.0),
                ],
            );
            assert_eq!(tasten.autopilot_master, Some(false));
            assert_eq!(tasten.autopilot_approach, Some(false));
            assert_eq!(tasten.autothrottle_on, Some(false));
            let lampen = s(
                FENIX,
                &[("L:I_FCU_AP1", 1.0), ("L:I_FCU_APPR", 1.0), ("L:I_FCU_ATHR", 1.0)],
            );
            assert_eq!(lampen.autopilot_master, Some(true));
            assert_eq!(lampen.autopilot_approach, Some(true));
            assert_eq!(lampen.autothrottle_on, Some(true));
        }

        #[test]
        fn s4_014_fenix_landelicht_aus_l_und_r_nicht_both() {
            let both = s(
                FENIX,
                &[
                    ("L:S_OH_EXT_LT_LANDING_BOTH", 2.0),
                    ("L:S_OH_EXT_LT_LANDING_L", 0.0),
                    ("L:S_OH_EXT_LT_LANDING_R", 0.0),
                ],
            );
            assert_eq!(both.light_landing, Some(false));
            let rechts = s(
                FENIX,
                &[("L:S_OH_EXT_LT_LANDING_BOTH", 0.0), ("L:S_OH_EXT_LT_LANDING_R", 2.0)],
            );
            assert_eq!(rechts.light_landing, Some(true));
            let links = s(FENIX, &[("L:S_OH_EXT_LT_LANDING_L", 2.0)]);
            assert_eq!(links.light_landing, Some(true));
        }

        #[test]
        fn s4_016_fenix_strobe_dreistufig_und_bugscheinwerfer() {
            for (roh, want) in [(0.0, 0u8), (1.0, 1), (2.0, 2)] {
                let snap = s(FENIX, &[("L:S_OH_EXT_LT_STROBE", roh)]);
                assert_eq!(snap.strobe_state, Some(want));
            }
            // Bugscheinwerfer 0 aus / 1 Taxi / 2 T.O. — beide Stellungen an.
            assert_eq!(s(FENIX, &[("L:S_OH_EXT_LT_NOSE", 0.0)]).light_taxi, Some(false));
            assert_eq!(s(FENIX, &[("L:S_OH_EXT_LT_NOSE", 1.0)]).light_taxi, Some(true));
            assert_eq!(s(FENIX, &[("L:S_OH_EXT_LT_NOSE", 2.0)]).light_taxi, Some(true));
            assert!(hat_feld("L:S_FC_FLAPS"));
        }

        #[test]
        fn s4_017_phenom_triebwerk_aus_dem_knopf() {
            let w = |k1: f64, k2: f64| {
                s(
                    PHENOM,
                    &[
                        ("L:FSR_300E_ENGINE1_KNOB_POS", k1),
                        ("L:FSR_300E_ENGINE2_KNOB_POS", k2),
                        ("GENERAL ENG COMBUSTION:1", 1.0),
                        ("GENERAL ENG COMBUSTION:2", 1.0),
                    ],
                )
                .engines_running
            };
            assert_eq!(w(0.0, 0.0), 0, "STOP, trotz Standard-Combustion");
            assert_eq!(w(1.0, 0.0), 1, "RUN");
            assert_eq!(w(2.0, 1.0), 2, "START + RUN");
        }

        #[test]
        fn s4_018_ex1_und_corrected_ff_ohne_profilgate() {
            for m in [ASOBO, A346, BARON] {
                let snap = s(
                    m,
                    &[
                        ("GENERAL ENG COMBUSTION EX1:1", 1.0),
                        ("GENERAL ENG COMBUSTION:2", 1.0),
                        ("TURB ENG CORRECTED FF:1", 1_000.0),
                        ("TURB ENG CORRECTED FF:2", 1_000.0),
                    ],
                );
                assert_eq!(snap.engines_running, 2, "{:?}", snap.aircraft_profile);
                let ff = snap.fuel_flow_kg_per_h.unwrap();
                assert!((ff - 907.18).abs() < 0.1);
            }
        }

        #[test]
        fn s4_019_a346_ap_nur_aus_den_fcu_lampen() {
            let snap = s(A346, &[("L:AB_AP_AP2_LIGHT_ON", 1.0), ("L:AB_AP_LOC_LIGHT_ON", 1.0)]);
            assert_eq!(snap.autopilot_master, Some(true));
            assert_eq!(snap.autopilot_approach, Some(true));
            assert_eq!(s(A346, &[]).autopilot_master, Some(false));
            // Gate: dieselben Lampen-LVars wirken bei Fremdmustern nicht.
            let fremd = s(ASOBO, &[("L:AB_AP_AP2_LIGHT_ON", 1.0), ("L:AB_AP_LOC_LIGHT_ON", 1.0)]);
            assert_eq!(fremd.autopilot_master, Some(false));
            assert_eq!(fremd.autopilot_approach, Some(false));
        }

        #[test]
        fn s4_020_a346_batterie_aus_den_off_lampen_invertiert() {
            let bat = |l1: f64, l2: f64| {
                s(
                    A346,
                    &[
                        ("L:AB_VC_OVH_ELEC_BAT1_OFF", l1),
                        ("L:AB_VC_OVH_ELEC_BAT2_OFF", l2),
                        ("ELECTRICAL MASTER BATTERY:1", 1.0),
                    ],
                )
                .battery_master
            };
            assert_eq!(bat(1.0, 1.0), Some(false), "beide OFF-Lampen an = aus");
            assert_eq!(bat(1.0, 0.0), Some(true));
            assert_eq!(bat(0.0, 0.0), Some(true));
        }

        #[test]
        fn s4_021_a346_fahrwerk_nur_aus_dem_hebel() {
            let snap = s(
                A346,
                &[("L:AB_MPL_LANDING_GEAR_SELECTOR_LEVER", 0.0), ("GEAR POSITION", 1.0)],
            );
            assert_eq!(snap.gear_position, 0.0, "klemmende Standard-SimVar ignoriert");
            let snap = s(
                A346,
                &[("L:AB_MPL_LANDING_GEAR_SELECTOR_LEVER", 1.0), ("GEAR POSITION", 0.0)],
            );
            assert_eq!(snap.gear_position, 1.0);
        }

        #[test]
        fn s4_022_a346_schilder_geklemmt_und_autobrake_enum() {
            let snap = s(A346, &[("L:AB_OVH_SEATBELT", 5.0), ("L:AB_OVH_NO_SMOKING", -1.0)]);
            assert_eq!(snap.seatbelts_sign, Some(2));
            assert_eq!(snap.no_smoking_sign, Some(0));
            for (roh, want) in [(0.0, "OFF"), (1.0, "LO"), (2.0, "MED"), (3.0, "MAX")] {
                let snap = s(A346, &[("L:AB_AutoBrake_Mode", roh)]);
                assert_eq!(snap.autobrake.as_deref(), Some(want));
            }
            assert_eq!(s(A346, &[("L:AB_AutoBrake_Mode", 4.0)]).autobrake, None);
        }

        #[test]
        fn s4_023_a350_ap_aus_den_fcu_leds() {
            let snap = s(
                A350,
                &[
                    ("L:INI_ap2_on", 1.0),
                    ("L:INI_ATHR_LIGHT", 1.0),
                    ("L:INI_MCU_LAND_LIGHT", 1.0),
                ],
            );
            assert_eq!(snap.autopilot_master, Some(true));
            assert_eq!(snap.autothrottle_on, Some(true));
            assert_eq!(snap.autopilot_approach, Some(true));
            let loc = s(A350, &[("L:INI_MCU_LOC_LIGHT", 1.0)]);
            assert_eq!(loc.autopilot_approach, Some(true), "LOC zaehlt als Anflug");
            let aus = s(A350, &[("AUTOPILOT MASTER", 0.0)]);
            assert_eq!(aus.autopilot_master, Some(false));
            assert_eq!(aus.autothrottle_on, Some(false));
        }

        #[test]
        fn s4_024_kein_doppeltes_l_praefix_und_v_speeds_null_sind_none() {
            assert!(TELEMETRY_FIELDS.iter().all(|f| !f.name.starts_with("L:L:")));
            assert!(hat_feld("L:N_MISC_PERF_TO_V1"));
            let leer = s(FENIX, &[("L:N_MISC_PERF_TO_V1", 0.0), ("L:N_MISC_PERF_TO_FLEX", 0.0)]);
            assert_eq!(leer.v1_kt, None);
            assert_eq!(leer.flex_temp_c, None);
            let gesetzt = s(FENIX, &[("L:N_MISC_PERF_TO_V1", 142.0)]);
            assert_eq!(gesetzt.v1_kt, Some(142.0));
        }

        #[test]
        fn s4_025_fenix_speedbrake_ohne_hebel_override_und_feuer_ohne_feld() {
            let snap = s(
                FENIX,
                &[
                    ("L:A_FC_SPEEDBRAKE", 3.0),
                    ("SPOILERS HANDLE POSITION", 0.2),
                    ("L:I_ENG_FIRE_1", 1.0),
                    ("L:I_MIP_MASTER_WARNING_CAPT", 0.0),
                ],
            );
            assert!((snap.spoilers_handle_position.unwrap() - 0.2).abs() < 1e-6);
            assert_eq!(snap.master_warning, Some(false), "Feuerlampe allein hebt nichts");
        }

        #[test]
        fn s4_026_ein_fbw_profil_fuer_a32nx_a380x_headwind() {
            for m in [A32NX, FBW_A380X, HEADWIND] {
                let snap = s(
                    m,
                    &[
                        ("L:A32NX_SPEEDS_VLS", 125.0),
                        ("L:A32NX_SPEEDS_VAPP", 131.0),
                        ("L:AIRLINER_V2_SPEED", 150.0),
                    ],
                );
                assert_eq!(snap.aircraft_profile, AircraftProfile::FbwA32nx, "{}", m.0);
                assert_eq!(snap.vls_kt, Some(125.0));
                assert_eq!(snap.vapp_kt, Some(131.0));
                assert_eq!(snap.v2_kt, Some(150.0));
            }
            assert!(TELEMETRY_FIELDS.iter().all(|f| !f.name.contains("A32NX_VSPEEDS_")));
        }

        #[test]
        fn s4_027_fbw_autothrust_und_autobrake_enums() {
            let athr = |v: f64| s(A32NX, &[("L:A32NX_AUTOTHRUST_STATUS", v)]).autothrottle_on;
            assert_eq!(athr(0.0), None);
            assert_eq!(athr(1.0), Some(false), "armed ist nicht an");
            assert_eq!(athr(2.0), Some(true));
            for (roh, want) in [(1.0, Some("LO")), (2.0, Some("MED")), (3.0, Some("MAX")), (0.0, None)] {
                let snap = s(A32NX, &[("L:A32NX_AUTOBRAKES_ARMED_MODE", roh)]);
                assert_eq!(snap.autobrake.as_deref(), want);
            }
            // FWC-Phase bleibt beim FBW bewusst stumm (verschobene Tabelle).
            let snap = s(A32NX, &[("L:A32NX_FWC_FLIGHT_PHASE", 6.0)]);
            assert_eq!(snap.flight_phase_aircraft, None);
        }

        #[test]
        fn s4_028_ini_lvars_fuer_a350_und_a340() {
            for m in [A350, A340] {
                let snap = s(
                    m,
                    &[
                        ("L:INI_ROLL_MODE", 4.0),
                        ("L:INI_LEVER_IN_TOGA", 1.0),
                        ("L:INI_LEVER_IN_CL", 1.0),
                        ("L:INI_V1", 140.0),
                    ],
                );
                // A350: nur belegte Nummern; A340: Rohwert.
                assert_eq!(snap.fma_lateral_mode.as_deref(), (m.0 == A340.0).then_some("#4"), "{}", m.0);
                assert_eq!(snap.thrust_gate.as_deref(), Some("TOGA"));
                assert_eq!(snap.v1_kt, Some(140.0));
            }
            for (roh, want) in [(3.0, Some("MED")), (4.0, Some("MAX")), (5.0, Some("LO")), (0.0, None)] {
                let snap = s(A340, &[("L:INI_AUTOBRAKE_LEVEL", roh), ("L:INI_AUTOBRAKE_ENGAGED", 1.0)]);
                assert_eq!(snap.autobrake.as_deref(), want, "roh={roh}");
            }
        }

        #[test]
        fn s4_029_a346_tls_lvars() {
            let snap = s(
                A346,
                &[
                    ("L:TLS_FLIGHT_PHASE", 12.0),
                    ("L:TLS_FCU_VS_MANAGED", 1.0),
                    ("L:TLS_ENG3_REVERSER_RATIO", 0.06),
                    ("L:TLS_SPD_BRK_LEVER_POS", 1.0),
                    ("SPOILERS HANDLE POSITION", 0.0),
                ],
            );
            assert_eq!(snap.flight_phase_aircraft.as_deref(), Some("#12"));
            assert_eq!(snap.managed_altitude, Some(true));
            assert_eq!(snap.reverser_deployed, Some(true));
            assert_eq!(snap.spoilers_handle_position, Some(0.0), "Hebel nur abonniert");
            let ruhig = s(A346, &[("L:TLS_ENG1_REVERSER_RATIO", 0.05)]);
            assert_eq!(ruhig.reverser_deployed, Some(false), "Leerlauf-Zittern");
        }

        #[test]
        fn s4_030_md11_ap_ats_sentinels_und_n1() {
            for (roh, want) in [(0.0, false), (1.0, true), (2.0, true), (3.0, true)] {
                assert_eq!(s(MD11, &[("L:MD11_AP_STATE", roh)]).autopilot_master, Some(want));
            }
            assert_eq!(s(MD11, &[("L:MD11_ATS_STATE", 1.0)]).autothrottle_on, Some(true));
            assert_eq!(s(MD11, &[("L:MD11_ATS_STATE", 0.6)]).autothrottle_on, Some(true));
            assert_eq!(s(MD11, &[("L:MD11_ATS_STATE", 0.4)]).autothrottle_on, Some(false));
            let strich = s(
                MD11,
                &[("L:MD11_AFS_SPD", -999.0), ("L:MD11_AFS_HDG", -999.0), ("L:MD11_AFS_VS", -9999.0)],
            );
            assert_eq!(strich.fcu_selected_speed_kt, None);
            assert_eq!(strich.fcu_selected_heading_deg, None);
            assert_eq!(strich.fcu_selected_vs_fpm, None);
            let n1 = s(
                MD11,
                &[
                    ("L:MD11_ENG1_N1", 30.0),
                    ("L:MD11_ENG2_N1", 31.0),
                    ("L:MD11_ENG3_N1", 32.0),
                    ("TURB ENG N1:1", 50.0),
                    ("GENERAL ENG COMBUSTION:1", 1.0),
                ],
            );
            assert_eq!(n1.eng_n1_pct, Some(vec![30.0, 31.0, 32.0]));
            assert_eq!(
                s(MD11, &[("L:MD11_CTR_AUTOBRAKE_SW", 7.0)]).autobrake.as_deref(),
                Some("#7")
            );
        }

        #[test]
        fn s4_031_ifly_warnlampen_aus_light_val_nur_im_profil() {
            for name in [
                "L:VC_Master_Caution_Light_1_LIGHT_VAL",
                "L:VC_Fire_Warning_Light_1_LIGHT_VAL",
                "L:VC_CMD_A_SW_LIGHT_VAL",
                "L:VC_AT_ARM_LIGHT_VAL",
            ] {
                assert!(hat_feld(name), "{name}");
            }
            let w = [
                ("L:VC_Master_Caution_Light_1_LIGHT_VAL", 1.0),
                ("L:VC_Fire_Warning_Light_1_LIGHT_VAL", 1.0),
                ("L:Animation_Engine_2_Reverser_VAL", 0.5),
                ("L:VC_Autobrake_SW_VAL", 15.0),
            ];
            let ifly = s(IFLY, &w);
            assert_eq!(ifly.master_caution, Some(true));
            assert_eq!(ifly.master_warning, Some(true));
            assert_eq!(ifly.reverser_deployed, Some(true));
            assert_eq!(ifly.autobrake.as_deref(), Some("#15"));
            let fremd = s(ASOBO, &w);
            assert_eq!(fremd.master_caution, None);
            assert_eq!(fremd.reverser_deployed, Some(false), "nur aus dem Flugmodell");
            assert_eq!(fremd.autobrake, None);
            assert_eq!(fremd.master_warning, None);
            assert_eq!(s(IFLY, &[("L:VC_CMD_A_SW_LIGHT_VAL", 1.0)]).autopilot_master, Some(true));
            assert_eq!(s(ASOBO, &[("L:VC_CMD_A_SW_LIGHT_VAL", 1.0)]).autopilot_master, Some(false));
            assert_eq!(s(IFLY, &[("L:VC_AT_ARM_LIGHT_VAL", 1.0)]).autothrottle_on, Some(true));
        }

        #[test]
        fn s4_032_fsl_led_helligkeit_ueber_10_leuchtet() {
            let ap = |v: f64| s(FSL, &[("L:VC_GSLD_FCU_AP1_Brt_Lt", v)]).autopilot_master;
            assert_eq!(ap(10.0), Some(false));
            assert_eq!(ap(10.5), Some(true));
            assert_eq!(ap(100.0), Some(true));
        }

        #[test]
        fn s4_033_lvar_namen_beachten_gross_klein() {
            for name in [
                "L:VC_MIP_BRAKES_AUTOBRK_LO_Button_BOT",
                "L:VC_GSLD_CP_Caution_Button_BOT",
                "L:VC_OVHD_APU_Master_Button_BOT",
            ] {
                assert!(hat_feld(name), "{name}");
                assert!(!hat_feld(&name.replace("_Button_", "_BUTTON_")));
            }
            let snap = s(FSL, &[("L:VC_MIP_BRAKES_AUTOBRK_LO_Button_BOT", 1.0)]);
            assert_eq!(snap.autobrake.as_deref(), Some("LO"));
        }

        #[test]
        fn s4_034_fsl_echte_signale_statt_gefaelschter_simvars() {
            let gate = s(
                FSL,
                &[
                    ("GENERAL ENG COMBUSTION:1", 1.0),
                    ("GENERAL ENG COMBUSTION:2", 1.0),
                    ("L:VC_PED_ENG_1_MSTR_Switch", 10.0),
                    ("L:VC_PED_ENG_2_MSTR_Switch", 10.0),
                    ("BRAKE PARKING POSITION", 0.0),
                    ("L:VC_PED_PARK_BRAKE_Switch", 1.0),
                ],
            );
            assert_eq!(gate.engines_running, 0, "gefaelschte Combustion ignoriert");
            assert_eq!(gate.parking_brake, true, "toter Standard ignoriert");
            let flug = s(
                FSL,
                &[
                    ("L:VC_PED_ENG_1_MSTR_Switch", 20.0),
                    ("L:VC_PED_ENG_2_MSTR_Switch", 20.0),
                    ("BRAKE PARKING POSITION", 1.0),
                    ("L:VC_PED_PARK_BRAKE_Switch", 0.0),
                ],
            );
            assert_eq!(flug.engines_running, 2);
            assert_eq!(flug.parking_brake, false);
            assert!(hat_feld("L:FSLA320_WHEEL_CHOCKS"));
        }

        #[test]
        fn s4_035_fsl_premium_abbildung() {
            let snap = s(
                FSL,
                &[
                    ("L:FSL_EFIS_CPT_BARO_STD", 1.0),
                    ("L:VC_GSLD_CP_Caution_Button_BOT", 1.0),
                    ("L:VC_OVHD_AI_Eng_2_Anti_Ice_Button", 1.0),
                    ("L:VC_PED_ATCXPDR_ON_OFF_Switch", 10.0),
                    ("L:VC_PED_ATCXPDR_MODE_SWITCH", 20.0),
                ],
            );
            assert_eq!(snap.baro_std, Some(true));
            assert_eq!(snap.master_caution, Some(true));
            assert_eq!(snap.master_warning, Some(false));
            assert_eq!(snap.engine_anti_ice, Some(true));
            assert_eq!(snap.xpdr_mode_label.as_deref(), Some("TA-RA"));
            let feuer = s(FSL, &[("L:VC_PED_ENGFIRE_2_LT_TOP", 1.0)]);
            assert_eq!(feuer.master_warning, Some(true));
            // SPD_BRK_LEVER-Normalisierung ist ueberholt (Review v0.16.20): FSL
            // treibt die Standard-SimVar korrekt, der Hebel darf nichts ueberschreiben.
            let hebel = s(FSL, &[("L:VC_PED_SPD_BRK_LEVER", 10.0), ("SPOILERS HANDLE POSITION", 0.0), ("SPOILERS ARMED", 0.0)]);
            assert_eq!(hebel.spoilers_handle_position, Some(0.0));
            assert_eq!(hebel.spoilers_armed, Some(false));
            for (roh, want) in [(0.0, "STBY"), (10.0, "TA")] {
                let snap = s(
                    FSL,
                    &[("L:VC_PED_ATCXPDR_ON_OFF_Switch", 20.0), ("L:VC_PED_ATCXPDR_MODE_SWITCH", roh)],
                );
                assert_eq!(snap.xpdr_mode_label.as_deref(), Some(want));
            }
        }

        #[test]
        fn s4_036_fsl_transponder_aus_ergibt_kein_label() {
            let label = |on_off: f64| {
                s(
                    FSL,
                    &[("L:VC_PED_ATCXPDR_ON_OFF_Switch", on_off), ("L:VC_PED_ATCXPDR_MODE_SWITCH", 10.0)],
                )
                .xpdr_mode_label
            };
            assert_eq!(label(0.0), None);
            assert_eq!(label(10.0).as_deref(), Some("TA"), "AUTO");
            assert_eq!(label(20.0).as_deref(), Some("TA"), "ON");
        }

        #[test]
        fn s4_038_a220_fg_booleans_als_fma() {
            let snap = s(
                A220,
                &[
                    ("L:A22X FG LNAV", 1.0),
                    ("L:A22X FG Heading", 1.0),
                    ("L:A22X FG VNAV", 1.0),
                    ("L:A22X FG Vertical Speed", 1.0),
                ],
            );
            assert_eq!(snap.fma_lateral_mode.as_deref(), Some("LNAV"));
            assert_eq!(snap.fma_vertical_mode.as_deref(), Some("VNAV"));
            let appr = s(A220, &[("L:A22X FG Approach", 1.0), ("L:A22X FG LNAV", 1.0)]);
            assert_eq!(appr.fma_lateral_mode.as_deref(), Some("APPR"));
            let fl = s(A220, &[("L:A22X FG Flight Level", 1.0), ("L:A22X FG Vertical Speed", 1.0)]);
            assert_eq!(fl.fma_vertical_mode.as_deref(), Some("FLC"));
            let alt = s(A220, &[("L:A22X FG Altitude", 1.0), ("L:A22X FG VNAV", 1.0)]);
            assert_eq!(alt.fma_vertical_mode.as_deref(), Some("ALT"));
            let fpa = s(A220, &[("L:A22X FG Flight Path Angle", 1.0)]);
            assert_eq!(fpa.fma_vertical_mode.as_deref(), Some("FPA"));
            let vs = s(A220, &[("L:A22X FG Vertical Speed", 1.0), ("L:A22X FG Flight Path Angle", 1.0)]);
            assert_eq!(vs.fma_vertical_mode.as_deref(), Some("VS"));
            assert_eq!(s(A220, &[]).fma_lateral_mode, None);
        }

        #[test]
        fn s4_039_a220_eigene_lvars_statt_generischer_simvars() {
            let snap = s(
                A220,
                &[
                    ("AUTOPILOT MASTER", 0.0),
                    ("L:A22X AP Master", 1.0),
                    ("L:A22X AT Master", 1.0),
                    ("L:A22X Seat Belt Lights", 2.0),
                    ("L:A22X No PED Lights", 1.0),
                    ("L:A22X Flap Lever", 1.0),
                    ("FLAPS HANDLE PERCENT", 0.4),
                ],
            );
            assert_eq!(snap.autopilot_master, Some(true));
            assert_eq!(snap.autothrottle_on, Some(true));
            assert_eq!(snap.seatbelts_sign, Some(2));
            assert_eq!(snap.no_smoking_sign, Some(1));
            assert_eq!(snap.flaps_position, 1.0);
            assert_eq!(s(A220, &[("L:A22X AT Master", 0.0)]).autothrottle_on, Some(false));
        }

        #[test]
        fn s4_040_ifly_parkbremse_aus_dem_hebel() {
            let pb = |hebel: f64, std: f64| {
                s(IFLY, &[("L:VC_Parking_Brake_SW_VAL", hebel), ("BRAKE PARKING POSITION", std)])
                    .parking_brake
            };
            assert!(pb(1.0, 0.0));
            assert!(!pb(0.0, 1.0));
            assert!(pb(100.0, 0.0), "0/100-Skala");
        }

        #[test]
        fn s4_043_a220_nicht_in_der_ini_familie() {
            let snap = s(
                A220,
                &[
                    ("L:INI_V1", 140.0),
                    ("L:INI_V2", 150.0),
                    ("L:INI_LEVER_IN_TOGA", 1.0),
                    ("L:INI_VAPP_SPEED", 128.0),
                    ("L:FMS_VR_PERF", 0.0),
                ],
            );
            assert_eq!(snap.v1_kt, None);
            assert_eq!(snap.v2_kt, None);
            assert_eq!(snap.thrust_gate, None);
            assert_eq!(snap.vapp_kt, Some(128.0), "die eine geteilte Variable");
            assert_eq!(snap.vr_kt, None, "kein Send to PERF = nicht gesetzt");
        }

        #[test]
        fn s4_044_a220_spoilerhebel_bewusst_nicht_verdrahtet() {
            assert!(!hat_feld("L:A22X Spoiler Lever"));
            let snap = s(A220, &[("SIM ON GROUND", 1.0), ("SPOILERS HANDLE POSITION", 1.0)]);
            assert_eq!(snap.ground_spoilers_active, None);
        }

        #[test]
        fn s4_045_a220_parkbremse_bleibt_standard() {
            assert!(!hat_feld("L:A22X Parking Brake"));
            assert!(s(A220, &[("BRAKE PARKING POSITION", 1.0)]).parking_brake);
            assert!(!s(A220, &[("BRAKE PARKING POSITION", 0.0)]).parking_brake);
        }

        #[test]
        fn s4_046_a220_umkehrschub_apu_und_flaechenenteisung() {
            let rev = |v: f64| s(A220, &[("L:A22X Engine 1 Reverser", v)]).reverser_deployed;
            assert_eq!(rev(0.1), Some(false));
            assert_eq!(rev(0.5), Some(true));
            for (roh, want) in [(0.0, false), (1.0, true), (2.0, true)] {
                assert_eq!(s(A220, &[("L:A22X APU Switch", roh)]).apu_switch, Some(want));
            }
            assert_eq!(s(A220, &[("L:A22X Wing Anti Ice", 1.0)]).wing_anti_ice, Some(true));
        }

        #[test]
        fn s4_047_a220_alle_acht_aurals_und_gleitweg() {
            for name in [
                "L:A22X Aural Config Flaps",
                "L:A22X Aural Config Spoilers",
                "L:A22X Aural Config Trim",
                "L:A22X Aural Config Brakes",
                "L:A22X Aural Config Thrust Lever",
                "L:A22X Aural Config Sidestick",
                "L:A22X Aural Config Autopilot",
                "L:A22X Aural Config Autothrottle",
            ] {
                assert_eq!(s(A220, &[(name, 1.0)]).takeoff_config_warning, Some(true), "{name}");
            }
            assert_eq!(s(A220, &[]).takeoff_config_warning, None);
            assert_eq!(s(A220, &[("L:A22X Aural Glideslope", 1.0)]).below_gs_alert, Some(true));
            let fremd = s(ASOBO, &[("L:A22X Aural Config Flaps", 1.0), ("L:A22X Aural Glideslope", 1.0)]);
            assert_eq!(fremd.takeoff_config_warning, None);
            assert_eq!(fremd.below_gs_alert, None);
        }

        #[test]
        fn s4_050_fenix_transponder_aus_betriebs_und_modusschalter() {
            let l = |op: f64, md: f64| {
                s(FENIX, &[("L:S_XPDR_OPERATION", op), ("L:S_XPDR_MODE", md)]).xpdr_mode_label
            };
            assert_eq!(l(0.0, 2.0).as_deref(), Some("STBY"));
            assert_eq!(l(1.0, 0.0).as_deref(), Some("XPNDR"));
            assert_eq!(l(1.0, 1.0).as_deref(), Some("TA"));
            assert_eq!(l(2.0, 2.0).as_deref(), Some("TA-RA"));
        }

        #[test]
        fn s4_051_a350_spoiler_apu_und_tcas_wahlschalter() {
            let snap = s(
                A350,
                &[
                    ("L:INI_SPOILERS_ARMED", 1.0),
                    ("L:INI_APU_MASTER_SWITCH", 1.0),
                    ("L:INI_tcas_mode_pedestal", 2.0),
                ],
            );
            assert_eq!(snap.spoilers_armed, Some(true));
            assert_eq!(snap.apu_switch, Some(true));
            assert_eq!(snap.xpdr_mode_label.as_deref(), Some("TA-RA"));
            let ta = s(A350, &[("L:INI_tcas_mode_pedestal", 3.0)]);
            assert_eq!(ta.xpdr_mode_label.as_deref(), Some("TA"));
            let eins = s(A350, &[("L:INI_tcas_mode_pedestal", 1.0)]);
            assert_eq!(eins.xpdr_mode_label, None, "1 ist fuer die A350 nirgends belegt");
        }

        #[test]
        fn s4_052_a350_gurte_und_strobe_paket_vor_pdf() {
            for (roh, want) in [(0.0, 2u8), (1.0, 1), (2.0, 0)] {
                let snap = s(
                    A350,
                    &[("L:INI_SEATBELTS_SWITCH", roh), ("L:INI_LIGHTS_STROBE", roh)],
                );
                assert_eq!(snap.seatbelts_sign, Some(want), "Gurte roh={roh}");
                assert_eq!(snap.strobe_state, Some(want), "Strobe roh={roh}");
                let roh_log = snap.cockpit_rohwerte.unwrap().werte;
                assert_eq!(roh_log.get("L:INI_SEATBELTS_SWITCH"), Some(&roh));
            }
            // A380: 0 (= ON) erst nach einer anderen Stellung.
            let a380 = s(A380, &[("L:INI_LIGHTS_STROBE", 0.0)]);
            assert_eq!(a380.strobe_state, None);
        }

        #[test]
        fn s4_053_a346_atc_tcas_und_apu_lampe() {
            let snap = s(
                A346,
                &[
                    ("L:AB_PDS_XPDR_STBY_AUTO_ON", 1.0),
                    ("L:AB_PDS_XPDR_STBY_TA_TARA", 2.0),
                    ("L:AB_VC_OVH_APU_MASTER_ON", 0.4),
                ],
            );
            assert_eq!(snap.xpdr_mode_label.as_deref(), Some("TA-RA"));
            assert_eq!(snap.apu_switch, Some(true));
            let aus = s(A346, &[("L:AB_PDS_XPDR_STBY_AUTO_ON", 0.0), ("APU SWITCH", 1.0)]);
            assert_eq!(aus.xpdr_mode_label.as_deref(), Some("STBY"));
            assert_eq!(aus.apu_switch, Some(false), "Lampe ersetzt die SimVar");
        }

        #[test]
        fn s4_054_md11_transponder_gurte_speedbrake() {
            for (roh, want) in [(0.0, "STBY"), (1.0, "XPNDR"), (2.0, "TA"), (3.0, "TA-RA")] {
                let snap = s(MD11, &[("L:md11_ped_xpndr_mode_kb", roh)]);
                assert_eq!(snap.xpdr_mode_label.as_deref(), Some(want));
            }
            for roh in [0.0, 1.0, 2.0] {
                let snap = s(MD11, &[("L:MD11_OVHD_LTS_SEAT_BELTS_SW", roh)]);
                assert_eq!(snap.seatbelts_sign, Some(roh as u8));
            }
            let armed = s(MD11, &[("L:MD11_SPDBRK_HANDLE", 1.0), ("L:MD11_SPDBRK_RNG", 0.0)]);
            assert_eq!(armed.spoilers_armed, Some(true));
            let raus = s(MD11, &[("L:MD11_SPDBRK_HANDLE", 2.0), ("SPOILERS ARMED", 1.0)]);
            assert_eq!(raus.spoilers_armed, Some(false), "HANDLE 2 = ausgefahren");
        }

        #[test]
        fn s4_055_phenom_schild_an_bei_1_und_2() {
            for (roh, want) in [(0.0, 0u8), (1.0, 2), (2.0, 2)] {
                let snap = s(PHENOM, &[("L:FSR_300E_PAX_SWITCH_SETTING", roh)]);
                assert_eq!(snap.seatbelts_sign, Some(want), "roh={roh}");
            }
        }

        #[test]
        fn s4_056_pmdg_ohne_sdk_aus_den_schalter_lvars() {
            let p737 = |w: &[(&str, f64)]| runde3(PMDG737.0, PMDG737.1, Some(PFAD_738), w);
            let p777 = |w: &[(&str, f64)]| runde3(PMDG777.0, PMDG777.1, Some(PFAD_77W), w);
            assert_eq!(p737(&[("L:switch_343_73X", 1.0)]).spoilers_armed, Some(true));
            assert_eq!(p737(&[("L:switch_343_73X", 0.0)]).spoilers_armed, Some(false));
            assert_eq!(
                p737(&[("L:switch_800_73X", 20.0)]).xpdr_mode_label.as_deref(),
                Some("XPNDR")
            );
            assert_eq!(p737(&[("L:switch_460_73X", 0.0)]).autobrake.as_deref(), Some("RTO"));
            assert_eq!(p737(&[("L:switch_460_73X", 50.0)]).autobrake.as_deref(), Some("MAX"));
            assert_eq!(p737(&[("L:switch_104_73X", 100.0)]).seatbelts_sign, Some(2));
            assert_eq!(p777(&[("L:switch_498_a", 200.0)]).spoilers_armed, Some(true));
            assert_eq!(p777(&[("L:switch_498_a", 0.0)]).spoilers_armed, Some(false));
            assert_eq!(p777(&[("L:switch_498_a", 300.0)]).spoilers_armed, Some(false));
            assert_eq!(
                p777(&[("L:switch_749_a", 40.0)]).xpdr_mode_label.as_deref(),
                Some("TA-RA")
            );
            assert_eq!(p777(&[("L:switch_30_a", 50.0)]).seatbelts_sign, Some(1));
        }

        #[test]
        fn s4_057_fsl_strobe_gurte_und_apu_taste() {
            for (roh, want) in [(0.0, 0u8), (10.0, 1), (20.0, 2)] {
                let snap = s(
                    FSL,
                    &[
                        ("L:VC_OVHD_EXTLT_Strobe_Switch", roh),
                        ("L:VC_OVHD_SIGNS_SeatBelts_Switch", roh),
                    ],
                );
                assert_eq!(snap.strobe_state, Some(want));
                assert_eq!(snap.seatbelts_sign, Some(want));
            }
            assert_eq!(s(FSL, &[("L:VC_OVHD_APU_Master_Button_BOT", 70.0)]).apu_switch, Some(false));
            assert_eq!(s(FSL, &[("L:VC_OVHD_APU_Master_Button_BOT", 71.0)]).apu_switch, Some(true));
        }

        #[test]
        fn s4_058_ifly_transponder_gurte_spoilerhebel() {
            for (roh, want) in [(0.0, "ALT-OFF"), (10.0, "XPNDR"), (20.0, "TA"), (30.0, "TA-RA")] {
                let snap = s(IFLY, &[("L:VC_Transponder_Mode_SW_VAL", roh)]);
                assert_eq!(snap.xpdr_mode_label.as_deref(), Some(want));
            }
            assert_eq!(s(IFLY, &[("L:VC_Fasten_Belts_SW_VAL", 10.0)]).seatbelts_sign, Some(1));
            assert_eq!(s(IFLY, &[("L:VC_Spoiler_Lever_VAL", 35.0)]).spoilers_armed, Some(true));
            assert_eq!(s(IFLY, &[("L:VC_Spoiler_Lever_VAL", 0.0)]).spoilers_armed, Some(false));
            assert_eq!(s(IFLY, &[("L:VC_Spoiler_Lever_VAL", 120.0)]).spoilers_armed, Some(false));
            assert!(!hat_feld("L:VC_FLTCTRL_LIGHT_SPEED_BRAKE_ARMED_VAL"));
        }

        #[test]
        fn s4_059_a350_autobrake_nur_die_armed_leuchte() {
            // Helligkeitsfaktor: jede Leuchtstaerke > 0 heisst „leuchtet".
            for roh in [0.3, 1.0] {
                let snap = s(A350, &[("L:INI_AUTOBRAKE_ARMED", roh)]);
                assert_eq!(snap.autobrake.as_deref(), Some("ARMED"), "roh={roh}");
            }
            let snap = s(
                A350,
                &[
                    ("L:INI_AUTOBRAKE_ARMED", 0.0),
                    ("L:INI_AUTOBRAKE_LEVEL", 5.0),
                    ("L:INI_AUTOBRAKE_DISCONNECTED", 1.0),
                ],
            );
            assert_eq!(snap.autobrake.as_deref(), Some("OFF"), "keine Stufe aus dem WASM");
            let roh = snap.cockpit_rohwerte.unwrap().werte;
            assert_eq!(roh.get("L:INI_AUTOBRAKE_DISCONNECTED"), Some(&1.0));
            assert!(roh.contains_key("L:INI_BTV_EXIT_SELECTED"));
        }

        #[test]
        fn s4_060_fss_schalter_apu_autobrake_parkbremse() {
            let snap = s(
                FSS_E190,
                &[
                    ("L:FSS_EXX_OVHD_EXLT_RED_BCN_SWITCH", 1.0),
                    ("L:FSS_EXX_OVHD_EXLT_STROBE_SWITCH", 2.0),
                    ("L:FSS_EXX_OVHD_EXLT_NAV_SWITCH", 1.0),
                    ("L:FSS_EXX_OVHD_EXLT_LANDING_NOSE_SWITCH", 1.0),
                    ("L:FSS_EXX_OVHD_EXLT_TAXI_SIDE_SWITCH", 1.0),
                    ("L:FSS_EXX_OVHD_PSGR_FSTN_BELT_SWITCH", 1.0),
                    ("L:FSS_EXX_OVHD_APU_MASTER", 2.0),
                    ("L:FSS_EXX_AUTOBRAKE", 3.0),
                    ("L:FSS_EXX_PARKBRAKE_BV_LEVER", 1.0),
                ],
            );
            assert_eq!(snap.light_beacon, Some(true));
            assert_eq!(snap.light_strobe, Some(true));
            assert_eq!(snap.light_nav, Some(true));
            assert_eq!(snap.light_landing, Some(true));
            assert_eq!(snap.light_taxi, Some(true));
            assert_eq!(snap.seatbelts_sign, Some(2));
            assert_eq!(snap.apu_switch, Some(true), "START zaehlt als an");
            assert_eq!(snap.autobrake.as_deref(), Some("MED"));
            assert!(snap.parking_brake);
            let aus = s(FSS_E190, &[("BRAKE PARKING POSITION", 1.0), ("APU SWITCH", 1.0)]);
            assert!(!aus.parking_brake);
            assert_eq!(aus.apu_switch, Some(false));
            assert_eq!(aus.autobrake.as_deref(), Some("RTO"));
            for name in ["L:FSS_EXX_OVHD_EXLT_LANDING_L_SWITCH", "L:FSS_EXX_OVHD_EXLT_LANDING_R_SWITCH"] {
                assert_eq!(s(FSS_E190, &[(name, 1.0)]).light_landing, Some(true), "{name}");
            }
            assert_eq!(s(FSS_E190, &[("L:FSS_EXX_OVHD_EXLT_TAXI_NOSE_SWITCH", 1.0)]).light_taxi, Some(true));
            assert_eq!(aus.light_landing, Some(false));
            for (roh, want) in [(1.0, "OFF"), (2.0, "LO"), (4.0, "HI")] {
                assert_eq!(s(FSS_E190, &[("L:FSS_EXX_AUTOBRAKE", roh)]).autobrake.as_deref(), Some(want));
            }
        }

        #[test]
        fn s4_061_fss_autopilot_aus_fgp_lampen_und_vref_marke() {
            let lampen = [
                ("L:FSS_EXX_FGC_LT_AP", 1.0),
                ("L:FSS_EXX_FGC_LT_HDG", 1.0),
                ("L:FSS_EXX_FGC_LT_Alt", 1.0),
                ("L:FSS_EXX_PFD_GV_AIRSPD_VREF_1", 132.0),
            ];
            let snap = s(FSS_E175, &lampen);
            assert_eq!(snap.autopilot_master, Some(true));
            assert_eq!(snap.autopilot_heading, Some(true));
            assert_eq!(snap.autopilot_altitude, Some(true));
            assert_eq!(snap.autopilot_nav, Some(false));
            assert_eq!(snap.vref_kt, Some(132.0));
            let fremd = s(ASOBO, &lampen);
            assert_eq!(fremd.autopilot_master, Some(false));
            assert_eq!(fremd.vref_kt, None);
        }

        #[test]
        fn s4_062_a330_strobe_und_atc_schalter_vor_den_riskanten_simvars() {
            for (roh, want) in [(0.0, Some(2u8)), (1.0, Some(1)), (2.0, Some(0)), (3.0, None)] {
                assert_eq!(s(A330, &[("L:INI_STROBE_LIGHT_SWITCH", roh)]).strobe_state, want);
            }
            for (atc, want) in [(0.0, "STBY"), (1.0, "XPNDR"), (2.0, "XPNDR")] {
                let snap = s(A330, &[("L:INI_TCAS_STBY_STATE", atc), ("L:INI_tcas_mode_pedestal", 0.0)]);
                assert_eq!(snap.xpdr_mode_label.as_deref(), Some(want), "atc={atc}");
            }
            let riskant = feld_index("SEMIBODY LOADFACTOR Y");
            assert!(feld_index("L:INI_STROBE_LIGHT_SWITCH") < riskant);
            assert!(feld_index("L:INI_TCAS_STBY_STATE") < riskant);
        }

        #[test]
        fn s4_064_fbw_a32nx_parkbremse_apu_tcas_strobe_aus_lvars() {
            let lvars = s(
                A32NX,
                &[
                    ("L:A32NX_PARK_BRAKE_LEVER_POS", 1.0),
                    ("BRAKE PARKING POSITION", 0.0),
                    ("L:A32NX_OVHD_APU_MASTER_SW_PB_IS_ON", 1.0),
                    ("APU SWITCH", 0.0),
                    ("L:A32NX_SWITCH_TCAS_POSITION", 1.0),
                    ("TRANSPONDER STATE:1", 4.0),
                    ("L:LIGHTING_STROBE_0", 1.0),
                    ("LIGHT STROBE", 1.0),
                ],
            );
            assert!(lvars.parking_brake);
            assert_eq!(lvars.apu_switch, Some(true));
            assert_eq!(lvars.xpdr_mode_label.as_deref(), Some("TA"));
            assert_eq!(lvars.strobe_state, Some(1), "AUTO statt ON");
            let std = s(
                A32NX,
                &[
                    ("L:A32NX_PARK_BRAKE_LEVER_POS", 0.0),
                    ("BRAKE PARKING POSITION", 1.0),
                    ("APU SWITCH", 1.0),
                ],
            );
            assert!(!std.parking_brake, "Standard bewegte sich nicht");
            assert_eq!(std.apu_switch, Some(false));
        }

        #[test]
        fn s4_065_ini_fcu_hdg_dashed_1_nav_0_hdg() {
            let a380 = |dashed: f64, ap: f64| {
                let snap = s(A380, &[("L:INI_FCU_HDG_DASHED", dashed), ("L:INI_ap1_on", ap)]);
                (snap.autopilot_nav, snap.autopilot_heading)
            };
            assert_eq!(a380(1.0, 1.0), (Some(true), Some(false)));
            assert_eq!(a380(0.0, 1.0), (Some(false), Some(true)));
            assert_eq!(a380(1.0, 0.0), (Some(false), Some(false)), "nur mit eingerastetem AP");
            assert_eq!(a380(0.0, 0.0), (Some(false), Some(false)), "HDG ebenso nur mit AP");
        }

        #[test]
        fn s4_066_fenix_ap_aus_fcu_lampen_statt_standard() {
            let snap = s(
                FENIX,
                &[("L:I_FCU_AP2", 1.0), ("L:I_FCU_ATHR", 1.0), ("AUTOPILOT MASTER", 0.0)],
            );
            assert_eq!(snap.autopilot_master, Some(true));
            assert_eq!(snap.autothrottle_on, Some(true));
            let aus = s(FENIX, &[("L:I_FCU_AP1", 0.0), ("L:I_FCU_ATHR", 0.0)]);
            assert_eq!(aus.autopilot_master, Some(false));
            assert_eq!(aus.autothrottle_on, Some(false));
        }

        #[test]
        fn s4_067_bluebird_schalter_statt_lampen_kabinenlampe_nur_roh() {
            assert!(TELEMETRY_FIELDS
                .iter()
                .filter(|f| f.name.contains("B757") || f.name.contains("BBS"))
                .all(|f| !f.name.ends_with("_ON")));
            let snap = s(
                BBS_LTU,
                &[
                    ("L:B757_OVHD_BEACON_LIGHT", 1.0),
                    ("L:B757_OVHD_LOGO_BUTTON", 1.0),
                    ("L:B757_OVHD_WING_LIGHTS", 1.0),
                    ("L:B757_OVHD_NOSE_LANDING_LIGHT", 1.0),
                    ("L:B757_OVHD_APU_SWITCH", 1.0),
                    ("L:BBS_AUTOBRAKE_KNOB", 4.0),
                    ("L:B757_MCP_CMD_2_BUTTON", 1.0),
                    ("L:BBS757_PASS_SEAT_BELT_SIGNS_CABIN", 1.0),
                    ("L:AT_ARM_SWITCH", 1.0),
                ],
            );
            assert_eq!(snap.light_beacon, Some(true));
            assert_eq!(snap.light_logo, Some(true));
            assert_eq!(snap.light_wing, Some(true));
            assert_eq!(snap.light_landing, Some(true));
            assert_eq!(snap.apu_switch, Some(true));
            assert_eq!(snap.autobrake.as_deref(), Some("2"));
            assert_eq!(snap.autopilot_master, Some(true));
            // Kabinenlampe und A/T-ARM: nur roh, nicht gedeutet.
            assert_eq!(snap.autothrottle_on, None);
            let roh = snap.cockpit_rohwerte.unwrap().werte;
            assert_eq!(roh.get("L:BBS757_PASS_SEAT_BELT_SIGNS_CABIN"), Some(&1.0));
            assert_eq!(roh.get("L:AT_ARM_SWITCH"), Some(&1.0));
            let weitere = s(
                BBS_LTU,
                &[
                    ("L:B757_OVHD_STROBE", 1.0),
                    ("L:B757_OVHD_NAV_LIGHTS", 1.0),
                    ("L:B757_OVHD_LEFT_LANDING_LIGHT", 1.0),
                    ("L:B757_MCP_HOLD_2_BUTTON", 1.0),
                    ("L:B757_MCP_APP_BUTTON", 1.0),
                    ("L:B757_OVHD_NO_SMOKING_SWITCH", 2.0),
                ],
            );
            assert_eq!(weitere.light_strobe, Some(true));
            assert_eq!(weitere.light_nav, Some(true));
            assert_eq!(weitere.light_landing, Some(true));
            assert_eq!(weitere.autopilot_altitude, Some(true));
            assert_eq!(weitere.autopilot_approach, Some(true));
            assert_eq!(weitere.no_smoking_sign, Some(2));
            let rechts = s(BBS_LTU, &[("L:B757_OVHD_RIGHT_LANDING_LIGHT", 1.0)]);
            assert_eq!(rechts.light_landing, Some(true));
        }

        #[test]
        fn s4_068_a220_licht_lvars_nur_zur_gegenprobe() {
            let snap = s(
                A220,
                &[
                    ("L:A22X Beacon Lights", 1.0),
                    ("L:A22X Strobe Lights", 1.0),
                    ("L:A22X L Landing Lights", 1.0),
                    ("L:A22X Transponder Mode", 2.0),
                    ("LIGHT BEACON", 0.0),
                    ("LIGHT STROBE", 0.0),
                    ("LIGHT LANDING", 0.0),
                ],
            );
            assert_eq!(snap.light_beacon, Some(false));
            assert_eq!(snap.light_strobe, Some(false));
            assert_eq!(snap.light_landing, Some(false));
            let roh = snap.cockpit_rohwerte.unwrap().werte;
            assert_eq!(roh.get("L:A22X Beacon Lights"), Some(&1.0));
            assert_eq!(roh.get("L:A22X Transponder Mode"), Some(&2.0));
        }

        #[test]
        fn s4_088_fbw_wertetabellen_strobe_park_apu_tcas() {
            for (roh, want) in [(2.0, 0u8), (1.0, 1), (0.0, 2)] {
                assert_eq!(s(A32NX, &[("L:LIGHTING_STROBE_0", roh)]).strobe_state, Some(want));
            }
            assert!(s(A32NX, &[("L:A32NX_PARK_BRAKE_LEVER_POS", 1.0)]).parking_brake);
            assert_eq!(s(A32NX, &[("L:A32NX_OVHD_APU_MASTER_SW_PB_IS_ON", 1.0)]).apu_switch, Some(true));
            assert!(!s(A32NX, &[("L:A32NX_PARK_BRAKE_LEVER_POS", 0.0), ("BRAKE PARKING POSITION", 1.0)]).parking_brake);
            assert_eq!(s(A32NX, &[("L:A32NX_OVHD_APU_MASTER_SW_PB_IS_ON", 0.0), ("APU SWITCH", 1.0)]).apu_switch, Some(false));
            for (tcas, want) in [(0.0, "ALT"), (1.0, "TA"), (2.0, "TA-RA")] {
                let snap = s(
                    A32NX,
                    &[("L:A32NX_SWITCH_TCAS_POSITION", tcas), ("TRANSPONDER STATE:1", 4.0)],
                );
                assert_eq!(snap.xpdr_mode_label.as_deref(), Some(want));
            }
        }

        #[test]
        fn s4_089_fenix_heading_dashed_1_nav_0_hdg() {
            let snap = s(FENIX, &[("L:I_FCU_AP1", 1.0), ("L:B_FCU_HEADING_DASHED", 1.0)]);
            assert_eq!((snap.autopilot_nav, snap.autopilot_heading), (Some(true), Some(false)));
            let snap = s(FENIX, &[("L:I_FCU_AP1", 1.0), ("L:B_FCU_HEADING_DASHED", 0.0)]);
            assert_eq!((snap.autopilot_nav, snap.autopilot_heading), (Some(false), Some(true)));
        }

        #[test]
        fn s4_091_fenix_overrides_ohne_schalter_immer() {
            // Kein Opt-in mehr: ein frischer Snapshot nutzt die LVars sofort.
            let snap = s(
                FENIX,
                &[("L:S_OH_EXT_LT_LANDING_L", 2.0), ("L:S_OH_EXT_LT_WING", 1.0), ("LIGHT LANDING", 0.0)],
            );
            assert_eq!(snap.light_landing, Some(true));
            assert_eq!(snap.light_wing, Some(true));
            for title in ["FenixA319 IAE", "FenixA321 NEO LR"] {
                let snap = s((title, ""), &[("L:S_OH_EXT_LT_WING", 1.0)]);
                assert_eq!(snap.light_wing, Some(true), "{title}");
            }
        }

        #[test]
        fn s4_092_profil_ueber_den_cfg_pfad() {
            let ohne = s(PMDG737, &[]);
            assert_eq!(ohne.aircraft_profile, AircraftProfile::Default);
            let mit = runde3(PMDG737.0, PMDG737.1, Some(PFAD_738), &[]);
            assert_eq!(mit.aircraft_profile, AircraftProfile::Pmdg737);
            let a380 = runde3("A380 Livery", "", Some(PFAD_INI_A380), &[]);
            assert_eq!(a380.aircraft_profile, AircraftProfile::IniA380);
        }

        #[test]
        fn s4_094_standard_gurt_erst_nach_zweimal_an() {
            let folge = anschnall_folge(
                BARON.0,
                BARON.1,
                &[(STD_GURT, 0.0), (STD_GURT, 1.0), (STD_GURT, 0.0), (STD_GURT, 1.0), (STD_GURT, 1.0), (STD_GURT, 0.0)],
            );
            assert_eq!(folge, vec![None, None, None, None, Some(2), Some(0)]);
            // Gleiche Sperre fuer die ungemessene BlueBird-LVar.
            let bbs = anschnall_folge(
                BBS_LTU.0,
                BBS_LTU.1,
                &[("L:B757_OVHD_SEATBELTS_SWITCH", 0.0), ("L:B757_OVHD_SEATBELTS_SWITCH", 2.0), ("L:B757_OVHD_SEATBELTS_SWITCH", 2.0)],
            );
            assert_eq!(bbs, vec![None, None, Some(2)]);
            // Profil mit eigener Quelle: sofort gueltig.
            let fenix = anschnall_folge(FENIX.0, FENIX.1, &[("L:S_OH_SIGNS", 0.0)]);
            assert_eq!(fenix, vec![Some(0)]);
        }

        fn a380_ab(level: f64, b: &[(&str, f64)]) -> Option<String> {
            mit_b(A380, &[("L:INI_AUTOBRAKE_LEVEL", level)], b).autobrake
        }

        #[test]
        fn s4_095_a380_autobrake_knopf() {
            for (k, want) in [(0.0, "DISARM"), (1.0, "BTV"), (2.0, "LO"), (3.0, "L2"), (4.0, "L3"), (5.0, "HI")] {
                let got = a380_ab(9.0, &[("AIRLINER_MIP_LG_ABRK_KNOB", k)]);
                assert_eq!(got.as_deref(), Some(want), "Knopf {k}");
            }
            assert_eq!(a380_ab(9.0, &[("AIRLINER_MIP_LG_ABRK_RTO", 1.0)]).as_deref(), Some("RTO"));
        }

        #[test]
        fn s4_096_a380_rto_taste_klemmt_knopfstufe_hat_vorrang() {
            let l2 = a380_ab(9.0, &[("AIRLINER_MIP_LG_ABRK_KNOB", 3.0), ("AIRLINER_MIP_LG_ABRK_RTO", 1.0)]);
            assert_eq!(l2.as_deref(), Some("L2"));
            let rto = a380_ab(9.0, &[("AIRLINER_MIP_LG_ABRK_KNOB", 0.0), ("AIRLINER_MIP_LG_ABRK_RTO", 1.0)]);
            assert_eq!(rto.as_deref(), Some("RTO"));
        }

        #[test]
        fn s4_097_a380_scharfer_zustand_aus_dem_level() {
            for (lv, want) in [(1.0, "BTV"), (4.0, "RTO"), (5.0, "LO"), (6.0, "L2"), (7.0, "L3"), (8.0, "HI")] {
                // Knopf steht woanders — das Level gewinnt.
                let got = a380_ab(lv, &[("AIRLINER_MIP_LG_ABRK_KNOB", 0.0), ("AIRLINER_MIP_LG_ABRK_RTO", 1.0)]);
                assert_eq!(got.as_deref(), Some(want), "Level {lv}");
            }
            // Level 0 = DISARM nur mit Knopf DISARM; Knopf auf Stufe gilt.
            assert_eq!(a380_ab(0.0, &[("AIRLINER_MIP_LG_ABRK_KNOB", 0.0)]).as_deref(), Some("DISARM"));
            assert_eq!(a380_ab(0.0, &[("AIRLINER_MIP_LG_ABRK_KNOB", 3.0)]).as_deref(), Some("L2"));
            // Ausserhalb der Rastung (Toleranz 0,25) zaehlt das Level nicht.
            assert_eq!(a380_ab(5.3, &[("AIRLINER_MIP_LG_ABRK_KNOB", 4.0)]).as_deref(), Some("L3"));
        }

        #[test]
        fn s4_098_a346_hebel_0_oben_sonst_unten() {
            let g = |roh: f64| s(A346, &[("L:AB_MPL_LANDING_GEAR_SELECTOR_LEVER", roh)]).gear_position;
            assert_eq!(g(0.0), 0.0);
            assert_eq!(g(1.0), 1.0);
            assert_eq!(g(0.5), 1.0);
            assert_eq!(g(2.0), 1.0);
        }

        #[test]
        fn s4_100_null_ist_eine_stellung_unbelegtes_als_raute() {
            assert_eq!(s(A220, &[("L:A22X Autobrake", 0.0)]).autobrake.as_deref(), Some("RTO"));
            assert_eq!(s(MD11, &[("L:MD11_CTR_AUTOBRAKE_SW", 0.0)]).autobrake.as_deref(), Some("T.O."));
            assert_eq!(s(A220, &[("L:A22X Autobrake", 9.0)]).autobrake.as_deref(), Some("#9"));
            assert_eq!(enum_label_mit_null(-1.0, A220_AUTOBRAKE).as_deref(), Some("#-1"));
        }

        #[test]
        fn s4_101_autobrake_tabellen_je_muster() {
            let pruefe = |m: (&str, &str), name: &str, tabelle: &[&str]| {
                for (i, want) in tabelle.iter().enumerate() {
                    let got = s(m, &[(name, i as f64)]).autobrake;
                    assert_eq!(got.as_deref(), Some(*want), "{} {name}={i}", m.0);
                }
            };
            pruefe(A220, "L:A22X Autobrake", &["RTO", "OFF", "LO", "MED", "HI"]);
            pruefe(MD11, "L:MD11_CTR_AUTOBRAKE_SW", &["T.O.", "OFF", "MIN", "MED", "MAX"]);
            pruefe(
                FBW_A380X,
                "L:A32NX_AUTOBRAKES_ARMED_MODE",
                &["DISARM", "BTV", "LOW", "L2", "L3", "HIGH", "RTO"],
            );
            pruefe(FSS_E190, "L:FSS_EXX_AUTOBRAKE", &["RTO", "OFF", "LO", "MED", "HI"]);
            pruefe(
                BBS_LTU,
                "L:BBS_AUTOBRAKE_KNOB",
                &["RTO", "OFF", "DISARM", "1", "2", "3", "4", "MAX"],
            );
        }

        #[test]
        fn s4_102_bluebird_schild_nur_auf_der_raste() {
            assert_eq!(bbs757_schild(1.2), Some(1));
            assert_eq!(bbs757_schild(1.3), None);
            assert_eq!(bbs757_schild(3.0), None);
            assert_eq!(bbs757_schild(-0.2), Some(0));
            let snap = s(BBS_LTU, &[("L:B757_OVHD_NO_SMOKING_SWITCH", 1.5)]);
            assert_eq!(snap.no_smoking_sign, None, "kein erfundenes OFF");
        }

        #[test]
        fn s4_103_airbus_transponder_vokabular() {
            assert_eq!(airbus_xpdr_mode_label(0.0, 2.0).as_deref(), Some("STBY"));
            for atc in [1.0, 2.0] {
                assert_eq!(airbus_xpdr_mode_label(atc, 0.0).as_deref(), Some("XPNDR"));
                assert_eq!(airbus_xpdr_mode_label(atc, 1.0).as_deref(), Some("TA"));
                assert_eq!(airbus_xpdr_mode_label(atc, 2.0).as_deref(), Some("TA-RA"));
            }
            assert_eq!(airbus_xpdr_mode_label(3.0, 0.0), None);
            assert_eq!(airbus_xpdr_mode_label(1.0, 3.0), None);
            let a346 = s(A346, &[("L:AB_PDS_XPDR_STBY_AUTO_ON", 2.0), ("L:AB_PDS_XPDR_STBY_TA_TARA", 1.0)]);
            assert_eq!(a346.xpdr_mode_label.as_deref(), Some("TA"));
        }

        #[test]
        fn s4_105_zehner_raster_mit_25_prozent_toleranz() {
            assert_eq!(pmdg_lvar_raste(12.4, 10.0), Some(1));
            assert_eq!(pmdg_lvar_raste(12.6, 10.0), None, "mitten im Weg");
            assert_eq!(pmdg_lvar_raste(7.6, 10.0), Some(1));
            assert_eq!(pmdg_lvar_raste(7.4, 10.0), None, "auch unterhalb der Raste");
            assert_eq!(pmdg_lvar_raste(200.0, 10.0), Some(20));
            assert_eq!(pmdg_lvar_raste(210.0, 10.0), None, "hoechstens Index 20");
            assert_eq!(lvar_raste_0_10_20(20.0), Some(2));
            assert_eq!(lvar_raste_0_10_20(30.0), None, "nur OFF/AUTO/ON");
            assert_eq!(lvar_raste_zehner(30.0), Some(3));
        }

        #[test]
        fn s4_106_ini_on_auto_off_gespiegelt() {
            assert_eq!(ini_on_auto_off_gespiegelt(0.0), Some(2));
            assert_eq!(ini_on_auto_off_gespiegelt(1.0), Some(1));
            assert_eq!(ini_on_auto_off_gespiegelt(2.0), Some(0));
            assert_eq!(ini_on_auto_off_gespiegelt(1.2), Some(1));
            assert_eq!(ini_on_auto_off_gespiegelt(1.3), None);
            assert_eq!(ini_on_auto_off_gespiegelt(3.0), None);
        }

        #[test]
        fn s4_107_fbw_fma_tabellen() {
            let lat = [
                (10, "HDG"), (11, "TRACK"), (20, "NAV"), (30, "LOC*"), (31, "LOC"), (32, "LAND"),
                (33, "FLARE"), (34, "ROLLOUT"), (40, "RWY"), (41, "RWY TRK"), (50, "GA TRK"),
            ];
            for (n, want) in lat {
                assert_eq!(fbw_fma_lateral_label(n).as_deref(), Some(want), "lateral {n}");
            }
            let vert = [
                (10, "ALT"), (11, "ALT*"), (12, "OP CLB"), (13, "OP DES"), (14, "VS"), (15, "FPA"),
                (20, "ALT CST"), (21, "ALT CST*"), (22, "CLB"), (23, "DES"), (24, "FINAL"),
                (30, "G/S*"), (31, "G/S"), (32, "LAND"), (33, "FLARE"), (34, "ROLLOUT"),
                (40, "SRS"), (41, "SRS GA"), (50, "TCAS"),
            ];
            for (n, want) in vert {
                assert_eq!(fbw_fma_vertical_label(n).as_deref(), Some(want), "vertikal {n}");
            }
            assert_eq!(fbw_fma_lateral_label(0), None);
            assert_eq!(fbw_fma_vertical_label(0), None);
            assert_eq!(fbw_fma_lateral_label(12).as_deref(), Some("#12"));
            assert_eq!(fbw_fma_vertical_label(60).as_deref(), Some("#60"));
        }

        #[test]
        fn s4_108_fbw_autothrust_mode_tabelle() {
            let want = [
                "MAN TOGA", "MAN GA SOFT", "MAN FLX", "MAN DTO", "MAN MCT", "MAN THR", "SPEED",
                "MACH", "THR MCT", "THR CLB", "THR LVR", "THR IDLE", "A.FLOOR", "TOGA LK",
            ];
            for (i, w) in want.iter().enumerate() {
                assert_eq!(fbw_fma_thrust_label(i as i32 + 1).as_deref(), Some(*w));
            }
            assert_eq!(fbw_fma_thrust_label(0), None);
            assert_eq!(fbw_fma_thrust_label(15).as_deref(), Some("#15"));
        }

        #[test]
        fn s4_110_null_frequenz_und_null_v_speed_sind_none() {
            let snap = s(
                ASOBO,
                &[("NAV ACTIVE FREQUENCY:1", 0.0), ("COM ACTIVE FREQUENCY:2", 121.5)],
            );
            assert_eq!(snap.nav1_mhz, None);
            assert_eq!(snap.com2_mhz, Some(121.5));
            assert_eq!(s(A350, &[("L:INI_VLS_SPEED", 0.0)]).vls_kt, None);
            assert_eq!(s(A350, &[("L:INI_VLS_SPEED", 128.0)]).vls_kt, Some(128.0));
            assert_eq!(s(A350, &[("L:INI_FLEX_TEMPERATURE", 0.0)]).flex_temp_c, None);
            let null = s(ASOBO, &[]);
            assert_eq!((null.com1_mhz, null.com2_mhz, null.nav2_mhz), (None, None, None));
            let ini0 = s(A350, &[("L:INI_V1", 0.0), ("L:INI_VR", 0.0), ("L:INI_V2", 0.0), ("L:INI_VAPP_SPEED", 0.0)]);
            assert_eq!((ini0.v1_kt, ini0.vr_kt, ini0.v2_kt, ini0.vapp_kt), (None, None, None, None));
        }

        #[test]
        fn s4_111_a346_fwc_phasen_tabelle() {
            let want = [
                "ELEC PWR", "FIRST ENG STARTED", "FIRST ENG TO T/O POWER", "80 KT (T/O)",
                "LIFT OFF", "1500 FT", "800 FT", "TOUCHDOWN", "80 KT (ROLLOUT)", "5 MIN AFTER",
            ];
            for (i, w) in want.iter().enumerate() {
                let snap = s(A346, &[("L:TLS_FLIGHT_PHASE", i as f64 + 1.0)]);
                assert_eq!(snap.flight_phase_aircraft.as_deref(), Some(*w), "Phase {}", i + 1);
            }
            assert_eq!(s(A346, &[("L:TLS_FLIGHT_PHASE", 0.0)]).flight_phase_aircraft, None);
            assert_eq!(a346_fwc_phase_label(11).as_deref(), Some("#11"));
        }

        #[test]
        fn s4_114_a220_klappenhebel_ersetzt_flaps_handle_percent() {
            let snap = s(A220, &[("L:A22X Flap Lever", 5.0), ("FLAPS HANDLE PERCENT", 0.4)]);
            assert_eq!(snap.flaps_position, 1.0, "Stufe 5 = voll, nicht 40 %");
            let fremd = s(ASOBO, &[("L:A22X Flap Lever", 5.0), ("FLAPS HANDLE PERCENT", 0.4)]);
            assert_eq!(fremd.flaps_position, 0.4);
        }

        #[test]
        fn s4_115_fbw_a380x_erkennung_titel_icao_pfad() {
            let ab = |m: (&str, &str), pfad: Option<&str>| {
                runde3(m.0, m.1, pfad, &[("L:A32NX_AUTOBRAKES_ARMED_MODE", 1.0)]).autobrake
            };
            // A380X-Tabelle: 1 = BTV; A32NX-Tabelle: 1 = LO.
            assert_eq!(ab(FBW_A380X, None).as_deref(), Some("BTV"), "Titel");
            assert_eq!(ab(("FlyByWire Emirates A6-EDA", "A388"), None).as_deref(), Some("BTV"), "ICAO A388");
            assert_eq!(ab(("FlyByWire A32NX", ""), Some(PFAD_FBW_A380X)).as_deref(), Some("BTV"), "Pfad");
            // Rest-Pfad unter A32NX-Titel mit ausdruecklicher ICAO: A32NX.
            assert_eq!(ab(A32NX, Some(PFAD_FBW_A380X)).as_deref(), Some("LO"));
            assert_eq!(ab(A32NX, None).as_deref(), Some("LO"));
            assert_eq!(ab(("FlyByWire A380 Emirates", "A20N"), None).as_deref(), Some("BTV"), "nur Titel");
        }

        #[test]
        fn s4_116_headwind_a339_landet_im_fbw_profil() {
            // Headwind bedient die Standard-Gurt-SimVar, der A32NX nicht.
            let gurt = |m: (&str, &str), pfad: Option<&str>| {
                let snap = runde3(m.0, m.1, pfad, &[(STD_GURT, 1.0)]);
                assert_eq!(snap.aircraft_profile, AircraftProfile::FbwA32nx, "{}", m.0);
                snap.seatbelts_sign
            };
            assert_eq!(gurt(HEADWIND, None), Some(2), "Titel");
            assert_eq!(gurt(("FlyByWire A330 Livery", "A339"), None), Some(2), "ICAO");
            assert_eq!(
                gurt(("FlyByWire A330 Livery", "A330"), Some(r"C:\Community\headwind-a339\aircraft.cfg")),
                Some(2),
                "Pfad"
            );
            assert_eq!(gurt(("FlyByWire A330 Livery", "A330"), None), None, "kein Marker");
        }

        #[test]
        fn s4_117_overrides_nur_fuer_den_gemessenen_a32nx() {
            let w = [
                ("L:LIGHTING_STROBE_0", 0.0),
                ("L:A32NX_OVHD_APU_MASTER_SW_PB_IS_ON", 1.0),
                ("APU SWITCH", 0.0),
            ];
            let a32nx = s(A32NX, &w);
            assert_eq!(a32nx.strobe_state, Some(2));
            assert_eq!(a32nx.apu_switch, Some(true));
            for m in [FBW_A380X, HEADWIND] {
                let snap = s(m, &w);
                assert_eq!(snap.strobe_state, None, "{}", m.0);
                assert_eq!(snap.apu_switch, Some(false), "{}", m.0);
            }
        }

        #[test]
        fn s4_118_standard_rueckfall_nur_wo_bedient() {
            let gurt = |m: (&str, &str)| s(m, &[(STD_GURT, 1.0)]).seatbelts_sign;
            for m in [ASOBO, FBW_A380X, HEADWIND] {
                assert_eq!(gurt(m), Some(2), "{}", m.0);
            }
            assert_eq!(gurt(A32NX), None);
            // A380 bedient die SimVar gemessen nicht: eigene LVar auf OFF,
            // Standard AN — es zaehlt die LVar.
            let a380 = s(A380, &[(STD_GURT, 1.0), ("L:INI_SEATBELTS_SWITCH", 2.0)]);
            assert_eq!(a380.seatbelts_sign, Some(0));
            let xpdr = |m: (&str, &str), w: &[(&str, f64)]| s(m, w).xpdr_mode_label;
            for m in [ASOBO, FBW_A380X, FSS_E190, A380] {
                assert_eq!(xpdr(m, &[("TRANSPONDER STATE:1", 4.0)]).as_deref(), Some("ALT"), "{}", m.0);
            }
            // A220: ALT, aber nie ein erfundenes TA/TA-RA.
            assert_eq!(xpdr(A220, &[("TRANSPONDER STATE:1", 4.0)]).as_deref(), Some("ALT"));
            // A330: Rueckfall, wenn die Wahlschalter kein Label ergeben.
            assert_eq!(
                xpdr(A330, &[("L:INI_TCAS_STBY_STATE", 5.0), ("TRANSPONDER STATE:1", 4.0)]).as_deref(),
                Some("ALT")
            );
            // Nicht bedient: kein Rueckfall.
            assert_eq!(xpdr(MD11, &[("L:md11_ped_xpndr_mode_kb", 9.0), ("TRANSPONDER STATE:1", 4.0)]), None);
        }

        #[test]
        fn s4_119_fsl_keine_zweiskalen_deutung() {
            let ap = |v: f64| s(FSL, &[("L:VC_GSLD_FCU_AP2_Brt_Lt", v)]).autopilot_master;
            assert_eq!(ap(0.8), Some(false), "Rest-Glimmen ist kein AP");
            assert_eq!(ap(1.0), Some(false));
            assert_eq!(ap(50.0), Some(true));
        }

        #[test]
        fn s4_120_fsl_triebwerk_aus_master_ab_15() {
            let n = |v: f64| s(FSL, &[("L:VC_PED_ENG_1_MSTR_Switch", v)]).engines_running;
            assert_eq!(n(14.9), 0);
            assert_eq!(n(15.0), 1);
            assert_eq!(n(20.0), 1);
        }

        #[test]
        fn s4_121_phenom_knopf_ueber_halb_und_cold_and_dark() {
            let n = |k: f64| {
                s(
                    PHENOM,
                    &[("L:FSR_300E_ENGINE1_KNOB_POS", k), ("GENERAL ENG COMBUSTION EX1:1", 1.0)],
                )
                .engines_running
            };
            assert_eq!(n(0.5), 0, "Cold&Dark: Standard liefert faelschlich > 0");
            assert_eq!(n(0.6), 1);
            // Ohne Profil gilt der Standard weiter.
            let std = s(BARON, &[("L:FSR_300E_ENGINE1_KNOB_POS", 0.0), ("GENERAL ENG COMBUSTION:1", 1.0)]);
            assert_eq!(std.engines_running, 1);
        }

        #[test]
        fn s4_123_keine_null_eins_skala_fuer_n1() {
            for roh in [0.1, 0.4, 1.0, 1.5] {
                let snap = s(("Pilatus PC-12 Fly7", "PC12"), &[("TURB ENG N1:1", roh)]);
                assert_eq!(snap.engines_running, 0, "Windmuehle {roh} %");
            }
        }

        #[test]
        fn s4_127_payload_ist_zfw_minus_oew() {
            let snap = s(
                ASOBO,
                &[
                    ("TOTAL WEIGHT", 150_000.0),
                    ("FUEL TOTAL QUANTITY WEIGHT", 30_000.0),
                    ("EMPTY WEIGHT", 90_000.0),
                ],
            );
            let pl = snap.payload_kg.unwrap();
            assert!((pl - 30_000.0 * 0.453_592_37).abs() < 1.0, "payload {pl}");
            let schwer = s(
                ASOBO,
                &[
                    ("TOTAL WEIGHT", 150_000.0),
                    ("FUEL TOTAL QUANTITY WEIGHT", 30_000.0),
                    ("EMPTY WEIGHT", 125_000.0),
                ],
            );
            assert_eq!(schwer.payload_kg, None, "OEW ueber ZFW");
        }

        #[test]
        fn s4_129_transponder_code_je_quelle() {
            // 0x2532 BCD = 9522 dezimal.
            assert_eq!(s(FENIX, &[("TRANSPONDER CODE:1", 9_522.0)]).transponder_code, Some(2_532));
            assert_eq!(s(A32NX, &[("L:A32NX_TRANSPONDER_CODE", 9_999.0)]).transponder_code, Some(7_777));
            assert_eq!(s(ASOBO, &[("TRANSPONDER CODE:1", 9_522.0)]).transponder_code, Some(2_532));
            assert_eq!(s(ASOBO, &[("TRANSPONDER CODE:1", 0.0)]).transponder_code, None);
        }

        #[test]
        fn s4_130_ohne_profil_standard_ap_simvars() {
            let snap = s(
                BARON,
                &[
                    ("AUTOPILOT MASTER", 1.0),
                    ("AUTOPILOT HEADING LOCK", 1.0),
                    ("AUTOPILOT NAV1 LOCK", 0.0),
                    ("AUTOPILOT ALTITUDE LOCK", 1.0),
                    ("AUTOPILOT APPROACH HOLD", 0.0),
                    ("L:A32NX_AUTOPILOT_LOC_MODE_ACTIVE", 1.0),
                ],
            );
            assert_eq!(snap.autopilot_master, Some(true));
            assert_eq!(snap.autopilot_heading, Some(true));
            assert_eq!(snap.autopilot_nav, Some(false));
            assert_eq!(snap.autopilot_altitude, Some(true));
            assert_eq!(snap.autopilot_approach, Some(false));
        }

        #[test]
        fn s4_131_fbw_ap_jede_quelle_genuegt() {
            for name in ["L:A32NX_AUTOPILOT_ACTIVE", "L:A32NX_AUTOPILOT_1_ACTIVE", "L:A32NX_AUTOPILOT_2_ACTIVE", "AUTOPILOT MASTER"] {
                assert_eq!(s(A32NX, &[(name, 1.0)]).autopilot_master, Some(true), "{name}");
            }
            let std = s(A32NX, &[("AUTOPILOT HEADING LOCK", 1.0), ("AUTOPILOT APPROACH HOLD", 1.0)]);
            assert_eq!(std.autopilot_heading, Some(true));
            assert_eq!(std.autopilot_approach, Some(true));
            let lvar = s(A32NX, &[("L:A32NX_AUTOPILOT_ALTITUDE_HOLD_MODE", 1.0)]);
            assert_eq!(lvar.autopilot_altitude, Some(true));
        }

        #[test]
        fn s4_132_md11_master_aus_ap_state_submodi_nur_standard() {
            assert_eq!(s(MD11, &[("L:MD11_AP_STATE", 0.4)]).autopilot_master, Some(false));
            assert_eq!(s(MD11, &[("AUTOPILOT MASTER", 1.0)]).autopilot_master, Some(true));
            let snap = s(MD11, &[("L:MD11_AP_STATE", 3.0)]);
            // Nie an gewesen = unbekannt (Modi setzt der MD-11 nicht).
            assert_eq!(snap.autopilot_heading, None);
            assert_eq!(snap.autopilot_nav, None);
            assert_eq!(s(MD11, &[("AUTOPILOT NAV1 LOCK", 1.0)]).autopilot_nav, Some(true));
        }

        #[test]
        fn s4_133_fenix_ap_wahrheitstabelle() {
            // Das gestrichelte V/S-Fenster ist kein Beleg fuer ALT.
            assert_ne!(
                s(FENIX, &[("L:I_FCU_AP1", 1.0), ("L:B_FCU_VERTICALSPEED_DASHED", 1.0)]).autopilot_altitude,
                Some(true)
            );
            let f = |w: &[(&str, f64)]| {
                let snap = s(FENIX, w);
                (
                    snap.autopilot_master.unwrap(),
                    snap.autopilot_heading.unwrap(),
                    snap.autopilot_nav.unwrap(),
                    snap.autopilot_approach.unwrap(),
                    snap.autopilot_altitude,
                )
            };
            // AP + gestrichelt + APPR: kein NAV (Anflug), kein HDG.
            assert_eq!(
                f(&[("L:I_FCU_AP1", 1.0), ("L:B_FCU_HEADING_DASHED", 1.0), ("L:I_FCU_APPR", 1.0)]),
                (true, false, false, true, None)
            );
            // Ohne AP: Lampen-Deutung greift nicht.
            assert_eq!(f(&[("L:B_FCU_HEADING_DASHED", 0.0)]), (false, false, false, false, None));
            // Standard per ODER; ALT nur aus dem Standard, vorher unbekannt.
            assert_eq!(
                f(&[("AUTOPILOT HEADING LOCK", 1.0), ("AUTOPILOT ALTITUDE LOCK", 1.0)]),
                (false, true, false, false, Some(true))
            );
        }

        #[test]
        fn s4_134_a346_lampen_master_und_anflug() {
            let snap = s(A346, &[("L:AB_AP_AP1_LIGHT_ON", 1.0), ("L:AB_AP_APPR_LIGHT_ON", 1.0)]);
            assert_eq!(snap.autopilot_master, Some(true));
            assert_eq!(snap.autopilot_approach, Some(true));
            assert_eq!(snap.autopilot_heading, Some(false));
            assert_eq!(snap.autopilot_nav, Some(false));
            assert_eq!(snap.autopilot_altitude, None, "Lampe noch nie an");
            assert_eq!(s(A346, &[("AUTOPILOT HEADING LOCK", 1.0)]).autopilot_heading, Some(true));
        }

        #[test]
        fn s4_135_a350_und_a380_aus_ini_leds() {
            for m in [A350, A380] {
                let snap = s(m, &[("L:INI_ap1_on", 1.0), ("L:INI_MCU_LOC_LIGHT", 1.0)]);
                assert_eq!(snap.autopilot_master, Some(true), "{}", m.0);
                assert_eq!(snap.autopilot_approach, Some(true), "{}", m.0);
            }
            // A380: NAV aus dem gestrichelten HDG-Fenster, ALT aus der Lampe
            // (der Standard passte in der Einzelmessung, in 33 Fluegen aber nicht).
            let snap = s(A380, &[("L:INI_ap1_on", 1.0), ("L:INI_FCU_HDG_DASHED", 1.0), ("L:INI_LEVEL_OFF_LIGHT", 1.0)]);
            assert_eq!(snap.autopilot_nav, Some(true));
            assert_eq!(snap.autopilot_altitude, Some(true));
            // A350: das HDG-Fenster zaehlt nicht, `INI_ROLL_MODE` schon.
            let a350 = s(A350, &[("L:INI_ap1_on", 1.0), ("L:INI_FCU_HDG_DASHED", 1.0)]);
            assert_eq!((a350.autopilot_heading, a350.autopilot_nav), (None, None), "Quelle lebt nicht: unbekannt");
            for (roh, hdg, nav, text) in [
                (1.0, false, true, Some("NAV")),
                (2.0, true, false, Some("HDG")),
                (11.0, true, false, Some("TRK")),
                (33.0, false, false, None),
            ] {
                let a = s(A350, &[("L:INI_ap1_on", 1.0), ("L:INI_ROLL_MODE", roh)]);
                assert_eq!((a.autopilot_heading, a.autopilot_nav), (Some(hdg), Some(nav)), "roh={roh}");
                assert_eq!(a.fma_lateral_mode.as_deref(), text);
            }
            // Ohne Autopilot kein Modus (nur Flight Director).
            let fd = s(A350, &[("L:INI_ROLL_MODE", 1.0)]);
            assert_eq!(fd.autopilot_nav, Some(false));
            assert_eq!(s(A350, &[("L:INI_PITCH_MODE", 12.0)]).fma_vertical_mode.as_deref(), Some("ALT"));
        }

        /// 23.12.2026: iniBuilds A330 sowie A320neo V2/A321LR (laufen als
        /// `Default`) aus den Familien-LVars.
        #[test]
        fn ini_a330_und_a32x_modi_und_lampen() {
            const A321LR: (&str, &str) = ("A321", "A20N");
            for m in [A330, A321LR] {
                let modi = |w: &[(&str, f64)]| {
                    let x = s(m, w);
                    (x.autopilot_master, x.autopilot_heading, x.autopilot_nav, x.autopilot_approach)
                };
                let (t, f) = (Some(true), Some(false));
                assert_eq!(modi(&[("L:INI_ap2_on", 1.0), ("L:INI_FCU_HDG_DASHED", 1.0)]), (t, f, t, f), "{}", m.0);
                // Nie gestrichelt gesehen: AP an darf nicht „HDG“ heissen.
                assert_ne!(modi(&[("L:INI_ap1_on", 1.0)]).1, t, "{}", m.0);
                let x = s(m, &[("L:INI_FCU_HDG_DASHED", 1.0), ("L:INI_ATHR_LIGHT", 1.0), ("L:INI_MASTER_CAUTION_CAPT_TOP", 1.0), ("L:INI_MASTER_WARNING_CAPT_TOP", 1.0)]);
                assert_eq!((x.autothrottle_on, x.master_caution, x.master_warning), (t, t, t), "{}", m.0);
            }
            let x = s(A321LR, &[("L:INI_ap1_on", 1.0), ("L:INI_FCU_HDG_DASHED", 1.0), ("L:INI_LOCALIZER_BUTTON", 1.0)]);
            assert_eq!((x.autopilot_approach, x.autopilot_nav), (Some(true), Some(false)));
            let x = s(("A300 Freighter (PW)", "A300"), &[("L:INI_ENG2_ANTI_ICE", 1.0), ("L:INI_WING_ANTI_ICE", 1.0)]);
            assert_eq!((x.engine_anti_ice, x.wing_anti_ice), (Some(true), Some(true)));
            // APU: Schalter statt des haengenden Standards.
            assert_eq!(s(A321LR, &[("L:INI_FCU_HDG_DASHED", 1.0), ("APU SWITCH", 1.0)]).apu_switch, Some(false));
            assert_eq!(s(A321LR, &[("APU SWITCH", 1.0)]).apu_switch, Some(true), "anderes A32x: Standard bleibt");
            // Pruefbefund: AP im HDG-Modus, NAV noch nie gewaehlt — unbekannt, nicht aus.
            let x = s(A321LR, &[("L:INI_ap1_on", 1.0)]);
            assert_eq!((x.autopilot_master, x.autopilot_heading, x.autopilot_nav), (Some(true), None, None));
            // Verlauf: einmal gestrichelt gesehen, danach heisst 0 „HDG“.
            let mut sperre = StandardAnschnallSperre::offen();
            let mut hdg = |dash: f64| {
                let mut t = Telemetry { title: "A330-300 (RR)".into(), ..Default::default() };
                t.a350_ap1_on = 1.0;
                t.ini_fcu_hdg_dashed = dash;
                telemetry_to_snapshot_gesperrt(t, Simulator::Msfs2024, None, &mut sperre).autopilot_heading
            };
            assert_eq!((hdg(0.0), hdg(1.0), hdg(0.0)), (None, Some(false), Some(true)));
        }

        /// 23.12.2026: BlueBird 757 und FSS — erst ab einmal AN.
        #[test]
        fn warnlampen_bluebird_und_fss() {
            for (m, c, w) in [
                (("BlueBird 757-200 RR LTU D-AMUZ", "B752"), "L:BBS_CA_MASTER_CAUTION", "L:BBS_CA_MASTER_WARNING"),
                (FSS_E190, "L:FSS_EXX_MASTER_CAUT", "L:FSS_EXX_MASTER_WARN"),
            ] {
                let aus = s(m, &[]);
                assert_eq!((aus.master_caution, aus.master_warning), (None, None), "{}", m.0);
                assert_eq!(s(m, &[(c, 1.0)]).master_caution, Some(true));
                assert_eq!(s(m, &[(w, 1.0)]).master_warning, Some(true));
            }
            assert_eq!(s(FSS_E190, &[]).no_smoking_sign, None);
            assert_eq!(s(FSS_E190, &[("L:FSS_EXX_SIGNLIGHT_NOSMOKING", 1.0)]).no_smoking_sign, Some(2));
        }

        /// A350 PROBE/WINDOW HEAT: AUTO heizt mit laufendem Triebwerk.
        #[test]
        fn a350_pitot_auto_und_an() {
            assert_eq!(s(A350, &[]).pitot_heat, Some(false));
            assert_eq!(s(A350, &[("L:INI_PROBE_WINDOW_HEAT1_STATE", 1.0)]).pitot_heat, Some(true));
            assert_eq!(s(A350, &[("GENERAL ENG COMBUSTION:1", 1.0)]).pitot_heat, Some(true));
        }

        #[test]
        fn s4_136_ifly_cmd_leds_und_standard_oder() {
            let snap = s(IFLY, &[("L:VC_CMD_B_SW_LIGHT_VAL", 1.0)]);
            assert_eq!(snap.autopilot_master, Some(true));
            assert_eq!(snap.autopilot_heading, Some(false));
            assert_eq!(snap.autopilot_approach, Some(false));
            assert_eq!(s(IFLY, &[("AUTOPILOT APPROACH HOLD", 1.0)]).autopilot_approach, Some(true));
            assert_eq!(s(IFLY, &[("L:VC_CMD_A_SW_LIGHT_VAL", 1.0)]).autopilot_master, Some(true));
            assert_eq!(snap.autopilot_nav, Some(false));
            assert_eq!(snap.autopilot_altitude, Some(false));
            let std = s(IFLY, &[("AUTOPILOT NAV1 LOCK", 1.0), ("AUTOPILOT ALTITUDE LOCK", 1.0)]);
            assert_eq!((std.autopilot_nav, std.autopilot_altitude), (Some(true), Some(true)));
        }

        #[test]
        fn s4_137_fsl_ap_appr_loc_aus_leds() {
            let snap = s(FSL, &[("L:VC_GSLD_FCU_AP1_Brt_Lt", 80.0), ("L:VC_GSLD_FCU_LOC_Brt_Lt", 80.0)]);
            assert_eq!(snap.autopilot_master, Some(true));
            assert_eq!(snap.autopilot_approach, Some(true));
            assert_eq!(snap.autopilot_heading, Some(false));
            assert_eq!(snap.autopilot_nav, Some(false));
            assert_eq!(s(FSL, &[("L:VC_GSLD_FCU_APPR_Brt_Lt", 80.0)]).autopilot_approach, Some(true));
            assert_eq!(snap.autopilot_altitude, None, "Standard noch nie an");
            let std = s(FSL, &[("AUTOPILOT HEADING LOCK", 1.0), ("AUTOPILOT NAV1 LOCK", 1.0), ("AUTOPILOT ALTITUDE LOCK", 1.0)]);
            assert_eq!((std.autopilot_heading, std.autopilot_nav, std.autopilot_altitude), (Some(true), Some(true), Some(true)));
        }

        // ---- HubHop-Abgleich 22.12.2026 ----

        /// (hdg, alt, nav, appr); unbekannt zaehlt hier als nicht an.
        fn modi(snap: &SimSnapshot) -> [bool; 4] {
            [snap.autopilot_heading, snap.autopilot_altitude, snap.autopilot_nav, snap.autopilot_approach]
                .map(|v| v == Some(true))
        }

        fn fma(snap: &SimSnapshot) -> (Option<&str>, Option<&str>) {
            (snap.fma_lateral_mode.as_deref(), snap.fma_vertical_mode.as_deref())
        }

        #[test]
        fn hubhop_ifly_modi_aus_den_mcp_lampen() {
            for (name, want, lat, vert) in [
                ("L:VC_HDG_SEL_SW_LIGHT_VAL", [true, false, false, false], Some("HDG SEL"), None),
                ("L:VC_ALT_HLD_SW_LIGHT_VAL", [false, true, false, false], None, Some("ALT HOLD")),
                ("L:VC_LNAV_SW_LIGHT_VAL", [false, false, true, false], Some("LNAV"), None),
                ("L:VC_VOR_LOC_SW_LIGHT_VAL", [false, false, false, true], Some("VOR/LOC"), None),
                ("L:VC_APP_SW_LIGHT_VAL", [false, false, false, true], Some("APP"), Some("G/S")),
                ("L:VC_VNAV_SW_LIGHT_VAL", [false; 4], None, Some("VNAV")),
                ("L:VC_LVL_CHG_SW_LIGHT_VAL", [false; 4], None, Some("LVL CHG")),
                ("L:VC_VS_SW_LIGHT_VAL", [false; 4], None, Some("V/S")),
            ] {
                let snap = s(IFLY, &[(name, 1.0)]);
                assert_eq!(modi(&snap), want, "{name}");
                assert_eq!(fma(&snap), (lat, vert), "{name}");
                // Fremdes Muster: dieselbe LVar wirkt nicht.
                let fremd = s(ASOBO, &[(name, 1.0)]);
                assert_eq!(modi(&fremd), [false; 4], "{name}");
                assert_eq!(fma(&fremd), (None, None), "{name}");
            }
            assert_eq!(s(IFLY, &[("L:VC_N1_SW_LIGHT_VAL", 1.0)]).fma_thrust_mode.as_deref(), Some("N1"));
            assert_eq!(s(IFLY, &[("L:VC_SPEED_SW_LIGHT_VAL", 1.0)]).fma_thrust_mode.as_deref(), Some("SPD"));
        }

        #[test]
        fn hubhop_ifly_lampentest_ist_kein_modus() {
            let snap = s(
                IFLY,
                &[
                    ("L:VC_CMD_A_SW_LIGHT_VAL", 1.0),
                    ("L:VC_CMD_B_SW_LIGHT_VAL", 1.0),
                    ("L:VC_HDG_SEL_SW_LIGHT_VAL", 1.0),
                    ("L:VC_LNAV_SW_LIGHT_VAL", 1.0),
                    ("L:VC_VOR_LOC_SW_LIGHT_VAL", 1.0),
                    ("L:VC_APP_SW_LIGHT_VAL", 1.0),
                    ("L:VC_ALT_HLD_SW_LIGHT_VAL", 1.0),
                    ("L:VC_VNAV_SW_LIGHT_VAL", 1.0),
                    ("L:VC_LVL_CHG_SW_LIGHT_VAL", 1.0),
                    ("L:VC_VS_SW_LIGHT_VAL", 1.0),
                    ("L:VC_N1_SW_LIGHT_VAL", 1.0),
                ],
            );
            assert_eq!(snap.autopilot_master, Some(false));
            assert_eq!(modi(&snap), [false; 4]);
            assert_eq!(fma(&snap), (None, None));
            assert_eq!(snap.fma_thrust_mode, None);
        }

        #[test]
        fn hubhop_ifly_schilder_und_lichter() {
            for (roh, want) in [(0.0, Some(0)), (10.0, Some(1)), (20.0, Some(2)), (15.0, None)] {
                assert_eq!(s(IFLY, &[("L:VC_No_Smoking_SW_VAL", roh)]).no_smoking_sign, want, "{roh}");
            }
            // Landelicht nur aus dem Schalter — die Standard-SimVar klebte.
            assert_eq!(s(IFLY, &[("LIGHT LANDING", 1.0)]).light_landing, Some(false));
            for name in ["L:VC_Landing_Light_1_SW_VAL", "L:VC_Landing_Light_2_SW_VAL"] {
                assert_eq!(s(IFLY, &[(name, 20.0)]).light_landing, Some(true), "{name}");
                // Mittelstellung unbelegt: unbekannt, auch nicht der Standard.
                assert_eq!(s(IFLY, &[(name, 10.0), ("LIGHT LANDING", 1.0)]).light_landing, None, "{name}");
            }
            assert_eq!(s(IFLY, &[]).light_wing, Some(false));
            assert_eq!(s(IFLY, &[("L:VC_Wing_Light_SW_VAL", 10.0)]).light_wing, Some(true));
            assert_eq!(s(IFLY, &[]).light_wheel_well, Some(false));
            assert_eq!(s(IFLY, &[("L:VC_Wheel_Well_Light_SW_VAL", 10.0)]).light_wheel_well, Some(true));
            assert_eq!(s(ASOBO, &[("L:VC_Wheel_Well_Light_SW_VAL", 10.0)]).light_wheel_well, None);
        }

        #[test]
        fn hubhop_pmdg_ohne_sdk() {
            let p737 = |w: &[(&str, f64)]| runde3(PMDG737.0, PMDG737.1, Some(PFAD_738), w);
            let p777 = |w: &[(&str, f64)]| runde3(PMDG777.0, PMDG777.1, Some(PFAD_77W), w);
            for (name, want, lat, vert) in [
                ("L:ngx_MCP_HdgSel", [true, false, false, false], Some("HDG SEL"), None),
                ("L:ngx_MCP_AltHold", [false, true, false, false], None, Some("ALT HOLD")),
                ("L:ngx_MCP_LNav", [false, false, true, false], Some("LNAV"), None),
                ("L:ngx_MCP_VORLock", [false, false, false, true], Some("VOR/LOC"), None),
                ("L:ngx_MCP_App", [false, false, false, true], Some("APP"), None),
                ("L:ngx_MCP_VNav", [false; 4], None, Some("VNAV")),
                ("L:ngx_MCP_LvlChg", [false; 4], None, Some("LVL CHG")),
            ] {
                let snap = p737(&[(name, 1.0)]);
                assert_eq!(modi(&snap), want, "{name}");
                assert_eq!(fma(&snap), (lat, vert), "{name}");
                assert_eq!(modi(&p777(&[(name, 1.0)])), [false; 4], "{name} am 777");
            }
            for (name, want, lat) in [
                ("L:switch_2191_a", [true, false, false, false], Some("HDG HOLD")),
                ("L:switch_2261_a", [false, true, false, false], None),
                ("L:switch_2111_a", [false, false, true, false], Some("LNAV")),
                ("L:switch_2271_a", [false, false, false, true], Some("LOC")),
                ("L:switch_2281_a", [false, false, false, true], Some("APP")),
            ] {
                let snap = p777(&[(name, 1.0)]);
                assert_eq!(modi(&snap), want, "{name}");
                assert_eq!(fma(&snap).0, lat, "{name}");
            }
            for name in ["L:ngx_MCP_CMDA", "L:ngx_MCP_CMDB"] {
                assert_eq!(p737(&[(name, 1.0)]).autopilot_master, Some(true), "{name}");
            }
            for name in ["L:switch_2031_a", "L:switch_2291_a"] {
                assert_eq!(p777(&[(name, 1.0)]).autopilot_master, Some(true), "{name}");
            }
            assert_eq!(p737(&[("L:ngx_MCP_ATArm", 1.0)]).autothrottle_on, Some(true));
            assert_eq!(p777(&[("L:switch_2071_a", 1.0)]).autothrottle_on, Some(true));
            assert_eq!(p737(&[("L:switch_3481_73X", 1.0)]).master_caution, Some(true));
            assert_eq!(p737(&[("L:switch_3471_73X", 1.0)]).master_warning, Some(true));
            assert_eq!(p777(&[("L:switch_1771_a", 1.0)]).master_caution, Some(true));
            assert_eq!(p777(&[("L:switch_1772_a", 1.0)]).master_warning, Some(true));
            for (roh, want) in [(0.0, Some(0)), (50.0, Some(1)), (100.0, Some(2)), (150.0, None)] {
                assert_eq!(p737(&[("L:switch_103_73X", roh)]).no_smoking_sign, want, "737 {roh}");
                assert_eq!(p777(&[("L:switch_29_a", roh)]).no_smoking_sign, want, "777 {roh}");
            }
        }

        #[test]
        fn hubhop_fbw_modi_aus_der_fma_nur_mit_ap() {
            let f = |lat: f64, vert: f64, ap: f64| {
                modi(&s(
                    A32NX,
                    &[
                        ("L:A32NX_AUTOPILOT_1_ACTIVE", ap),
                        ("L:A32NX_FMA_LATERAL_MODE", lat),
                        ("L:A32NX_FMA_VERTICAL_MODE", vert),
                    ],
                ))
            };
            assert_eq!(f(10.0, 12.0, 1.0), [true, false, false, false], "HDG + OP CLB");
            assert_eq!(f(20.0, 10.0, 1.0), [false, true, true, false], "NAV + ALT");
            assert_eq!(f(20.0, 20.0, 1.0), [false, true, true, false], "ALT CST");
            assert_eq!(f(30.0, 10.0, 1.0), [false, true, false, true], "LOC* + ALT");
            assert_eq!(f(31.0, 31.0, 1.0), [false, false, false, true], "LOC + G/S");
            assert_eq!(f(32.0, 32.0, 1.0), [false, false, false, true], "LAND");
            assert_eq!(f(20.0, 10.0, 0.0), [false; 4], "nur FD, kein AP");
            // Headwind: dasselbe Enum, an 10 echten Fluegen gemessen.
            let h = s(HEADWIND, &[("L:A32NX_AUTOPILOT_1_ACTIVE", 1.0), ("L:A32NX_FMA_LATERAL_MODE", 20.0), ("L:A32NX_FMA_VERTICAL_MODE", 10.0)]);
            assert_eq!(modi(&h), [false, true, true, false]);
        }

        #[test]
        fn hubhop_fbw_warnlampen_und_rauchverbot() {
            for m in [A32NX, FBW_A380X] {
                assert_eq!(s(m, &[("L:A32NX_MASTER_CAUTION", 1.0)]).master_caution, Some(true), "{}", m.0);
                assert_eq!(s(m, &[("L:A32NX_MASTER_WARNING", 1.0)]).master_warning, Some(true), "{}", m.0);
                for (roh, want) in [(0.0, 2), (1.0, 1), (2.0, 0)] {
                    let snap = s(m, &[("L:XMLVAR_SWITCH_OVHD_INTLT_NOSMOKING_Position", roh)]);
                    assert_eq!(snap.no_smoking_sign, Some(want), "{} {roh}", m.0);
                }
            }
            // Headwind/markerlose A339: unbelegt, kein Phantom-ON.
            let h = s(HEADWIND, &[]);
            assert_eq!((h.no_smoking_sign, h.master_caution, h.master_warning), (None, None, None));
        }

        #[test]
        fn hubhop_a346_und_fsl_hdg_nav_aus_managed() {
            for (m, ap, wert, managed, appr) in [
                (A346, "L:AB_AP_AP1_LIGHT_ON", 1.0, "L:TLS_FCU_HDG_MANAGED", "L:AB_AP_APPR_LIGHT_ON"),
                (FSL, "L:VC_GSLD_FCU_AP1_Brt_Lt", 80.0, "L:FSL_FCU_HDG_MANAGED", "L:VC_GSLD_FCU_APPR_Brt_Lt"),
            ] {
                assert_eq!(modi(&s(m, &[(ap, wert), (managed, 1.0)])), [false, false, true, false], "{}", m.0);
                assert_eq!(modi(&s(m, &[(ap, wert), (managed, 0.0)])), [true, false, false, false], "{}", m.0);
                assert_eq!(modi(&s(m, &[(managed, 1.0)])), [false; 4], "{} ohne AP", m.0);
                assert_eq!(
                    modi(&s(m, &[(ap, wert), (managed, 1.0), (appr, wert)])),
                    [false, false, false, true],
                    "{} im Anflug",
                    m.0
                );
            }
        }

        #[test]
        fn a350_alt_nur_aus_der_fcu_lampe() {
            let alt = |w: &[(&str, f64)]| s(A350, w).autopilot_altitude;
            assert_eq!(alt(&[("L:INI_LEVEL_OFF_LIGHT", 1.0)]), Some(true));
            assert_eq!(alt(&[("AUTOPILOT ALTITUDE LOCK", 1.0)]), Some(false), "Standard fuehrt irre");
            // A380/A346: eigene Lampe, vorher unbekannt; Fenix: keine Quelle.
            for (m, lampe) in [(A380, "L:INI_LEVEL_OFF_LIGHT"), (A346, "L:AB_AP_ALT_LIGHT_ON")] {
                let mut sp = StandardAnschnallSperre::default();
                let std = ("AUTOPILOT ALTITUDE LOCK", 1.0);
                assert_eq!(lauf(m, &mut sp, &[std]).autopilot_altitude, None, "{}", m.0);
                assert_eq!(lauf(m, &mut sp, &[(lampe, 1.0)]).autopilot_altitude, Some(true), "{}", m.0);
                assert_eq!(lauf(m, &mut sp, &[std]).autopilot_altitude, Some(false), "{}", m.0);
            }
        }

        #[test]
        fn hubhop_inibuilds_schilder_warnlampen_enteisung() {
            for m in [A350, A380] {
                // Tote LVar (dauernd 0) ist kein „ON"; nach der ersten anderen
                // Stellung zaehlt auch die 0.
                let mut sp = StandardAnschnallSperre::default();
                for (roh, want) in [(0.0, None), (1.0, Some(1)), (2.0, Some(0)), (0.0, Some(2))] {
                    let snap = lauf(m, &mut sp, &[("L:INI_NO_SMOKING_SWITCH", roh)]);
                    assert_eq!(snap.no_smoking_sign, want, "{} {roh}", m.0);
                }
                let snap = s(
                    m,
                    &[
                        ("L:INI_MASTER_CAUTION_CAPT_TOP", 1.0),
                        ("L:INI_MASTER_WARNING_CAPT_TOP", 1.0),
                        ("L:INI_ENG_ANTI_ICE2_STATE", 1.0),
                        ("L:INI_WING_ANTI_ICE1_STATE", 1.0),
                        ("L:INI_LIGHTS_WING", 1.0),
                    ],
                );
                assert_eq!((snap.master_caution, snap.master_warning), (Some(true), Some(true)), "{}", m.0);
                assert_eq!((snap.engine_anti_ice, snap.wing_anti_ice), (Some(true), Some(true)), "{}", m.0);
                // A350 1 = an, A380 1 = aus.
                assert_eq!(snap.light_wing, Some(m.0 == A350.0), "{}", m.0);
                let aus = s(m, &[]);
                assert_eq!((aus.engine_anti_ice, aus.wing_anti_ice), (Some(false), Some(false)), "{}", m.0);
            }
            for name in ["L:INI_ENG1_ANTI_ICE", "L:INI_ENG2_ANTI_ICE"] {
                assert_eq!(s(A330, &[(name, 1.0)]).engine_anti_ice, Some(true), "{name}");
            }
            assert_eq!(s(A330, &[("L:INI_WING_ANTI_ICE", 1.0)]).wing_anti_ice, Some(true));
            assert_eq!(s(A330, &[("L:INI_ap2_on", 1.0)]).autopilot_master, Some(true));
            assert_eq!(s(ASOBO, &[("L:INI_ENG1_ANTI_ICE", 1.0)]).engine_anti_ice, Some(false));
        }

        /// Dritte Suchrunde 23.12.2026.
        #[test]
        fn dritte_runde_fluegellicht_strobe_schubautomatik() {
            const A321LR: (&str, &str) = ("A321", "A20N");
            // Tote LVar (0) ist beim A380 kein „an“.
            let mut sp = StandardAnschnallSperre::default();
            for (roh, want) in [(0.0, None), (1.0, Some(false)), (0.0, Some(true))] {
                assert_eq!(lauf(A380, &mut sp, &[("L:INI_LIGHTS_WING", roh)]).light_wing, want, "A380 {roh}");
            }
            let mut sp = StandardAnschnallSperre::default();
            for (roh, want) in [(0.0, None), (1.0, Some(true)), (0.0, Some(false))] {
                assert_eq!(lauf(A350, &mut sp, &[("L:INI_LIGHTS_WING", roh)]).light_wing, want, "A350 {roh}");
            }
            // Standard `LIGHT WING`, erst ab einmal an.
            for m in [FSL, A32NX, FBW_A380X, HEADWIND, A330] {
                let mut sp = StandardAnschnallSperre::default();
                for (roh, want) in [(0.0, None), (1.0, Some(true)), (0.0, Some(false))] {
                    assert_eq!(lauf(m, &mut sp, &[("LIGHT WING", roh)]).light_wing, want, "{} {roh}", m.0);
                }
            }
            for (roh, an, stufe) in [(0.0, false, 0u8), (1.0, true, 2)] {
                let a220 = s(A220, &[("L:A22X Strobe Lights", roh), ("L:A22X Wing Insp Lights", roh)]);
                assert_eq!((a220.strobe_state, a220.light_wing), (Some(stufe), Some(an)));
                assert_eq!(s(FSS_E190, &[("L:FSS_EXX_OVHD_EXLT_INSP_SWITCH", roh)]).light_wing, Some(an));
            }
            // FSLabs-Rauchverbot, Raste 0/10/20 wie der Gurtschalter.
            for (roh, want) in [(0.0, Some(0)), (10.0, Some(1)), (20.0, Some(2)), (5.0, None)] {
                assert_eq!(s(FSL, &[("L:VC_OVHD_SIGNS_NoSmoking_Switch", roh)]).no_smoking_sign, want, "FSL {roh}");
            }
            // iniBuilds A380: FMA aus der FCU, A/THR und Strobe im Verlauf.
            let fma = |w: &[(&str, f64)]| {
                let x = s(A380, w);
                (x.fma_lateral_mode, x.fma_vertical_mode)
            };
            let t = |x: &str| Some(x.to_string());
            let ap = ("L:INI_ap1_on", 1.0);
            let vs = ("AUTOPILOT VERTICAL HOLD", 1.0);
            let nav = ("L:INI_FCU_HDG_DASHED", 1.0);
            assert_eq!(fma(&[ap, vs]), (t("HDG"), t("V/S")));
            assert_eq!(fma(&[ap, vs, ("L:INI_TRACK_FPA_STATE", 1.0)]), (t("TRK"), t("FPA")));
            assert_eq!(fma(&[ap, vs, nav, ("L:INI_FCU_VS_DASHED", 1.0)]), (t("NAV"), None), "V/S gefuehrt");
            assert_eq!(fma(&[ap]), (t("HDG"), None), "Standard-V/S aus");
            assert_eq!(fma(&[ap, nav, ("L:INI_MCU_LAND_LIGHT", 1.0)]).0, None, "APPR scharf oder aktiv: offen");
            assert_eq!(fma(&[ap, ("L:INI_MCU_LAND_LIGHT", 1.0)]).0, t("HDG"), "APPR nur scharf, HDG fuehrt");
            assert_eq!(fma(&[vs]), (None, None), "ohne Autopilot kein Modus");
            // A330 und A321LR: erst, wenn das Kursfenster einmal gestrichelt war.
            for (m, anflug) in [(A330, "L:INI_MCU_LAND_LIGHT"), (A321LR, "L:INI_LOCALIZER_BUTTON")] {
                let mut sperre = StandardAnschnallSperre::default();
                let mut quer = |strich: f64, trk: f64, anfl: f64| {
                    lauf(m, &mut sperre, &[ap, ("L:INI_FCU_HDG_DASHED", strich), ("L:INI_TRACK_FPA_STATE", trk), (anflug, anfl)]).fma_lateral_mode
                };
                assert_eq!(quer(0.0, 0.0, 0.0), None, "{}: nie gestrichelt", m.0);
                assert_eq!(quer(1.0, 0.0, 0.0), t("NAV"), "{}", m.0);
                assert_eq!(quer(0.0, 0.0, 0.0), t("HDG"), "{}", m.0);
                assert_eq!(quer(0.0, 1.0, 0.0), t("TRK"), "{}", m.0);
                assert_eq!(quer(1.0, 0.0, 1.0), None, "{}: Anflug", m.0);
            }
            let mut sperre = StandardAnschnallSperre::default();
            let mut folge = |athr: f64, strobe: f64| {
                let x = lauf(A380, &mut sperre, &[("L:INI_ATHR_LIGHT", athr), ("L:INI_LIGHTS_STROBE", strobe)]);
                (x.autothrottle_on, x.strobe_state)
            };
            assert_eq!(folge(0.0, 0.0), (None, None));
            assert_eq!(folge(1.0, 1.0), (Some(true), Some(1)));
            assert_eq!(folge(0.0, 0.0), (Some(false), Some(2)));
            // Fenix und FSLabs: Betriebsart aus dem Bedienfeld.
            const FNX: (&str, &str) = ("FenixA320 CFM WF", "A320");
            const FSLABS: (&str, &str) = ("FSLabs A321-NEO LEAP DLH D-AIOA", "A21N");
            for (m, ap, kurs, vs, trk, loc) in [
                (FNX, ("L:I_FCU_AP1", 1.0), "L:B_FCU_HEADING_DASHED", "L:B_FCU_VERTICALSPEED_DASHED", "L:B_FCU_TRACK_FPA_MODE", ("L:I_FCU_LOC", 1.0)),
                (FSLABS, ("L:VC_GSLD_FCU_AP1_Brt_Lt", 80.0), "L:FSL_FCU_HDG_DASHED", "L:FSL_FCU_VS_DASHED", "L:FSL_FCU_TRKFPA", ("L:VC_GSLD_FCU_LOC_Brt_Lt", 80.0)),
            ] {
                let mut sperre = StandardAnschnallSperre::default();
                let mut modus = |w: &[(&str, f64)]| {
                    let x = lauf(m, &mut sperre, w);
                    (x.fma_lateral_mode, x.fma_vertical_mode)
                };
                assert_eq!(modus(&[ap]), (None, None), "{}: tote Quelle", m.0);
                assert_eq!(modus(&[ap, (kurs, 1.0), (vs, 1.0)]), (t("NAV"), None), "{}", m.0);
                assert_eq!(modus(&[ap]), (t("HDG"), t("V/S")), "{}", m.0);
                assert_eq!(modus(&[ap, (trk, 1.0)]), (t("TRK"), t("FPA")), "{}", m.0);
                // Der Managed-Punkt allein ist kein NAV, das Fenster zaehlt.
                assert_eq!(modus(&[ap, ("L:FSL_FCU_HDG_MANAGED", 1.0)]).0, t("HDG"), "{}", m.0);
                assert_eq!(modus(&[ap, loc, (vs, 1.0)]), (t("HDG"), None), "{}: LOC nur scharf", m.0);
                assert_eq!(modus(&[ap, loc, (kurs, 1.0), (vs, 1.0)]), (None, None), "{}: LOC", m.0);
                assert_eq!(modus(&[]), (None, None), "{}: ohne Autopilot", m.0);
            }
            // Fenix: FCU-Fenster (`N_`), nicht der Knopfzaehler (`E_`).
            let fcu = |w: &[(&str, f64)]| {
                let mut alle = vec![("L:N_FCU_ALTITUDE", 32000.0), ("L:N_FCU_HEADING", 0.0), ("L:N_FCU_SPEED", 250.0), ("L:N_FCU_VS", -2000.0)];
                alle.extend_from_slice(w);
                let x = s(FNX, &alle);
                (x.fcu_selected_altitude_ft, x.fcu_selected_heading_deg, x.fcu_selected_speed_kt, x.fcu_selected_vs_fpm)
            };
            let (alt, hdg, spd, vs) = (Some(32000), Some(0), Some(250), Some(-2000));
            assert_eq!(fcu(&[]), (alt, hdg, spd, vs));
            assert_eq!(fcu(&[("L:N_FCU_VS", 0.0)]), (alt, hdg, spd, Some(0)), "V/S 0 ist eine Wahl");
            assert_eq!(fcu(&[("L:B_FCU_HEADING_DASHED", 1.0)]), (alt, None, spd, vs));
            assert_eq!(fcu(&[("L:I_FCU_SPEED_MANAGED", 1.0)]), (alt, hdg, None, vs));
            assert_eq!(fcu(&[("L:B_FCU_VERTICALSPEED_DASHED", 1.0)]), (alt, hdg, spd, None));
            assert_eq!(fcu(&[("L:B_FCU_TRACK_FPA_MODE", 1.0), ("L:N_FCU_VS", -3000.0)]), (alt, hdg, spd, None), "FPA");
            for mach in [0.78, 78.0] {
                assert_eq!(fcu(&[("L:N_FCU_SPEED", mach)]).2, None, "Mach {mach}");
            }
            assert_eq!(fcu(&[("L:N_FCU_ALTITUDE", 0.0)]), (None, None, None, None), "ohne Strom");
            // iniBuilds A330: senkrecht aus `FMGS_vertical_mode`, quer nur HDG belegt.
            for (roh, want) in [(10.0, Some("ALT")), (13.0, Some("LVL CHG")), (14.0, Some("V/S")), (20.0, None), (0.0, None)] {
                assert_eq!(s(A330, &[("L:FMGS_vertical_mode", roh)]).fma_vertical_mode.as_deref(), want, "A330 {roh}");
            }
            assert_eq!(s(A330, &[("L:INI_ROLL_MODE", 2.0)]).fma_lateral_mode.as_deref(), Some("HDG"));
            assert_eq!(s(A330, &[("L:INI_ROLL_MODE", 6.0)]).fma_lateral_mode, None);
            for (roh, want) in [(3.0, Some("CLB")), (5.0, Some("DES")), (6.0, Some("ALT")), (7.0, None)] {
                assert_eq!(s(A350, &[("L:INI_PITCH_MODE", roh)]).fma_vertical_mode.as_deref(), want, "A350 {roh}");
            }
            // TFDi MD-11: Striche in den Fenstern = FMS fuehrt.
            let md = |ap: f64, hdg: f64, vs: f64| {
                let x = s(MD11, &[("L:MD11_AP_STATE", ap), ("L:MD11_ATS_STATE", ap), ("L:MD11_AFS_HDG", hdg), ("L:MD11_AFS_VS", vs), ("L:MD11_AFS_SPD", hdg)]);
                (x.autopilot_nav, x.fma_lateral_mode, x.fma_vertical_mode, x.fma_thrust_mode)
            };
            let t = |x: &str| Some(x.to_string());
            assert_eq!(md(1.0, -999.0, -9999.0), (Some(true), t("NAV"), None, t("FMS SPD")));
            assert_eq!(md(1.0, 270.0, -1500.0), (None, None, t("V/S"), None), "HDG, TRK oder LOC: offen");
            for fremd in [-998.0, -1000.0, -9999.0] {
                assert_eq!(md(1.0, fremd, 0.0), (None, None, None, None), "{fremd}");
            }
            assert_eq!(s(A350, &[("L:INI_PITCH_MODE", 5.6)]).fma_vertical_mode, None, "Zwischenwert");
            assert_eq!(md(1.0, 270.0, -999.0).2, t("V/S"), "-999 ft/min ist eine echte Rate");
            assert_eq!(md(0.0, -999.0, -1500.0), (None, None, None, None), "ohne Autopilot kein Modus");
            // BlueBird 757: 1 = scharf; Logtext „ARMED“ ueber `autothrottle_is_arm`.
            let mut sp = StandardAnschnallSperre::default();
            assert_eq!(lauf(BBS_LTU, &mut sp, &[]).autothrottle_on, None);
            let an = lauf(BBS_LTU, &mut sp, &[("L:BBS_AUTO_THROTTLE", 1.0)]);
            assert_eq!((an.autothrottle_on, an.autothrottle_is_arm), (Some(true), true));
            assert_eq!(lauf(BBS_LTU, &mut sp, &[]).autothrottle_on, Some(false));
            // A320neo V2: erst mit belebter iniBuilds-Quelle, 0 = ON.
            let v2 = |sp: &mut _, roh: f64, fl: f64| {
                let x = lauf(A321LR, sp, &[("L:INI_FCU_HDG_DASHED", 1.0), ("L:INI_STROBE_LIGHT_SWITCH", roh), ("L:INI_WING_LIGHT_SWITCH", fl)]);
                (x.strobe_state, x.light_wing)
            };
            let mut sp = StandardAnschnallSperre::default();
            assert_eq!(v2(&mut sp, 0.0, 0.0), (None, None));
            assert_eq!(v2(&mut sp, 1.0, 1.0), (Some(1), Some(true)));
            assert_eq!(v2(&mut sp, 0.0, 0.0).0, Some(2));
            assert_eq!(v2(&mut sp, 2.0, 0.0).0, Some(0));
            // PMDG 737: V/S-Lampe.
            let ng = runde3(PMDG737.0, PMDG737.1, Some(PFAD_738), &[("L:switch_3951_73X", 1.0)]);
            assert_eq!(ng.fma_vertical_mode.as_deref(), Some("V/S"));
            // FSS-FMA bleibt roh.
            let fss = s(FSS_E190, &[("L:FSS_EXX_PFD_GV_FMA_LATERAL_FD_MODE_1", 3.0)]);
            assert_eq!(fss.fma_lateral_mode, None);
            assert_eq!(fss.cockpit_rohwerte.unwrap().werte.get("L:FSS_EXX_PFD_GV_FMA_LATERAL_FD_MODE_1"), Some(&3.0));
        }

        /// Standard-SimVars fuer Muster ohne Profil, ueber mehrere Bloecke.
        /// Ein Block mit Verlauf (Riegel „erst ab einmal AN").
        fn lauf(m: (&str, &str), sperre: &mut StandardAnschnallSperre, w: &[(&str, f64)]) -> SimSnapshot {
            parse_mit_eingaben(
                &runde2_puffer(m.0, m.1, w),
                Simulator::Msfs2024,
                None,
                &Default::default(),
                &optionale_aus(w),
                &[],
                sperre,
            )
        }

        /// 23.12.2026 (EWG 579, ACH 13): `APU PCT RPM` steht bei Fenix, PMDG
        /// und A220 dauerhaft auf 0 — unbekannt statt "0 %".
        #[test]
        fn apu_drehzahl_nur_wenn_das_flugzeug_sie_liefert() {
            const N: &str = "APU PCT RPM";
            let apu = |x: &SimSnapshot| (x.apu_switch, x.apu_pct_rpm, x.apu_running);
            for (m, schalter, laeuft) in [
                (FENIX, "L:S_OH_ELEC_APU_MASTER", None),
                (PMDG737, "APU SWITCH", None),
                (PMDG777, "APU SWITCH", None),
                (A220, "L:A22X APU Switch", None),
            ] {
                let mut sperre = StandardAnschnallSperre::default();
                assert_eq!(apu(&lauf(m, &mut sperre, &[])), (Some(false), None, Some(false)), "{}", m.0);
                assert_eq!(apu(&lauf(m, &mut sperre, &[(schalter, 1.0)])), (Some(true), None, laeuft), "{}", m.0);
            }
            // Muster mit Drehzahl: Anlassen, laeuft, Nachlauf, steht.
            let mut sperre = StandardAnschnallSperre::default();
            let mut std = |an: f64, n: f64| apu(&lauf(ASOBO, &mut sperre, &[("APU SWITCH", an), (N, n)]));
            assert_eq!(std(0.0, 0.0), (Some(false), None, Some(false)));
            assert_eq!(std(1.0, 0.0), (Some(true), None, None));
            assert_eq!(std(1.0, 40.0), (Some(true), Some(40.0), Some(false)));
            assert_eq!(std(1.0, 100.0), (Some(true), Some(100.0), Some(true)));
            assert_eq!(std(0.0, 100.0), (Some(false), Some(100.0), Some(false)));
            assert_eq!(std(0.0, 0.0), (Some(false), Some(0.0), Some(false)));
        }

        #[test]
        fn fenix_apu_laeuft_aus_der_avail_lampe() {
            const M: &str = "L:S_OH_ELEC_APU_MASTER";
            const AVAIL: &str = "L:I_OH_ELEC_APU_START_U";
            let mut sperre = StandardAnschnallSperre::default();
            let mut l = |an: f64, avail: f64| lauf(FENIX, &mut sperre, &[(M, an), (AVAIL, avail)]).apu_running;
            assert_eq!(l(0.0, 1.0), Some(false), "Lampentest zaehlt nicht");
            assert_eq!(l(1.0, 0.0), None, "Lampe noch nie gesehen");
            assert_eq!(l(1.0, 1.0), Some(true));
            assert_eq!(l(0.0, 0.0), Some(false));
            assert_eq!(l(1.0, 0.0), Some(false), "zweiter Anlauf, Quelle belegt");
        }

        #[test]
        fn a220_apu_drehzahl_laeuft_roh_mit() {
            let roh = s(A220, &[("L:A22X APU RPM", 99.6)]).cockpit_rohwerte.unwrap().werte;
            assert_eq!(roh.get("L:A22X APU RPM"), Some(&100.0));
        }

        #[test]
        fn standardprofil_msfs() {
            let mut sperre = StandardAnschnallSperre::default();
            let x = lauf(ASOBO, &mut sperre, &[]);
            assert_eq!(x.baro_std, None, "nie an = unbekannt");
            assert_eq!(x.reverser_deployed, Some(false));
            let x = lauf(
                ASOBO,
                &mut sperre,
                &[
                    ("L:XMLVAR_Baro1_ForcedToSTD", 1.0),
                    ("TURB ENG REVERSE NOZZLE PERCENT:2", 80.0),
                    ("L:LIGHTING_LANDING_1", 1.0),
                    ("AUTOPILOT ALTITUDE LOCK VAR", 35000.4),
                ],
            );
            assert_eq!((x.baro_std, x.reverser_deployed), (Some(true), Some(true)));
            assert_eq!(x.light_landing, Some(false), "Kandidaten werden nicht gedeutet");
            let roh = x.cockpit_rohwerte.unwrap().werte;
            assert_eq!(roh.get("L:LIGHTING_LANDING_1"), Some(&1.0));
            assert_eq!(roh.get("AUTOPILOT ALTITUDE LOCK VAR"), Some(&35000.0));
            assert_eq!(lauf(ASOBO, &mut sperre, &[]).baro_std, Some(false));
            // Add-ons mit eigenem Profil: kein Baro aus Asobo-Bausteinen.
            assert_eq!(s(A346, &[("L:XMLVAR_Baro1_ForcedToSTD", 1.0)]).baro_std, None);
            // Nicht geliefert → unbekannt, kein „eingefahren".
            let leer = parse_mit_eingaben(
                &runde2_puffer(ASOBO.0, ASOBO.1, &[]),
                Simulator::Msfs2020,
                None,
                &Default::default(),
                &OptionaleWerte::default(),
                &[],
                &mut StandardAnschnallSperre::default(),
            );
            assert_eq!(leer.reverser_deployed, None);
        }

        #[test]
        fn apu_a340_und_drehzahl_nur_mit_hauptschalter() {
            for m in [A350, A380, A340] {
                let x = s(m, &[("APU SWITCH", 1.0), ("APU PCT RPM", 100.0)]);
                assert_eq!((x.apu_switch, x.apu_pct_rpm), (Some(false), None), "{}", m.0);
                let x = s(m, &[("L:INI_APU_MASTER_SWITCH", 1.0), ("APU PCT RPM", 100.0)]);
                assert_eq!(x.apu_switch, Some(true), "{}", m.0);
                assert!(x.apu_pct_rpm.is_some());
            }
        }

        #[test]
        fn landelicht_aus_dem_schalter_statt_klebendem_standard() {
            let lauf = |m: (&str, &str), sperre: &mut StandardAnschnallSperre, w: &[(&str, f64)]| {
                let pfad = if m == PMDG737 { Some(PFAD_738) } else if m == PMDG777 { Some(PFAD_77W) } else { None };
                parse_mit_eingaben(
                    &runde2_puffer(m.0, m.1, w),
                    Simulator::Msfs2024,
                    pfad,
                    &Default::default(),
                    &optionale_aus(w),
                    &[],
                    sperre,
                )
            };
            let klebt = [("LIGHT LANDING", 1.0), ("LIGHT LANDING ON:1", 1.0), ("LIGHT LANDING ON:2", 1.0)];
            for (m, name, an) in [
                (PMDG737, "L:switch_111_73X", 100.0),
                (PMDG737, "L:switch_112_73X", 100.0),
                (PMDG737, "L:switch_113_73X", 100.0),
                (PMDG737, "L:switch_114_73X", 100.0),
                (PMDG777, "L:switch_22_a", 100.0),
                (PMDG777, "L:switch_23_a", 100.0),
                (PMDG777, "L:switch_24_a", 100.0),
                (A346, "L:AB_VC_OVH_EXTLIGHT_LANDING_SW", 1.0),
            ] {
                let mut sperre = StandardAnschnallSperre::default();
                let mut mit = klebt.to_vec();
                assert_eq!(lauf(m, &mut sperre, &mit).light_landing, None, "{name}: noch nie an");
                mit.push((name, an));
                assert_eq!(lauf(m, &mut sperre, &mit).light_landing, Some(true), "{name}");
                assert_eq!(lauf(m, &mut sperre, &klebt).light_landing, Some(false), "{name}: wieder aus");
            }
            // 737: ausgefahren (50) ist nicht eingeschaltet.
            let mut sperre = StandardAnschnallSperre::default();
            lauf(PMDG737, &mut sperre, &[("L:switch_111_73X", 100.0)]);
            assert_eq!(lauf(PMDG737, &mut sperre, &[("L:switch_111_73X", 50.0)]).light_landing, Some(false));
            assert_eq!(s(ASOBO, &klebt).light_landing, Some(true), "andere Muster unveraendert");
        }

        #[test]
        fn hubhop_standard_simvars_erst_ab_einmal_an() {
            let werte = |x: &SimSnapshot| {
                (x.light_wing, x.autothrottle_on, x.no_smoking_sign, x.master_caution, x.master_warning)
            };
            const CJ4: (&str, &str) = ("Cessna CJ4 Citation D-CNOX", "C25C");
            let alle = [
                ("LIGHT WING", 1.0),
                ("AUTOPILOT THROTTLE ARM", 1.0),
                ("CABIN NO SMOKING ALERT SWITCH", 1.0),
                ("MASTER CAUTION ACTIVE", 1.0),
                ("MASTER WARNING ACTIVE", 1.0),
            ];
            let mut sp = StandardAnschnallSperre::default();
            assert_eq!(werte(&lauf(CJ4, &mut sp, &[])), (None, None, None, None, None));
            let an = lauf(CJ4, &mut sp, &alle);
            assert_eq!(werte(&an), (Some(true), Some(true), Some(2), Some(true), Some(true)));
            assert!(an.autothrottle_is_arm);
            assert_eq!(
                werte(&lauf(CJ4, &mut sp, &[])),
                (Some(false), Some(false), Some(0), Some(false), Some(false))
            );
            // Quittiert: die Lampe ist aus, obwohl die Meldung ansteht.
            let quittiert = lauf(CJ4, &mut sp, &[("MASTER CAUTION ACTIVE", 1.0), ("MASTER CAUTION ACKNOWLEDGED", 1.0)]);
            assert_eq!(quittiert.master_caution, Some(false));
            // Flugzeugwechsel: der Adapter setzt die Sperre neu.
            assert_eq!(werte(&lauf(CJ4, &mut StandardAnschnallSperre::default(), &[])), (None, None, None, None, None));
            // Muster mit eigenem Profil bleiben bei ihrer Quelle.
            let fbw = lauf(A32NX, &mut StandardAnschnallSperre::default(), &alle);
            assert_eq!(fbw.master_caution, s(A32NX, &[]).master_caution);
            assert_eq!(lauf(PHENOM, &mut StandardAnschnallSperre::default(), &alle).light_wing, Some(true));
            // Profil ohne eigene Quelle: Standard, aber erst ab einmal AN.
            for m in [PHENOM, HEADWIND] {
                let lampen = |x: &SimSnapshot| (x.no_smoking_sign, x.master_caution, x.master_warning);
                let mut sp = StandardAnschnallSperre::default();
                assert_eq!(lampen(&lauf(m, &mut sp, &[])), (None, None, None), "{}", m.0);
                assert_eq!(lampen(&lauf(m, &mut sp, &alle)), (Some(2), Some(true), Some(true)), "{}", m.0);
                assert_eq!(lampen(&lauf(m, &mut sp, &[])), (Some(0), Some(false), Some(false)), "{}", m.0);
            }
            for m in [PHENOM, A340] {
                let x = lauf(m, &mut StandardAnschnallSperre::default(), &alle);
                assert_eq!((x.autothrottle_on, x.autothrottle_is_arm), (Some(true), true), "{}", m.0);
                assert_eq!(x.no_smoking_sign, Some(2), "{}", m.0);
            }
            // Aerosoft A340-600: eigene Schalter.
            for (roh, stufe) in [(0.0, 0), (1.0, 1), (2.0, 2)] {
                assert_eq!(s(A346, &[("L:AB_VC_OVH_EXTLIGHT_STROBE_SW", roh)]).strobe_state, Some(stufe));
            }
            assert_eq!(s(A346, &[("L:AB_VC_OVH_EXTLIGHT_WING_SW", 1.0)]).light_wing, Some(true));
            assert_eq!(s(A346, &[]).light_wing, Some(false));
        }

        #[test]
        fn hubhop_b787_autobrake_aus_der_standard_simvar() {
            let ab = |titel: &str, icao: &str, roh: f64| s((titel, icao), &[("AUTO BRAKE SWITCH CB", roh)]).autobrake;
            for (roh, text) in [(0.0, "RTO"), (1.0, "OFF"), (3.0, "2"), (6.0, "MAX")] {
                assert_eq!(ab("Boeing 787-10 Vietnam Airlines", "B78X", roh).as_deref(), Some(text));
            }
            assert_eq!(ab("B789 Thai Airways HS-TWA 4K", "B789", 1.0).as_deref(), Some("OFF"));
            assert_eq!(ab("Etihad Airways A6-BLL B787-9 OPTIMIZED", "", 0.0).as_deref(), Some("RTO"));
            assert_eq!(ab("Cessna CJ4 Citation D-CNOX", "C25C", 1.0), None);
        }

        #[test]
        fn hubhop_md11_bluebird_fsl_warnlampen_enteisung() {
            assert_eq!(s(MD11, &[("L:MD11_GSL_MST_CAUT_LT", 1.0)]).master_caution, Some(true));
            assert_eq!(s(MD11, &[("L:MD11_GSL_MST_WRN_LT", 1.0)]).master_warning, Some(true));
            const ATR: (&str, &str) = ("ATR 72-600 Livery AfriJet", "");
            assert_eq!(s(ATR, &[("L:MSATR_FWS_MASTER_CAUT_LT", 1.0)]).master_caution, Some(true));
            assert_eq!(s(ATR, &[("L:MSATR_FWS_MASTER_WARN_LT", 1.0)]).master_warning, Some(true));
            // Fremde ATR mit gleichem Titel: tote Lampen bleiben unbekannt.
            assert_eq!((s(ATR, &[]).master_caution, s(ATR, &[]).master_warning), (None, None));
            assert_eq!(s(ASOBO, &[("L:MSATR_FWS_MASTER_CAUT_LT", 1.0)]).master_caution, None);
            assert_eq!(s(MD11, &[("L:MD11_CAB_NOSMOKE_LT", 1.0)]).no_smoking_sign, Some(2));
            assert_eq!(s(MD11, &[]).no_smoking_sign, Some(0));
            for (m, name) in [
                (MD11, "L:MD11_OVHD_AICE_ENG1_ON_LT"),
                (MD11, "L:MD11_OVHD_AICE_ENG2_ON_LT"),
                (MD11, "L:MD11_OVHD_AICE_ENG3_ON_LT"),
                (BBS_LTU, "L:B757_OVHD_ANTI_ICE_L_ENG_BUTTON"),
                (BBS_LTU, "L:B757_OVHD_ANTI_ICE_R_ENG_BUTTON"),
            ] {
                assert_eq!(s(m, &[(name, 1.0)]).engine_anti_ice, Some(true), "{name}");
                assert_eq!(s(m, &[]).engine_anti_ice, Some(false), "{name}");
            }
            for (m, name) in [
                (MD11, "L:MD11_OVHD_AICE_WING_ON_LT"),
                (BBS_LTU, "L:B757_OVHD_ANTI_ICE_WING_BUTTON"),
                (FSL, "L:VC_OVHD_AI_WING_ANTI_ICE_BUTTON_BOT"),
            ] {
                assert_eq!(s(m, &[(name, 1.0)]).wing_anti_ice, Some(true), "{name}");
                assert_eq!(s(ASOBO, &[(name, 1.0)]).wing_anti_ice, Some(false), "{name}");
            }
            let bbs = s(BBS_LTU, &[("L:B757_MCP_LNAV_BUTTON", 1.0), ("L:B757_MCP_VNAV_BUTTON", 1.0), ("L:B757_MCP_SPD_BUTTON", 1.0)]);
            assert_eq!(fma(&bbs), (Some("LNAV"), Some("VNAV")));
            assert_eq!(bbs.fma_thrust_mode.as_deref(), Some("SPD"));
        }

        #[test]
        fn s4_138_a220_master_und_fg_submodi_oder_standard() {
            let snap = s(
                A220,
                &[
                    ("L:A22X AP Master", 1.0),
                    ("L:A22X FG LNAV", 1.0),
                    ("L:A22X FG Approach", 1.0),
                    ("AUTOPILOT HEADING LOCK", 1.0),
                ],
            );
            assert_eq!(snap.autopilot_master, Some(true));
            assert_eq!(snap.autopilot_nav, Some(true));
            assert_eq!(snap.autopilot_approach, Some(true));
            assert_eq!(snap.autopilot_heading, Some(true), "Standard per ODER");
            assert_eq!(snap.autopilot_altitude, Some(false));
        }

        #[test]
        fn s4_139_fss_fgp_lampen_oder_standard() {
            assert_eq!(s(FSS_E190, &[("L:FSS_EXX_FGC_LT_NAV", 1.0)]).autopilot_nav, Some(true));
            assert_eq!(s(FSS_E190, &[("L:FSS_EXX_FGC_LT_APP", 1.0)]).autopilot_approach, Some(true));
            assert_eq!(s(FSS_E190, &[("AUTOPILOT MASTER", 1.0)]).autopilot_master, Some(true));
            assert_eq!(s(FSS_E190, &[]).autopilot_master, Some(false));
        }

        #[test]
        fn s4_140_bluebird_mcp_lampen() {
            let snap = s(
                BBS_LTU,
                &[
                    ("L:B757_MCP_CMD_3_BUTTON", 1.0),
                    ("L:B757_MCP_HOLD_1_BUTTON", 1.0),
                    ("L:B757_MCP_HOLD_2_BUTTON", 1.0),
                    ("L:B757_MCP_LNAV_BUTTON", 1.0),
                    ("L:B757_MCP_LOC_BUTTON", 1.0),
                ],
            );
            assert_eq!(snap.autopilot_master, Some(true));
            assert_eq!(snap.autopilot_heading, Some(true));
            assert_eq!(snap.autopilot_altitude, Some(true));
            assert_eq!(snap.autopilot_nav, Some(true));
            assert_eq!(snap.autopilot_approach, Some(true), "LOC = Anflug");
            assert_eq!(s(BBS_LTU, &[]).autopilot_master, Some(false));
            assert_eq!(s(BBS_LTU, &[("AUTOPILOT MASTER", 1.0)]).autopilot_master, Some(true));
        }

        #[test]
        fn s4_141_fenix_lichter_und_strobe_zustand() {
            let l = |nl: f64| {
                let snap = s(FENIX, &[("L:S_OH_EXT_LT_NAV_LOGO", nl), ("L:S_OH_EXT_LT_BEACON", 1.0)]);
                (snap.light_nav, snap.light_logo, snap.light_beacon)
            };
            assert_eq!(l(0.0), (Some(false), Some(false), Some(true)));
            assert_eq!(l(1.0), (Some(true), Some(false), Some(true)));
            assert_eq!(l(2.0), (Some(true), Some(true), Some(true)));
            // AUTO und ON getrennt, beide als Strobe an.
            let auto = s(FENIX, &[("L:S_OH_EXT_LT_STROBE", 1.0)]);
            let on = s(FENIX, &[("L:S_OH_EXT_LT_STROBE", 2.0)]);
            assert_eq!((auto.light_strobe, auto.strobe_state), (Some(true), Some(1)));
            assert_eq!((on.light_strobe, on.strobe_state), (Some(true), Some(2)));
        }

        #[test]
        fn s4_142_lichter_fss_bluebird_a220() {
            // FSS: Logo ohne LVar → Standard.
            let fss = s(FSS_E190, &[("LIGHT LOGO", 1.0), ("LIGHT BEACON", 1.0)]);
            assert_eq!(fss.light_logo, Some(true));
            assert_eq!(fss.light_beacon, Some(false), "Overhead-LVar entscheidet");
            // BlueBird: LVar ODER Standard; die alte NAV-LVar ist nicht der Beacon.
            assert!(!hat_feld("L:B757_OVHD_BEACON"));
            assert_eq!(s(BBS_LTU, &[("LIGHT STROBE", 1.0)]).light_strobe, Some(true));
            assert_eq!(s(BBS_LTU, &[("L:B757_OVHD_NAV_LIGHTS", 1.0)]).light_nav, Some(true));
            // A220: Input-Event nur als ODER.
            let b = [("AIRLINER_OVH_LTS_BEACON", 1.0)];
            assert_eq!(mit_b(A220, &[("LIGHT BEACON", 0.0)], &b).light_beacon, Some(true));
            assert_eq!(mit_b(A220, &[("LIGHT BEACON", 1.0)], &[("AIRLINER_OVH_LTS_BEACON", 0.0)]).light_beacon, Some(true));
        }

        #[test]
        fn s4_143_strobe_zustand_je_muster() {
            assert_eq!(s(FSL, &[("L:VC_OVHD_EXTLT_Strobe_Switch", 15.0)]).strobe_state, None);
            for (roh, want) in [(0.0, 0u8), (10.0, 1), (20.0, 2)] {
                assert_eq!(s(FSL, &[("L:VC_OVHD_EXTLT_Strobe_Switch", roh)]).strobe_state, Some(want));
            }
            assert_eq!(mit_b(A350, &[("L:INI_LIGHTS_STROBE", 1.0)], &[]).strobe_state, Some(1), "LVar-Rueckfall");
            assert_eq!(s(A330, &[("L:INI_STROBE_LIGHT_SWITCH", 2.0)]).strobe_state, Some(0));
            assert_eq!(s(A32NX, &[("L:LIGHTING_STROBE_0", 0.0)]).strobe_state, Some(2));
            // A350: Event vor LVar, light_strobe bleibt Standard.
            let a350 = mit_b(A350, &[("L:INI_LIGHTS_STROBE", 2.0), ("LIGHT STROBE", 0.0)], &[("AIRLINER_LIGHTS_EXT_STROBE", 1.0)]);
            assert_eq!(a350.strobe_state, Some(1));
            assert_eq!(a350.light_strobe, Some(false));
            assert_eq!(
                a350.cockpit_rohwerte.unwrap().werte.get("L:INI_LIGHTS_STROBE"),
                Some(&2.0)
            );
            // A380: nur das Event.
            assert_eq!(mit_b(A380, &[], &[("AIRLINER_LIGHTS_EXT_STROBE", 0.0)]).strobe_state, Some(2));
            assert_eq!(mit_b(A380, &[("L:INI_LIGHTS_STROBE", 0.0)], &[]).strobe_state, None);
            // Ohne eigene Quelle kein Zustand.
            assert_eq!(s(ASOBO, &[("LIGHT STROBE", 1.0)]).strobe_state, None);
        }

        #[test]
        fn s4_149_apu_quellen_ersetzen_statt_oder() {
            let apu = |m: (&str, &str), w: &[(&str, f64)]| s(m, w).apu_switch;
            // Ersetzen: Standard „an", Profil-Quelle „aus" → aus.
            for (m, name) in [
                (FENIX, "L:S_OH_ELEC_APU_MASTER"),
                (BBS_LTU, "L:B757_OVHD_APU_SWITCH"),
                (A220, "L:A22X APU Switch"),
                (A350, "L:INI_APU_MASTER_SWITCH"),
                (A330, "L:INI_APU_MASTER_SWITCH"),
                (A346, "L:AB_VC_OVH_APU_MASTER_ON"),
                (FSL, "L:VC_OVHD_APU_Master_Button_BOT"),
                (FSS_E190, "L:FSS_EXX_OVHD_APU_MASTER"),
                (A32NX, "L:A32NX_OVHD_APU_MASTER_SW_PB_IS_ON"),
            ] {
                assert_eq!(apu(m, &[("APU SWITCH", 1.0), (name, 0.0)]), Some(false), "{}", m.0);
            }
            // A380: Event vor LVar.
            let a380 = mit_b(A380, &[("L:INI_APU_MASTER_SWITCH", 1.0)], &[("AIRLINER_APU_MASTER_SWITCH", 0.0)]);
            assert_eq!(a380.apu_switch, Some(false));
            // FA50: ODER, nicht ersetzen.
            assert_eq!(mit_b(FA50, &[("APU SWITCH", 1.0)], &[("CP_COSIDE_SYS_APU_BUTTON_MASTER", 0.0)]).apu_switch, Some(true));
            assert_eq!(mit_b(FA50, &[], &[("CP_COSIDE_SYS_APU_BUTTON_MASTER", 1.0)]).apu_switch, Some(true));
            // Sonst Standard.
            assert_eq!(apu(BARON, &[("APU SWITCH", 1.0)]), Some(true));
        }

        #[test]
        fn s4_150_pitot_auto_nur_mit_laufendem_triebwerk() {
            for (m, name) in [(FENIX, "L:S_OH_PROBE_HEAT"), (A346, "L:AB_OVH_ANTIICE_PROBEWINDOW")] {
                let p = |stellung: f64, laeuft: f64| {
                    s(m, &[(name, stellung), ("GENERAL ENG COMBUSTION:1", laeuft), ("PITOT HEAT", 1.0)]).pitot_heat
                };
                assert_eq!(p(0.0, 0.0), Some(false), "{} AUTO kalt", m.0);
                assert_eq!(p(0.0, 1.0), Some(true), "{} AUTO laeuft", m.0);
                assert_eq!(p(1.0, 0.0), Some(true), "{} ON", m.0);
            }
        }

        #[test]
        fn s4_151_fenix_batterie_eine_genuegt() {
            let b = |b1: f64, b2: f64| {
                s(FENIX, &[("L:S_OH_ELEC_BAT1", b1), ("L:S_OH_ELEC_BAT2", b2), ("ELECTRICAL MASTER BATTERY:1", 1.0)])
                    .battery_master
            };
            assert_eq!(b(0.0, 0.0), Some(false), "Standard ignoriert");
            assert_eq!(b(0.0, 1.0), Some(true));
            assert_eq!(b(1.0, 0.0), Some(true));
        }

        #[test]
        fn s4_152_enteisung_je_muster() {
            assert_eq!(s(FENIX, &[("L:S_OH_PNEUMATIC_ENG2_ANTI_ICE", 1.0)]).engine_anti_ice, Some(true));
            assert_eq!(s(FSL, &[("L:VC_OVHD_AI_Eng_1_Anti_Ice_Button", 1.0)]).engine_anti_ice, Some(true));
            assert_eq!(s(A346, &[("L:AB_OVH_ANTIICE_ENGR2", 1.0)]).engine_anti_ice, Some(true));
            assert_eq!(s(BARON, &[("ENG ANTI ICE:4", 1.0)]).engine_anti_ice, Some(true));
            assert_eq!(s(A346, &[("ENG ANTI ICE:1", 1.0)]).engine_anti_ice, Some(false), "Schalter ersetzen");
            assert_eq!(s(FENIX, &[("L:S_OH_PNEUMATIC_WING_ANTI_ICE", 1.0)]).wing_anti_ice, Some(true));
            assert_eq!(s(A346, &[("L:AB_OVH_ANTIICE_WING", 1.0)]).wing_anti_ice, Some(true));
            // A220: AUTO zaehlt, 0 faellt auf den Standard zurueck.
            assert_eq!(s(A220, &[("L:A22X Wing Anti Ice", 1.0)]).wing_anti_ice, Some(true));
            assert_eq!(s(A220, &[("L:A22X Wing Anti Ice", 0.0), ("STRUCTURAL DEICE SWITCH", 1.0)]).wing_anti_ice, Some(true));
            assert_eq!(s(A220, &[("L:A22X Wing Anti Ice", 0.0)]).wing_anti_ice, Some(false));
        }

        #[test]
        fn s4_153_schilder_auf_snapshot_konvention() {
            assert_eq!(s(FENIX, &[("L:S_OH_SIGNS", 1.0)]).seatbelts_sign, Some(2), "binaer, nicht AUTO");
            assert_eq!(s(FENIX, &[("L:S_OH_SIGNS", 0.0)]).seatbelts_sign, Some(0));
            for roh in [0.0, 1.0, 2.0] {
                assert_eq!(s(FENIX, &[("L:S_OH_SIGNS_SMOKING", roh)]).no_smoking_sign, Some(roh as u8));
            }
            assert_eq!(s(FENIX, &[("L:S_OH_SIGNS_SMOKING", 4.0)]).no_smoking_sign, Some(2));
            assert_eq!(s(A220, &[("L:A22X Seat Belt Lights", 3.0)]).seatbelts_sign, Some(2));
            assert_eq!(s(BBS_LTU, &[("L:B757_OVHD_SEATBELTS_SWITCH", 1.0)]).seatbelts_sign, Some(1));
        }

        #[test]
        fn s4_154_ini_gurte_event_vor_lvar_a330_zweistufig() {
            for m in [A350, A380] {
                let snap = mit_b(m, &[("L:INI_SEATBELTS_SWITCH", 2.0)], &[("AIRLINER_SIGNS_SEAT_BELTS", 0.0)]);
                assert_eq!(snap.seatbelts_sign, Some(2), "{} Event gewinnt", m.0);
                let lvar = mit_b(m, &[("L:INI_SEATBELTS_SWITCH", 1.0)], &[]);
                assert_eq!(lvar.seatbelts_sign, Some(1), "{} LVar Rueckfall", m.0);
            }
            assert_eq!(s(A330, &[("L:INI_SEATBELTS_SWITCH", 0.0)]).seatbelts_sign, Some(0));
            assert_eq!(s(A330, &[("L:INI_SEATBELTS_SWITCH", 1.0)]).seatbelts_sign, Some(2));
            assert_eq!(s(A330, &[("L:INI_SEATBELTS_SWITCH", 2.0)]).seatbelts_sign, None);
        }

        #[test]
        fn s4_155_gurte_je_muster() {
            assert_eq!(s(IFLY, &[("L:VC_Fasten_Belts_SW_VAL", 15.0)]).seatbelts_sign, None);
            assert_eq!(s(MD11, &[("L:MD11_OVHD_LTS_SEAT_BELTS_SW", 1.5)]).seatbelts_sign, None);
            assert_eq!(s(PHENOM, &[("L:FSR_300E_PAX_SWITCH_SETTING", 2.0)]).seatbelts_sign, Some(2));
            let p737 = runde3(PMDG737.0, PMDG737.1, Some(PFAD_738), &[("L:switch_104_73X", 150.0)]);
            assert_eq!(p737.seatbelts_sign, None, "Raster 50, hoechstens ON");
            assert_eq!(s(FSS_E190, &[("L:FSS_EXX_OVHD_PSGR_FSTN_BELT_SWITCH", 2.0)]).seatbelts_sign, Some(2));
            assert_eq!(mit_b(FA50, &[], &[("OVHD_INT_LT_BELTS", 1.0)]).seatbelts_sign, Some(2));
            assert_eq!(mit_b(FA50, &[], &[("OVHD_INT_LT_BELTS", 0.0)]).seatbelts_sign, Some(0));
            assert_eq!(mit_b(FA50, &[(STD_GURT, 1.0)], &[]).seatbelts_sign, None);
        }

        #[test]
        fn s4_156_standard_gurt_zwei_stufen_und_fehlend_none() {
            assert_eq!(s(ASOBO, &[(STD_GURT, 1.0)]).seatbelts_sign, Some(2));
            assert_eq!(s(ASOBO, &[(STD_GURT, 0.0)]).seatbelts_sign, Some(0));
            for m in [FSL, FENIX, IFLY, A350, A220] {
                // Bedient die SimVar nicht: ein AN dort darf nicht durchschlagen.
                let snap = s(m, &[(STD_GURT, 1.0), ("L:INI_SEATBELTS_SWITCH", 2.0)]);
                assert_ne!(snap.seatbelts_sign, Some(2), "{}", m.0);
            }
            let mut t = Telemetry::default();
            t.title = ASOBO.0.into();
            t.atc_model = ASOBO.1.into();
            t.std_cabin_seatbelts_alert = None;
            assert_eq!(telemetry_to_snapshot(t, Simulator::Msfs2024).seatbelts_sign, None);
        }

        #[test]
        fn s4_158_autobrake_fenix_a346_fbw_bluebird() {
            let fx = |lo: f64, med: f64, max: f64| {
                s(FENIX, &[("L:I_MIP_AUTOBRAKE_LO_L", lo), ("L:I_MIP_AUTOBRAKE_MED_L", med), ("L:I_MIP_AUTOBRAKE_MAX_L", max)])
                    .autobrake
            };
            assert_eq!(fx(1.0, 1.0, 1.0).as_deref(), Some("MAX"));
            assert_eq!(fx(1.0, 1.0, 0.0).as_deref(), Some("MED"));
            assert_eq!(fx(1.0, 0.0, 0.0).as_deref(), Some("LO"));
            assert_eq!(fx(0.0, 0.0, 0.0).as_deref(), Some("OFF"));
            assert_eq!(s(A32NX, &[("L:A32NX_AUTOBRAKES_ARMED_MODE", 4.0)]).autobrake, None);
            assert_eq!(s(FBW_A380X, &[("L:A32NX_AUTOBRAKES_ARMED_MODE", 0.0)]).autobrake.as_deref(), Some("DISARM"));
            assert_eq!(s(BBS_LTU, &[("L:BBS_AUTOBRAKE_KNOB", 7.0)]).autobrake.as_deref(), Some("MAX"));
        }

        #[test]
        fn s4_159_autobrake_a350_a330_a340() {
            let a350 = |lvar: f64, b: &[(&str, f64)]| mit_b(A350, &[("L:INI_AUTOBRAKE_ARMED", lvar)], b).autobrake;
            assert_eq!(a350(0.0, &[("AIRLINER_LDG_AUTO_BRK", 1.0)]).as_deref(), Some("ARMED"));
            assert_eq!(a350(1.0, &[("AIRLINER_LDG_AUTO_BRK", 0.0)]).as_deref(), Some("OFF"), "Event gewinnt");
            assert_eq!(a350(1.0, &[]).as_deref(), Some("ARMED"));
            let a330 = mit_b(A330, &[], &[("AIRLINER_AUTOBRK_LO", 1.0)]);
            assert_eq!(a330.autobrake, None, "Kippzustaende, kein Ratewert");
            assert_eq!(s(A340, &[("L:INI_AUTOBRAKE_LEVEL", 2.0)]).autobrake.as_deref(), Some("#2"));
        }

        #[test]
        fn s4_160_autobrake_md11_ifly_fsl_a220_fss_pmdg() {
            for (roh, want) in [(0.0, "RTO"), (10.0, "OFF"), (20.0, "1"), (30.0, "2"), (40.0, "3"), (50.0, "MAX")] {
                assert_eq!(s(IFLY, &[("L:VC_Autobrake_SW_VAL", roh)]).autobrake.as_deref(), Some(want));
            }
            // FSL: Zustand != 0, nicht > 50; keine Taste → None.
            assert_eq!(s(FSL, &[("L:VC_MIP_BRAKES_AUTOBRK_MED_Button_BOT", 1.0)]).autobrake.as_deref(), Some("MED"));
            assert_eq!(
                s(FSL, &[("L:VC_MIP_BRAKES_AUTOBRK_LO_Button_BOT", 1.0), ("L:VC_MIP_BRAKES_AUTOBRK_MAX_Button_BOT", 1.0)])
                    .autobrake
                    .as_deref(),
                Some("LO")
            );
            assert_eq!(s(FSL, &[]).autobrake, None);
            assert_eq!(s(MD11, &[("L:MD11_CTR_AUTOBRAKE_SW", 4.0)]).autobrake.as_deref(), Some("MAX"));
            let p737 = |roh: f64| runde3(PMDG737.0, PMDG737.1, Some(PFAD_738), &[("L:switch_460_73X", roh)]).autobrake;
            assert_eq!(p737(10.0).as_deref(), Some("OFF"));
            assert_eq!(p737(60.0), None, "hoechstens Raste 5");
        }

        #[test]
        fn s4_162_fahrwerk_nur_a346_aus_dem_hebel() {
            for m in [ASOBO, FENIX, A350] {
                let snap = s(m, &[("GEAR POSITION", 0.5), ("L:AB_MPL_LANDING_GEAR_SELECTOR_LEVER", 1.0)]);
                assert_eq!(snap.gear_position, 0.5, "{}", m.0);
            }
        }

        #[test]
        fn s4_163_a220_klappenhebel_beobachtete_skala() {
            let k = |roh: f64| s(A220, &[("L:A22X Flap Lever", roh)]).flaps_position;
            assert!((k(0.6) - 0.6).abs() < 1e-6, "schon normalisiert");
            assert!((k(3.0) - 0.6).abs() < 1e-6, "Doku-Skala 0-5");
            assert_eq!(k(1.0), 1.0, "exakt 1.0 = beobachtete Skala FULL");
            assert_eq!(k(6.0), 1.0, "geklemmt");
            assert!((k(1.5) - 0.3).abs() < 1e-6, "knapp ueber 1 = Doku-Skala");
        }

        #[test]
        fn s4_166_athr_nur_mit_belegter_quelle() {
            assert_eq!(s(A346, &[("L:AB_AP_ATHR_LIGHT_ON", 1.0)]).autothrottle_on, Some(true));
            assert_eq!(s(A350, &[("L:INI_ATHR_LIGHT", 0.0)]).autothrottle_on, Some(false));
            assert_eq!(s(FENIX, &[("L:S_FCU_ATHR", 1.0)]).autothrottle_on, Some(false));
            for m in [ASOBO, BARON] {
                assert_eq!(s(m, &[("L:INI_ATHR_LIGHT", 1.0)]).autothrottle_on, None, "{}", m.0);
            }
            assert_eq!(s(A330, &[("L:INI_ATHR_LIGHT", 1.0)]).autothrottle_on, Some(true));
            assert_eq!(s(A330, &[]).autothrottle_on, None);
            // A380: „aus“ erst, wenn die Lampe einmal geleuchtet hat.
            assert_eq!(s(A380, &[("L:INI_ATHR_LIGHT", 1.0)]).autothrottle_on, Some(true));
            assert_eq!(s(A380, &[]).autothrottle_on, None);
            assert_eq!(s(FSS_E190, &[("L:FSS_EXX_FGC_LT_AT", 1.0)]).autothrottle_on, Some(true));
            assert_eq!(s(FSS_E190, &[("L:INI_ATHR_LIGHT", 1.0)]).autothrottle_on, Some(false));
        }

        #[test]
        fn s4_167_fbw_athr_nur_aktiv_ist_an() {
            let a = |v: f64| s(A32NX, &[("L:A32NX_AUTOTHRUST_STATUS", v)]).autothrottle_on;
            assert_eq!(a(0.0), None, "kein Phantom-OFF");
            assert_eq!(a(1.0), Some(false));
            assert_eq!(a(2.0), Some(true));
        }

        #[test]
        fn s4_168_athr_md11_ifly_fsl_fa50_a220() {
            assert_eq!(s(MD11, &[("L:MD11_ATS_STATE", 0.4)]).autothrottle_on, Some(false));
            assert_eq!(s(IFLY, &[("L:VC_AT_ARM_LIGHT_VAL", 1.0)]).autothrottle_on, Some(true));
            assert_eq!(s(FSL, &[("L:VC_GSLD_FCU_ATHR_Brt_Lt", 9.0)]).autothrottle_on, Some(false));
            assert_eq!(s(FSL, &[("L:VC_GSLD_FCU_ATHR_Brt_Lt", 60.0)]).autothrottle_on, Some(true));
            assert_eq!(s(FA50, &[("L:CTL_FA50_AUTOTHROTTLE_ACTIVE", 1.0)]).autothrottle_on, Some(true));
            assert_eq!(s(FA50, &[]).autothrottle_on, Some(false));
            assert_eq!(s(A220, &[("L:A22X AT Master", 1.0)]).autothrottle_on, Some(true));
        }

        #[test]
        fn s4_169_fma_quellen_je_profil() {
            assert_eq!(s(A32NX, &[("L:A32NX_FMA_LATERAL_MODE", 20.0)]).fma_lateral_mode.as_deref(), Some("NAV"));
            assert_eq!(s(A340, &[("L:INI_PITCH_MODE", 3.0)]).fma_vertical_mode.as_deref(), Some("#3"));
            let fa50 = s(FA50, &[("L:EFIS_C86C_FMA_SLOT_LAT_ACTIVE", 4.0), ("L:EFIS_C86C_FMA_SLOT_LAT_ARMED", 3.0)]);
            assert_eq!(fa50.fma_lateral_mode.as_deref(), Some("HDG (arm LOC)"));
            assert_eq!(s(A220, &[("L:A22X FG Altitude", 1.0)]).fma_vertical_mode.as_deref(), Some("ALT"));
            // Schub-Label nur FBW/INI.
            assert_eq!(s(A32NX, &[("L:A32NX_AUTOTHRUST_MODE", 7.0)]).fma_thrust_mode.as_deref(), Some("SPEED"));
            assert_eq!(s(A350, &[("L:INI_THROTTLE_MODE_ACTIVE", 2.0)]).fma_thrust_mode.as_deref(), Some("#2"));
            for m in [FA50, A220, FENIX] {
                let snap = s(m, &[("L:A32NX_AUTOTHRUST_MODE", 7.0), ("L:INI_THROTTLE_MODE_ACTIVE", 2.0)]);
                assert_eq!(snap.fma_thrust_mode, None, "{}", m.0);
            }
        }

        #[test]
        fn s4_171_v_speed_quellen() {
            assert_eq!(s(MD11, &[("L:MD11_V1", 150.0)]).v1_kt, Some(150.0));
            assert_eq!(s(A32NX, &[("L:INI_V1", 150.0), ("L:N_MISC_PERF_TO_V1", 150.0)]).v1_kt, None, "FBW kein V1");
            assert_eq!(s(A220, &[("L:FMS_VR_PERF", 130.0)]).vr_kt, Some(130.0));
            assert_eq!(s(MD11, &[("L:MD11_V2", 160.0)]).v2_kt, Some(160.0));
            assert_eq!(s(A220, &[("L:A32NX_SPEEDS_VLS", 120.0), ("L:INI_VLS_SPEED", 120.0)]).vls_kt, None);
            assert_eq!(s(A220, &[("L:FMS_FLEX_PERF", 45.0)]).flex_temp_c, Some(45.0));
            let fx = s(FENIX, &[("L:N_MISC_PERF_TO_FLEX", 50.0), ("L:INI_LEVER_IN_FLEX_MCT", 1.0)]);
            assert_eq!(fx.flex_temp_c, Some(50.0));
            assert_eq!(fx.thrust_gate, None, "Gate nur INI");
        }

        #[test]
        fn s4_174_master_caution_warning_quellen() {
            assert_eq!(s(FENIX, &[("L:I_MIP_MASTER_CAUTION_CAPT", 1.0)]).master_caution, Some(true));
            assert_eq!(s(A350, &[("L:INI_MASTER_WARNING_CAPT_TOP", 1.0)]).master_warning, Some(true));
            assert_eq!(s(A346, &[("L:AB_MPL_Master_Caution_Light", 1.0)]).master_caution, Some(true));
            assert_eq!(s(FSL, &[("L:VC_GSLD_CP_Warning_Button_BOT", 1.0)]).master_warning, Some(true));
            let fa50 = s(FA50, &[("L:CTL_FA50_LIGHT_WARN_FIRE_ENG3", 1.0)]);
            assert_eq!(fa50.master_warning, Some(true), "drittes Triebwerk");
            assert_eq!(fa50.master_caution, None);
            assert_eq!(s(A220, &[("L:A22X Warning PBA", 1.0)]).master_warning, Some(true));
            assert_eq!(s(ASOBO, &[("L:I_MIP_MASTER_CAUTION_CAPT", 1.0)]).master_caution, None);
        }

        #[test]
        fn s4_175_managed_punkte() {
            assert_eq!(s(FENIX, &[("L:I_FCU_SPEED_MANAGED", 1.0)]).managed_speed, Some(true));
            assert_eq!(s(A32NX, &[("L:A32NX_FCU_HDG_MANAGED_DOT", 1.0)]).managed_heading, Some(true));
            assert_eq!(s(A346, &[("L:TLS_FCU_SPD_MANAGED", 1.0)]).managed_speed, Some(true));
            assert_eq!(s(FSL, &[("L:FSL_FCU_ALT_MANAGED", 1.0)]).managed_altitude, Some(true));
            assert_eq!(s(A346, &[("L:TLS_FCU_VS_MANAGED", 0.0)]).managed_altitude, Some(false));
            let fx = s(FENIX, &[("L:I_FCU_HEADING_MANAGED", 1.0), ("L:I_FCU_ALTITUDE_MANAGED", 1.0)]);
            assert_eq!((fx.managed_heading, fx.managed_altitude), (Some(true), Some(true)));
            let fbw = s(A32NX, &[("L:A32NX_FCU_SPD_MANAGED_DOT", 1.0), ("L:A32NX_FCU_ALT_MANAGED", 1.0)]);
            assert_eq!((fbw.managed_speed, fbw.managed_altitude), (Some(true), Some(true)));
            assert_eq!(s(A346, &[("L:TLS_FCU_HDG_MANAGED", 1.0)]).managed_heading, Some(true));
            let fsl = s(FSL, &[("L:FSL_FCU_SPD_MANAGED", 1.0), ("L:FSL_FCU_HDG_MANAGED", 1.0)]);
            assert_eq!((fsl.managed_speed, fsl.managed_heading), (Some(true), Some(true)));
            for m in [ASOBO, A350, IFLY] {
                assert_eq!(s(m, &[("L:I_FCU_SPEED_MANAGED", 1.0)]).managed_speed, None, "{}", m.0);
            }
        }

        #[test]
        fn s4_176_umkehrschub_schwellen() {
            assert_eq!(s(A346, &[("L:TLS_ENG4_REVERSER_RATIO", 0.051)]).reverser_deployed, Some(true));
            assert_eq!(s(IFLY, &[("L:Animation_Engine_1_Reverser_VAL", 0.1)]).reverser_deployed, Some(false));
            assert_eq!(s(IFLY, &[("L:Animation_Engine_1_Reverser_VAL", 0.11)]).reverser_deployed, Some(true));
            assert_eq!(s(A220, &[("L:A22X Engine 2 Reverser", 0.11)]).reverser_deployed, Some(true));
            let p737 = runde3(PMDG737.0, PMDG737.1, Some(PFAD_738), &[("L:Animation_Engine_1_Reverser_VAL", 1.0)]);
            assert_eq!(p737.reverser_deployed, Some(false), "PMDG: Flugmodell, mit SDK der SDK-Merge");
        }

        #[test]
        fn s4_177_warnfelder_nie_some_false() {
            let ruhig = s(A220, &[]);
            assert_eq!(ruhig.takeoff_config_warning, None);
            assert_eq!(ruhig.below_gs_alert, None);
            let ruf = s(A220, &[("L:A22X Aural Config Trim", 1.0), ("L:A22X Aural Glideslope", 1.0)]);
            assert_eq!(ruf.takeoff_config_warning, Some(true));
            assert_eq!(ruf.below_gs_alert, Some(true));
            // Andere Muster: die A220-Aurals wirken nicht.
            assert_eq!(s(ASOBO, &[("L:A22X Aural Config Trim", 1.0)]).takeoff_config_warning, None);
        }

        #[test]
        fn s4_178_bodenstoerklappen() {
            assert_eq!(s(A32NX, &[("L:A32NX_SPOILERS_GROUND_SPOILERS_ACTIVE", 1.0)]).ground_spoilers_active, Some(true));
            assert_eq!(s(A350, &[("L:INI_SPOILERS_GROUND_SPOILERS_ACTIVE", 1.0)]).ground_spoilers_active, Some(true));
            let ifly = |boden: f64| {
                s(IFLY, &[("SIM ON GROUND", boden), ("L:VC_FLTCTRL_LIGHT_SPEEDBRAKES_EXTENDED_LIGHT_VAL", 1.0)])
                    .ground_spoilers_active
            };
            assert_eq!(ifly(1.0), Some(true));
            assert_eq!(ifly(0.0), Some(false), "in der Luft Flight-Spoiler");
            assert_eq!(s(A346, &[("L:TLS_SPD_BRK_LEVER_POS", 1.0)]).ground_spoilers_active, None);
        }

        #[test]
        fn s4_181_spoiler_armed_standard_oder_profil() {
            assert_eq!(s(A32NX, &[("L:A32NX_SPOILERS_ARMED", 1.0)]).spoilers_armed, Some(true));
            assert_eq!(s(A32NX, &[("SPOILERS ARMED", 1.0)]).spoilers_armed, Some(true));
            assert_eq!(s(A346, &[("L:TLS_SPOILER_LEVER_ARMED", 1.0)]).spoilers_armed, Some(true));
            assert_eq!(s(FENIX, &[("L:A_FC_SPEEDBRAKE", 0.0)]).spoilers_armed, Some(true), "0 = ARMED");
            assert_eq!(s(FENIX, &[("L:A_FC_SPEEDBRAKE", 1.0)]).spoilers_armed, Some(false), "1 = RET");
            assert_eq!(s(A330, &[("L:INI_SPOILERS_ARMED", 1.0)]).spoilers_armed, Some(true));
            assert_eq!(s(A380, &[("L:INI_SPOILERS_ARMED", 1.0)]).spoilers_armed, Some(true));
            let p777 = |roh: f64| runde3(PMDG777.0, PMDG777.1, Some(PFAD_77W), &[("L:switch_498_a", roh)]).spoilers_armed;
            assert_eq!(p777(204.0), Some(true));
            assert_eq!(p777(206.0), Some(false));
            assert_eq!(s(IFLY, &[("L:VC_Spoiler_Lever_VAL", 30.0)]).spoilers_armed, Some(true));
            assert_eq!(s(IFLY, &[("L:VC_Spoiler_Lever_VAL", 41.0)]).spoilers_armed, Some(false));
            for m in [A220, PHENOM, FSS_E190] {
                assert_eq!(s(m, &[("SPOILERS ARMED", 1.0)]).spoilers_armed, None, "{}", m.0);
            }
        }

        #[test]
        fn s4_182_transponder_quellen() {
            for (roh, want) in [(0.0, "STBY"), (1.0, "ALT-OFF"), (2.0, "XPNDR"), (3.0, "TA"), (4.0, "TA-RA")] {
                assert_eq!(s(BBS_LTU, &[("L:B757_PED_TCAS_MODE_KNOB", roh)]).xpdr_mode_label.as_deref(), Some(want));
            }
            // A330 TCAS 2 = TA-RA (A350: 2 = TA/RA, 3 = TA).
            let a330 = s(A330, &[("L:INI_TCAS_STBY_STATE", 1.0), ("L:INI_tcas_mode_pedestal", 1.0)]);
            assert_eq!(a330.xpdr_mode_label.as_deref(), Some("TA"));
            assert_eq!(s(IFLY, &[("L:VC_Transponder_Mode_SW_VAL", 15.0)]).xpdr_mode_label, None);
            let p737 = runde3(PMDG737.0, PMDG737.1, Some(PFAD_738), &[("L:switch_800_73X", 15.0)]);
            assert_eq!(p737.xpdr_mode_label, None, "zwischen den Rasten");
            let fx = s(FENIX, &[("L:S_XPDR_OPERATION", 1.0), ("L:S_XPDR_MODE", 2.0)]);
            assert_eq!(fx.xpdr_mode_label.as_deref(), Some("TA-RA"));
            let a346 = s(A346, &[("L:AB_PDS_XPDR_STBY_AUTO_ON", 1.0), ("L:AB_PDS_XPDR_STBY_TA_TARA", 0.0)]);
            assert_eq!(a346.xpdr_mode_label.as_deref(), Some("XPNDR"));
            let a330 = s(A330, &[("L:INI_TCAS_STBY_STATE", 2.0), ("L:INI_tcas_mode_pedestal", 2.0)]);
            assert_eq!(a330.xpdr_mode_label.as_deref(), Some("TA-RA"));
            assert_eq!(s(MD11, &[("L:md11_ped_xpndr_mode_kb", 2.0)]).xpdr_mode_label.as_deref(), Some("TA"));
            let fsl = s(FSL, &[("L:VC_PED_ATCXPDR_ON_OFF_Switch", 0.0), ("L:VC_PED_ATCXPDR_MODE_SWITCH", 20.0)]);
            assert_eq!(fsl.xpdr_mode_label, None, "Transponder aus");
            assert_eq!(s(IFLY, &[("L:VC_Transponder_Mode_SW_VAL", 30.0)]).xpdr_mode_label.as_deref(), Some("TA-RA"));
            let p30 = runde3(PMDG737.0, PMDG737.1, Some(PFAD_738), &[("L:switch_800_73X", 30.0)]);
            assert_eq!(p30.xpdr_mode_label.as_deref(), Some("TA"));
        }

        #[test]
        fn s4_183_a350_tcas_null_ueber_transponder_state() {
            let mit = |state: f64| {
                s(A350, &[("L:INI_tcas_mode_pedestal", 0.0), ("TRANSPONDER STATE:1", state)]).xpdr_mode_label
            };
            assert_eq!(mit(1.0).as_deref(), Some("STBY"));
            assert_eq!(mit(5.0).as_deref(), Some("ALT"));
            // Ohne Standard-Wert keine Aussage.
            let ohne = parse_mit_eingaben(
                &runde2_puffer(A350.0, A350.1, &[("L:INI_tcas_mode_pedestal", 0.0)]),
                Simulator::Msfs2024,
                None,
                &std::collections::BTreeMap::new(),
                &OptionaleWerte::default(),
                &[],
                &mut StandardAnschnallSperre::offen(),
            );
            assert_eq!(ohne.xpdr_mode_label, None);
        }

        #[test]
        fn s4_184_fa50_und_a32nx_transponder_gemessen() {
            let fa50 = |state: f64, knopf: Option<f64>| {
                let b: Vec<(&str, f64)> = knopf.map(|k| ("PDSTL_KNOB_MODE_SELECTOR", k)).into_iter().collect();
                mit_b(FA50, &[("TRANSPONDER STATE:1", state)], &b).xpdr_mode_label
            };
            assert_eq!(fa50(0.0, None).as_deref(), Some("OFF"));
            assert_eq!(fa50(1.0, Some(1.0)).as_deref(), Some("STBY"));
            assert_eq!(fa50(4.0, Some(1.0)).as_deref(), Some("TA-RA"));
            assert_eq!(fa50(4.0, Some(2.0)).as_deref(), Some("TA"));
            assert_eq!(fa50(4.0, Some(3.0)).as_deref(), Some("ALT"));
            let a32nx = |state: f64| s(A32NX, &[("TRANSPONDER STATE:1", state)]).xpdr_mode_label;
            assert_eq!(a32nx(1.0).as_deref(), Some("STBY"));
            assert_eq!(a32nx(5.0).as_deref(), Some("GND"));
            for (tcas, want) in [(0.0, "ALT"), (1.0, "TA"), (2.0, "TA-RA")] {
                let snap = s(A32NX, &[("TRANSPONDER STATE:1", 4.0), ("L:A32NX_SWITCH_TCAS_POSITION", tcas)]);
                assert_eq!(snap.xpdr_mode_label.as_deref(), Some(want), "TCAS {tcas}");
            }
            assert_eq!(fa50(4.0, Some(0.0)).as_deref(), Some("ALT"), "Knopf STBY: kein TCAS-Label");
        }

        #[test]
        fn s4_185_standard_state_3_heisst_on_nur_ohne_eigenes_label() {
            assert_eq!(s(FSS_E190, &[("TRANSPONDER STATE:1", 3.0)]).xpdr_mode_label.as_deref(), Some("ON"));
            // Eigenes Label hat Vorrang vor dem Standard.
            let a330 = s(A330, &[("L:INI_TCAS_STBY_STATE", 2.0), ("L:INI_tcas_mode_pedestal", 2.0), ("TRANSPONDER STATE:1", 3.0)]);
            assert_eq!(a330.xpdr_mode_label.as_deref(), Some("TA-RA"));
            // Nicht bedient (iFly): kein Rueckfall.
            assert_eq!(s(IFLY, &[("L:VC_Transponder_Mode_SW_VAL", 15.0), ("TRANSPONDER STATE:1", 3.0)]).xpdr_mode_label, None);
        }

        #[test]
        fn s4_186_baro_std_nur_fenix_und_fsl() {
            assert_eq!(s(FENIX, &[("L:S_FCU_EFIS1_BARO_STD", 1.0)]).baro_std, Some(true));
            assert_eq!(s(FENIX, &[]).baro_std, Some(false));
            assert_eq!(s(FSL, &[("L:FSL_EFIS_CPT_BARO_STD", 1.0)]).baro_std, Some(true));
            assert_eq!(s(A350, &[("L:S_FCU_EFIS1_BARO_STD", 1.0)]).baro_std, None);
        }

        #[test]
        fn s4_188_rohwerte_nur_zur_gegenprobe() {
            let a350 = s(A350, &[("L:INI_AUTOBRAKE_LEVEL", 4.0), ("L:INI_AUTOBRAKE_ENGAGED", 1.0)]);
            let roh = a350.cockpit_rohwerte.unwrap().werte;
            for k in ["L:INI_AUTOBRAKE_LEVEL", "L:INI_AUTOBRAKE_ENGAGED", "L:INI_AUTOBRAKE_DISCONNECTED", "AUTO BRAKE SWITCH CB"] {
                assert!(roh.contains_key(k), "{k}");
            }
            let a380 = s(A380, &[("L:INI_AUTOBRAKE_ARMED", 1.0)]).cockpit_rohwerte.unwrap().werte;
            assert_eq!(a380.get("L:INI_AUTOBRAKE_ARMED"), Some(&1.0));
            // Fremde Input-Events nicht, Positivliste mit Praefix B:.
            let erlaubt = crate::eingabe_events::POSITIVLISTE[0];
            let mit = mit_b(ASOBO, &[], &[(erlaubt, 1.0), ("NICHT_IN_DER_LISTE", 1.0)]);
            let w = mit.cockpit_rohwerte.unwrap().werte;
            assert!(w.contains_key(&format!("B:{erlaubt}")));
            assert!(!w.keys().any(|k| k.contains("NICHT_IN_DER_LISTE")));
            // Der aircraft.cfg-Pfad laeuft mit.
            let p = runde3(ASOBO.0, ASOBO.1, Some(PFAD_738), &[]);
            assert_eq!(p.cockpit_rohwerte.unwrap().cfg_pfad.as_deref(), Some(PFAD_738));
        }

        #[test]
        fn s4_191_geschwindigkeit_negativ_auf_null() {
            let snap = s(FENIX, &[("AIRSPEED INDICATED", -3.0), ("AIRSPEED TRUE", -2.0)]);
            assert_eq!(snap.indicated_airspeed_kt, 0.0);
            assert_eq!(snap.true_airspeed_kt, 0.0);
            let snap = s(FENIX, &[("AIRSPEED INDICATED", 140.0), ("AIRSPEED TRUE", 150.0)]);
            assert_eq!(snap.indicated_airspeed_kt, 140.0);
            assert_eq!(snap.true_airspeed_kt, 150.0);
        }

        #[test]
        fn vatsim_funkfeld_standby_senden_hoeren() {
            let snap = s(ASOBO, &[
                ("COM STANDBY FREQUENCY:1", 124.725), ("COM STANDBY FREQUENCY:2", 0.0),
                ("COM TRANSMIT:1", 0.0), ("COM TRANSMIT:2", 1.0),
                ("COM RECEIVE:1", 1.0), ("COM RECEIVE:2", 0.0),
            ]);
            assert!((snap.com1_standby_mhz.unwrap() - 124.725).abs() < 1e-4);
            assert_eq!(snap.com2_standby_mhz, None);
            assert_eq!(snap.com_sendet, Some(2));
            assert_eq!(snap.com1_hoert, Some(true));
            assert_eq!(snap.com2_hoert, Some(false));
            // Gegenprobe: beide senden ist kein eindeutiger Zustand
            assert_eq!(s(ASOBO, &[("COM TRANSMIT:1", 1.0), ("COM TRANSMIT:2", 1.0)]).com_sendet, None);
            assert_eq!(com_sendet(None, None), None);
            assert_eq!(com_sendet(Some(1.0), None), Some(1));
        }

        #[test]
        fn f6_fenix_rmp_vor_der_simvar() {
            let snap = s(FENIX, &[
                ("COM ACTIVE FREQUENCY:1", 122.8), ("COM STANDBY FREQUENCY:1", 121.5),
                ("L:N_PED_RMP1_ACTIVE", 124725.0), ("L:N_PED_RMP1_STDBY", 118100.0),
                ("L:N_PED_RMP2_ACTIVE", 121500.0), ("L:N_PED_RMP2_STDBY", -1.0),
            ]);
            assert!((snap.com1_mhz.unwrap() - 124.725).abs() < 1e-3);
            assert!((snap.com1_standby_mhz.unwrap() - 118.1).abs() < 1e-3);
            assert!((snap.com2_mhz.unwrap() - 121.5).abs() < 1e-3);
            // RMP ohne Strom (-1): keine erfundene Frequenz, Rueckfall auf die SimVar (hier leer).
            assert_eq!(snap.com2_standby_mhz, None);
            // Gegenprobe: fremdes Muster ignoriert die L-Variable.
            let fremd = s(ASOBO, &[("COM ACTIVE FREQUENCY:1", 122.8), ("L:N_PED_RMP1_ACTIVE", 124725.0)]);
            assert!((fremd.com1_mhz.unwrap() - 122.8).abs() < 1e-4);
        }

        #[test]
        fn f7_com_strom_aus_navcom_kreis_oder_fenix_rmp() {
            // Avionik-Hauptschalter aus, Funkkreis an (Airliner ohne den Schalter): Strom da.
            let a = s(ASOBO, &[("AVIONICS MASTER SWITCH", 0.0), ("CIRCUIT NAVCOM1 ON", 1.0)]);
            assert_eq!(a.com_strom, Some(true));
            assert_eq!(s(ASOBO, &[("AVIONICS MASTER SWITCH", 1.0), ("CIRCUIT NAVCOM1 ON", 0.0)]).com_strom, Some(false));
            // Kreis nicht geliefert (optionale Definition abgelehnt): unbekannt, nicht „aus“.
            assert_eq!(com_strom(false, None, None), None);
            // Fenix: RMP zeigt ohne Strom -1, mit Strom eine Frequenz; geht vor dem Kreis.
            assert_eq!(s(FENIX, &[("L:N_PED_RMP1_ACTIVE", 122800.0), ("CIRCUIT NAVCOM1 ON", 0.0)]).com_strom, Some(true));
            assert_eq!(s(FENIX, &[("L:N_PED_RMP1_ACTIVE", -1.0), ("CIRCUIT NAVCOM1 ON", 1.0)]).com_strom, Some(false));
            assert_eq!(com_strom(true, None, Some(1.0)), Some(true));
        }

        #[test]
        fn s4_197_funk_roh_auch_beim_fenix() {
            let snap = s(FENIX, &[("COM ACTIVE FREQUENCY:1", 122.8), ("NAV ACTIVE FREQUENCY:2", 110.3)]);
            assert!((snap.com1_mhz.unwrap() - 122.8).abs() < 1e-4);
            assert!((snap.nav2_mhz.unwrap() - 110.3).abs() < 1e-4);
            assert_eq!(s(FENIX, &[("COM ACTIVE FREQUENCY:1", 0.0)]).com1_mhz, None);
        }

        #[test]
        fn s4_199_athr_als_arm_nur_beim_ifly() {
            assert!(s(IFLY, &[]).autothrottle_is_arm);
            for m in [FENIX, FSL, MD11, A220, ASOBO] {
                assert!(!s(m, &[]).autothrottle_is_arm, "{}", m.0);
            }
        }

        #[test]
        fn s4_201_phenom_ohne_apu() {
            let ph = s(PHENOM, &[("APU SWITCH", 1.0), ("APU PCT RPM", 100.0)]);
            assert_eq!(ph.apu_switch, None);
            assert_eq!(ph.apu_pct_rpm, None);
            let std = s(BARON, &[("APU SWITCH", 1.0), ("APU PCT RPM", 100.0)]);
            assert_eq!(std.apu_switch, Some(true));
            assert_eq!(std.apu_pct_rpm, Some(100.0));
        }

        // ------- Block 2: Landebewertung, Bahn, Sprit, Kabine (P-16.01) -------

        #[test]
        fn s4_072_vs0_mitgeschrieben_autobrake_cb_nur_roh_gurte_als_rueckfall() {
            let snap = s(
                ASOBO,
                &[
                    ("DESIGN SPEED VS0", 110.0),
                    ("AUTO BRAKE SWITCH CB", 3.0),
                    ("CABIN SEATBELTS ALERT SWITCH", 1.0),
                ],
            );
            assert_eq!(snap.design_vs0_kt, Some(110.0));
            let roh = snap.cockpit_rohwerte.clone().unwrap();
            assert_eq!(roh.werte.get("AUTO BRAKE SWITCH CB"), Some(&3.0));
            assert_eq!(roh.werte.get("CABIN SEATBELTS ALERT SWITCH"), Some(&1.0));
            // Der CB-Wert ist nur roh: er erzeugt keine Autobrake-Stellung.
            assert_eq!(snap.autobrake, s(ASOBO, &[]).autobrake);
        }

        #[test]
        fn s4_083_touchdown_felder_in_eigener_definition() {
            for td in TOUCHDOWN_FIELDS {
                assert!(!hat_feld(td.name), "{} gehoert nicht in die Hauptdefinition", td.name);
                assert!(!OPTIONALE_FELDER.iter().any(|f| f.name == td.name));
            }
            let soll = [
                ("PLANE TOUCHDOWN NORMAL VELOCITY", "feet per second"),
                ("PLANE TOUCHDOWN PITCH DEGREES", "degrees"),
                ("PLANE TOUCHDOWN BANK DEGREES", "degrees"),
                ("PLANE TOUCHDOWN HEADING DEGREES MAGNETIC", "degrees"),
                ("PLANE TOUCHDOWN LATITUDE", "radians"),
                ("PLANE TOUCHDOWN LONGITUDE", "radians"),
            ];
            let ist: Vec<(&str, &str)> = TOUCHDOWN_FIELDS.iter().map(|f| (f.name, f.unit)).collect();
            assert_eq!(ist, soll);
            // Ein vollstaendiger Block wird in Feldreihenfolge gelesen …
            let mut b = Vec::new();
            for v in [-4.0f64, 3.5, -1.0, 270.0, 0.87, 0.15] {
                b.extend_from_slice(&v.to_le_bytes());
            }
            let td = Touchdown::from_block(&b);
            assert_eq!((td.vs_fps, td.pitch_deg, td.bank_deg), (-4.0, 3.5, -1.0));
            assert_eq!((td.heading_mag_deg, td.lat_rad, td.lon_rad), (270.0, 0.87, 0.15));
            // … ein abgelehnter (leerer) Block erfindet nichts.
            assert!(Touchdown::from_block(&[]).is_uninitialised());
        }

        #[test]
        fn s4_084_touchdown_ohne_sinkrate_gilt_als_nicht_initialisiert() {
            let spawn = Touchdown {
                vs_fps: 0.0,
                pitch_deg: 2.0,
                heading_mag_deg: 250.0,
                lat_rad: 0.87,
                ..Default::default()
            };
            assert!(spawn.is_uninitialised());
            let echt = Touchdown { vs_fps: -2.5, ..spawn };
            assert!(!echt.is_uninitialised());
        }

        #[test]
        fn s4_085_messliste_aus_der_tabelle_dubletten_erst_in_der_vermessung() {
            let namen = profil_lvar_namen();
            for f in TELEMETRY_FIELDS.iter().chain(TOUCHDOWN_FIELDS) {
                if f.name.starts_with("L:") {
                    assert!(namen.contains(&f.name), "{} fehlt in der Messliste", f.name);
                }
            }
            assert!(namen.iter().all(|n| n.starts_with("L:")));
            let mit_dublette: Vec<&str> = namen.iter().copied().chain([namen[0]]).collect();
            let (felder, _) = crate::vermessung::l_felder_mit_profil(&mit_dublette, &[]);
            let (ohne, _) = crate::vermessung::l_felder_mit_profil(&namen, &[]);
            assert_eq!(felder.len(), ohne.len(), "Dublette faellt in der Vermessung weg");
        }

        #[test]
        fn s4_093_ohne_ex1_kommt_der_sprit_aus_der_legacy_simvar() {
            let alt = s(ASOBO, &[("FUEL TOTAL QUANTITY WEIGHT", 10_000.0)]);
            assert!((alt.fuel_total_kg - 4_535.92).abs() < 0.1, "{}", alt.fuel_total_kg);
            let neu = s(
                ASOBO,
                &[
                    ("FUEL TOTAL QUANTITY WEIGHT", 10_000.0),
                    ("FUEL TOTAL QUANTITY WEIGHT EX1", 12_000.0),
                ],
            );
            assert!((neu.fuel_total_kg - 5_443.11).abs() < 0.1, "{}", neu.fuel_total_kg);
        }

        #[test]
        fn s4_124_spritreihenfolge_fbw_dann_ex1_dann_legacy() {
            let w = [
                ("L:A32NX_TOTAL_FUEL_QUANTITY", 5_000.0),
                ("FUEL TOTAL QUANTITY WEIGHT EX1", 12_000.0),
                ("FUEL TOTAL QUANTITY WEIGHT", 10_000.0),
            ];
            assert_eq!(s(A32NX, &w).fuel_total_kg, 5_000.0, "FBW-LVar ist schon kg");
            // FBW-LVar 0 → EX1; Nicht-FBW ignoriert die LVar.
            let fbw0 = s(A32NX, &[("L:A32NX_TOTAL_FUEL_QUANTITY", 0.0), w[1], w[2]]);
            assert!((fbw0.fuel_total_kg - 12_000.0 * 0.453_592_37).abs() < 0.1);
            assert!((s(ASOBO, &w).fuel_total_kg - 12_000.0 * 0.453_592_37).abs() < 0.1);
            // EX1 = 0 → Legacy-SimVar.
            let legacy = s(ASOBO, &[("FUEL TOTAL QUANTITY WEIGHT EX1", 0.0), w[2]]);
            assert!((legacy.fuel_total_kg - 10_000.0 * 0.453_592_37).abs() < 0.1);
        }

        #[test]
        fn s4_125_bruttogewicht_und_zfw_nur_wenn_schluessig() {
            let snap = s(
                ASOBO,
                &[("TOTAL WEIGHT", 100_000.0), ("FUEL TOTAL QUANTITY WEIGHT", 20_000.0)],
            );
            let gw = snap.total_weight_kg.unwrap();
            assert!((gw - 45_359.24).abs() < 0.5);
            assert!((snap.zfw_kg.unwrap() - 80_000.0 * 0.453_592_37).abs() < 0.5);
            // Kein Gesamtgewicht → weder GW noch ZFW.
            let ohne = s(ASOBO, &[("FUEL TOTAL QUANTITY WEIGHT", 20_000.0)]);
            assert_eq!(ohne.total_weight_kg, None);
            assert_eq!(ohne.zfw_kg, None);
            // GW nicht groesser als Sprit → kein negatives/null ZFW.
            let quatsch = s(
                ASOBO,
                &[("TOTAL WEIGHT", 20_000.0), ("FUEL TOTAL QUANTITY WEIGHT", 20_000.0)],
            );
            assert!(quatsch.total_weight_kg.is_some());
            assert_eq!(quatsch.zfw_kg, None);
            // Negativer Sprit (Lesefehler) → kein ZFW, obwohl GW > Sprit.
            let negativ = s(
                ASOBO,
                &[("TOTAL WEIGHT", 100_000.0), ("FUEL TOTAL QUANTITY WEIGHT", -500.0)],
            );
            assert_eq!(negativ.zfw_kg, None);
        }

        #[test]
        fn s4_144_fenix_landelicht_nur_stellung_2_bugrad_beide_modi_fluegel_nur_fenix() {
            let l = |links: f64, rechts: f64| -> Option<bool> {
                s(
                    FENIX,
                    &[("L:S_OH_EXT_LT_LANDING_L", links), ("L:S_OH_EXT_LT_LANDING_R", rechts)],
                )
                .light_landing
            };
            assert_eq!(l(2.0, 0.0), Some(true));
            assert_eq!(l(0.0, 2.0), Some(true));
            assert_eq!(l(1.0, 1.0), Some(false), "1 = aus, nicht an");
            assert_eq!(l(0.0, 0.0), Some(false), "eingefahren = aus");
            for (nose, want) in [(0.0, false), (1.0, true), (2.0, true)] {
                assert_eq!(s(FENIX, &[("L:S_OH_EXT_LT_NOSE", nose)]).light_taxi, Some(want));
            }
            assert_eq!(s(FENIX, &[("L:S_OH_EXT_LT_WING", 1.0)]).light_wing, Some(true));
            assert_eq!(s(FENIX, &[("L:S_OH_EXT_LT_WING", 0.0)]).light_wing, Some(false));
            assert_eq!(s(ASOBO, &[("L:S_OH_EXT_LT_WING", 1.0)]).light_wing, None);
            // v3: BlueBird 757 fuehrt das Fluegellicht inzwischen ebenfalls.
            assert_eq!(s(BBS_LTU, &[("L:B757_OVHD_WING_LIGHTS", 1.0)]).light_wing, Some(true));
            assert_eq!(s(BBS_LTU, &[("L:B757_OVHD_WING_LIGHTS", 0.0)]).light_wing, Some(false));
        }

        #[test]
        fn s4_145_fss_und_bluebird_landelicht_als_oder() {
            for name in [
                "L:FSS_EXX_OVHD_EXLT_LANDING_L_SWITCH",
                "L:FSS_EXX_OVHD_EXLT_LANDING_R_SWITCH",
                "L:FSS_EXX_OVHD_EXLT_LANDING_NOSE_SWITCH",
            ] {
                assert_eq!(s(FSS_E190, &[(name, 1.0)]).light_landing, Some(true), "{name}");
            }
            assert_eq!(s(FSS_E190, &[("LIGHT LANDING", 1.0)]).light_landing, Some(false));
            for name in [
                "L:B757_OVHD_LEFT_LANDING_LIGHT",
                "L:B757_OVHD_RIGHT_LANDING_LIGHT",
                "L:B757_OVHD_NOSE_LANDING_LIGHT",
                "LIGHT LANDING",
            ] {
                assert_eq!(s(BBS_LTU, &[(name, 1.0)]).light_landing, Some(true), "{name}");
            }
            assert_eq!(s(BBS_LTU, &[]).light_landing, Some(false));
        }

        #[test]
        fn s4_147_rolllicht_fenix_bug_fss_bug_oder_seite_sonst_standard() {
            assert_eq!(s(FENIX, &[("L:S_OH_EXT_LT_NOSE", 1.0), ("LIGHT TAXI", 0.0)]).light_taxi, Some(true));
            assert_eq!(s(FENIX, &[("L:S_OH_EXT_LT_NOSE", 2.0), ("LIGHT TAXI", 0.0)]).light_taxi, Some(true));
            assert_eq!(s(FENIX, &[("L:S_OH_EXT_LT_NOSE", 0.0), ("LIGHT TAXI", 1.0)]).light_taxi, Some(false));
            assert_eq!(s(FSS_E190, &[("L:FSS_EXX_OVHD_EXLT_TAXI_SIDE_SWITCH", 1.0)]).light_taxi, Some(true));
            assert_eq!(s(FSS_E190, &[("L:FSS_EXX_OVHD_EXLT_TAXI_NOSE_SWITCH", 1.0)]).light_taxi, Some(true));
            assert_eq!(s(FSS_E190, &[("LIGHT TAXI", 1.0)]).light_taxi, Some(false));
            // Ohne Add-on-Quelle bleibt die Standard-SimVar.
            assert_eq!(s(ASOBO, &[("LIGHT TAXI", 1.0)]).light_taxi, Some(true));
            assert_eq!(s(ASOBO, &[("LIGHT TAXI", 0.0)]).light_taxi, Some(false));
        }

        #[test]
        fn s4_148_parkbremse_quelle_je_muster() {
            fn pb(m: (&str, &str), w: &[(&str, f64)]) -> bool {
                s(m, w).parking_brake
            }
            assert!(pb(FENIX, &[("L:S_MIP_PARKING_BRAKE", 1.0)]));
            assert!(!pb(FENIX, &[("L:S_MIP_PARKING_BRAKE", 0.0), ("BRAKE PARKING POSITION", 1.0)]));
            // iFly: Schwelle 0,5 — 0/1 und 0/100 lesen beide richtig.
            assert!(pb(IFLY, &[("L:VC_Parking_Brake_SW_VAL", 1.0)]));
            assert!(pb(IFLY, &[("L:VC_Parking_Brake_SW_VAL", 100.0)]));
            assert!(!pb(IFLY, &[("L:VC_Parking_Brake_SW_VAL", 0.4), ("BRAKE PARKING POSITION", 1.0)]));
            assert!(pb(FSL, &[("L:VC_PED_PARK_BRAKE_Switch", 1.0)]));
            assert!(!pb(FSL, &[("L:VC_PED_PARK_BRAKE_Switch", 0.0), ("BRAKE PARKING POSITION", 1.0)]));
            assert!(pb(FSS_E190, &[("L:FSS_EXX_PARKBRAKE_BV_LEVER", 1.0)]));
            assert!(!pb(FSS_E190, &[("BRAKE PARKING POSITION", 1.0)]));
            assert!(pb(A32NX, &[("L:A32NX_PARK_BRAKE_LEVER_POS", 0.5)]));
            assert!(!pb(A32NX, &[("L:A32NX_PARK_BRAKE_LEVER_POS", 0.4), ("BRAKE PARKING POSITION", 1.0)]));
            // „ungleich 0" heisst auch negativ (nicht „> 0").
            assert!(pb(FENIX, &[("L:S_MIP_PARKING_BRAKE", -1.0)]));
            assert!(pb(FSL, &[("L:VC_PED_PARK_BRAKE_Switch", -1.0)]));
            assert!(pb(FSS_E190, &[("L:FSS_EXX_PARKBRAKE_BV_LEVER", -1.0)]));
            // A220 bewusst ohne Override: der Standard entscheidet.
            assert!(pb(A220, &[("BRAKE PARKING POSITION", 1.0)]));
            assert!(!pb(A220, &[("BRAKE PARKING POSITION", 0.0)]));
        }

        #[test]
        fn s4_172_vref_ini_familie_inklusive_a380_und_fss_marke() {
            let v = |m: (&str, &str), w: &[(&str, f64)]| -> Option<f64> { s(m, w).vref_kt };
            assert_eq!(v(A350, &[("L:INI_VREF_SPEED", 134.0)]), Some(134.0));
            // Der A380 gehoert zur INI-Familie (16 Fluege ohne Wert, 06.10.2026).
            assert_eq!(v(A380, &[("L:INI_VREF_SPEED", 132.0)]), Some(132.0));
            assert_eq!(v(FSS_E190, &[("L:FSS_EXX_PFD_GV_AIRSPD_VREF_1", 128.0)]), Some(128.0));
            // Fremde Muster lesen die LVar nicht; 0 heisst nicht gesetzt.
            assert_eq!(v(ASOBO, &[("L:INI_VREF_SPEED", 134.0)]), None);
            assert_eq!(v(A350, &[("L:INI_VREF_SPEED", 0.0)]), None);
        }

        #[test]
        fn s4_195_touchdown_felder_bleiben_im_tick_leer_kein_radkraft_wert() {
            let snap = s(ASOBO, &[("SIM ON GROUND", 1.0), ("VERTICAL SPEED", -3.0)]);
            assert_eq!(snap.touchdown_vs_fpm, None);
            assert_eq!(snap.touchdown_pitch_deg, None);
            assert_eq!(snap.touchdown_bank_deg, None);
            assert_eq!(snap.touchdown_heading_mag_deg, None);
            assert_eq!(snap.touchdown_lat, None);
            assert_eq!(snap.touchdown_lon, None);
            assert_eq!(snap.gear_normal_force_n, None);
        }

        #[test]
        fn s4_205_vs0_nur_wenn_positiv() {
            assert_eq!(s(ASOBO, &[("DESIGN SPEED VS0", 0.0)]).design_vs0_kt, None);
            assert_eq!(s(ASOBO, &[("DESIGN SPEED VS0", -5.0)]).design_vs0_kt, None);
            assert_eq!(s(ASOBO, &[("DESIGN SPEED VS0", 0.5)]).design_vs0_kt, Some(0.5));
        }
    }
}

#[cfg(test)]
mod profil_lvar_tests {
    use super::*;

    /// Die Messung liest genau die L:-Variablen der Profile mit — geprüft
    /// über die echte Kette bis zu den Messfeldern.
    #[test]
    fn messung_enthaelt_ifly_autobrake_und_fenix_fcu_lampen() {
        let profil = profil_lvar_namen();
        let (felder, n) = crate::vermessung::l_felder_mit_profil(&profil, &[]);
        let namen: Vec<&str> = felder.iter().map(|f| f.simvar.as_str()).collect();
        for soll in [
            "L:VC_Autobrake_SW_VAL",
            "L:I_FCU_AP1",
            "L:I_FCU_ATHR",
            "L:I_FCU_APPR",
        ] {
            assert!(namen.contains(&soll), "{soll} fehlt in der Messung");
        }
        assert_eq!(n, felder.len(), "ohne Scan sind alle Felder Profilnamen");
        // Keine Standard-SimVar rutscht als L: hinein.
        assert!(!namen.iter().any(|n| n.starts_with("L:PLANE ")));
    }

    #[test]
    fn profilnamen_ohne_doppelte_und_unter_der_obergrenze() {
        let (felder, n) = crate::vermessung::l_felder_mit_profil(&profil_lvar_namen(), &[]);
        let einzeln: std::collections::HashSet<&str> =
            felder.iter().map(|f| f.simvar.as_str()).collect();
        assert_eq!(einzeln.len(), felder.len());
        // Jeder saubere Profilname kommt an (keiner fällt still weg).
        let eindeutig: std::collections::HashSet<&str> = profil_lvar_namen().into_iter().collect();
        assert_eq!(n, eindeutig.len());
        assert!(
            felder.len() + crate::vermessung::standard_felder().len()
                <= crate::vermessung::BLOCK * crate::vermessung::MAX_BLOECKE
        );
    }
}

#[cfg(test)]
mod wind_vorzeichen_tests {
    use super::*;

    /// Wie beim X-Plane-Gegenstück durch die ECHTE Kette geprüft
    /// (`telemetry_to_snapshot`), nicht gegen eine Hilfsfunktion —
    /// sonst wiederholt sich die tote MSFS-Entlagung, die 20 grüne
    /// Tests hatte und im Feld nie lief.
    #[test]
    fn seitenwind_von_rechts_kommt_positiv_im_snapshot_an() {
        // MSFS meldet die Komponente, in die der Wind WEHT: ein Wind von
        // rechts weht nach LINKS, also negatives `AIRCRAFT WIND X`.
        // Feldbefund 14.08.2026: das wurde ungedreht durchgereicht, seither
        // stand in jedem Bericht die falsche Seite.
        let mut t = Telemetry::default();
        t.aircraft_wind_x_kt = -12.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        let seit = snap.aircraft_wind_x_kt.expect("Wind da");
        assert!(
            seit > 11.0,
            "Wind von rechts muss im Snapshot positiv sein, war {seit}"
        );
    }

    #[test]
    fn rueckenwind_bleibt_positiv() {
        // Die Laengskomponente war immer richtig (+0,92 gegen METAR
        // gemessen) — sie darf beim Vorzeichen-Fix nicht mitgedreht werden.
        let mut t = Telemetry::default();
        t.aircraft_wind_z_kt = 9.0;
        let snap = telemetry_to_snapshot(t, Simulator::Msfs2024);
        assert!((snap.aircraft_wind_z_kt.unwrap() - 9.0).abs() < 0.01);
    }
}
