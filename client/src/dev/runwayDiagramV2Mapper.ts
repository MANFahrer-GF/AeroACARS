// Mapper LandingRecord → RunwayDiagramV2Props.
// Pilot-Client-Pfad: liest direkt aus LandingRecord (entweder lokal
// persistiert in landings.json oder live aus FlightStats). Webapp hat
// einen separaten Mapper aus TouchdownDto.payload — siehe Spec
// §Mapping aus TouchdownDto.payload.

import { kontakteAufDerBahn } from "../lib/landeKontakte";
import type {
  RunwayDiagramV2Props,
  AimClass,
  TchClass,
} from "../components/RunwayDiagramV2";
import type { LandingRecord } from "../components/LandingPanel";
// NICHT aus LandingPanel importieren — das waere ein zirkulaerer Laufzeit-
// Import (LandingPanel importiert diesen Mapper). Der Typ-Import oben ist
// unkritisch, weil er beim Kompilieren verschwindet; ein Wert-Import nicht.
import { rolloutLdaMeters } from "../lib/runwayGeometry";

const FT_TO_M = 0.3048;

export function mapLandingRecordToV2Props(
  record: LandingRecord,
): RunwayDiagramV2Props | null {
  const rw = record.runway_match;
  if (!rw) return null;

  const source = ((): "navigraph" | "ourairports_fallback" | null => {
    if (rw.source === "navigraph") return "navigraph";
    if (rw.source === "ourairports_fallback") return "ourairports_fallback";
    return null;
  })();

  const td_distance_from_threshold_m =
    record.td_distance_from_threshold_m ??
    rw.touchdown_distance_from_threshold_ft * FT_TO_M;

  // v0.20.0: `length_m` ist die LDA (Landing Distance Available), NICHT die
  // physische Bahnlaenge. Das Diagramm definiert seinen `lengthM` selbst als
  // "nutzbare LANDE-Bahn nach dem displaced threshold" und rechnet
  // `totalVisualM = lengthM + ddsM` — bekam hier aber die physische Laenge.
  // Folge bei versetzter Schwelle: die Bahn wurde um die DDS zu lang
  // gezeichnet, und die Auslastungs-Pill rechnete gegen einen zu grossen
  // Nenner (32 % statt 42 %), waehrend die Kachel daneben korrekt gegen die
  // LDA rechnete. Dieselbe Bahn, dieselbe Landung, zwei Prozentzahlen.
  // rolloutLdaMeters() ist die eine Formel — dieselbe, die die Kachel nutzt.
  const ldaM = rolloutLdaMeters(rw) ?? rw.length_ft * FT_TO_M;

  return {
    airport_ident: rw.airport_ident,
    airport_name: null,
    runway_ident: rw.runway_ident,
    length_m: ldaM,
    surface: rw.surface ?? null,
    source,
    nav_cycle: rw.nav_cycle ?? null,
    displaced_threshold_m: (rw.displaced_threshold_ft ?? 0) * FT_TO_M,
    // ⚠ Der Nullpunkt der Spurwerte. Kommt fertig aus dem Client
    // (`BahnFelder::spur_nullpunkt_versatz_m`) — hier NICHT aus der
    // versetzten Schwelle herleiten: Das ist eine andere Zahl, und die
    // Herleitung braucht die Navdaten-Geometrie, die hier fehlt.
    spur_nullpunkt_versatz_m: record.spur_nullpunkt_versatz_m ?? null,
    td_distance_from_threshold_m,
    // Landeepisode (D4): Kontakte relativ zum Aufsetzpunkt dieser Skizze.
    kontakte_bahn_m: kontakteAufDerBahn({ ...record, td_distance_from_threshold_m }),
    td_centerline_offset_m: rw.centerline_distance_m,
    td_in_tdz: record.td_in_tdz ?? null,
    td_third: (record.td_third ?? null) as 1 | 2 | 3 | null,
    td_tdz_length_m: record.td_tdz_length_m ?? null,
    aim_point_m: record.aim_point_m ?? null,
    aim_delta_m: record.aim_delta_m ?? null,
    aim_class: (record.aim_class ?? null) as AimClass | null,
    tch_actual_ft: record.tch_actual_ft ?? null,
    tch_expected_ft: rw.tch_expected_ft ?? null,
    tch_delta_ft: record.tch_delta_ft ?? null,
    tch_class: (record.tch_class ?? null) as TchClass | null,
    tch_rad_ft: record.tch_rad_ft ?? null,
    tch_hoehengruppe: record.tch_hoehengruppe ?? null,
    pre_displaced_threshold: record.pre_displaced_threshold ?? null,
    rollout_m: record.rollout_distance_m ?? null,
    // ── v1.7.0 Bahndisziplin ──────────────────────────────────────────
    // Alle optional: Fluege von vor v1.7.0 haben sie nicht. Die Anzeige
    // muss das ehrlich zeigen ("fuer diesen Flug nicht erfasst") statt eine
    // leere Querachse zu malen, die wie ein Messwert aussieht.
    clearance_point_m: record.clearance_point_m ?? null,
    scoring_cutoff_m: record.scoring_cutoff_m ?? null,
    mess_ende_laengs_m: record.mess_ende_laengs_m ?? null,
    clearance_speed_kt: record.clearance_speed_kt ?? null,
    clearance_side: (record.clearance_side ?? null) as "left" | "right" | null,
    track_width_m: record.track_width_m ?? null,
    track_width_source:
      (record.track_width_source ?? null) as "type_table" | "aircraft_file" | null,
    wingspan_m: record.wingspan_m ?? null,
    // Die Bahnbreite kommt aus dem Datensatz, NICHT aus `runway_match`:
    // dort steht keine. Fehlt sie, entfaellt die Queransicht sichtbar --
    // eine Bahn ohne bekannte Breite laesst sich nicht massstaeblich
    // zeichnen, und eine geratene Breite waere eine Behauptung ueber die
    // Kante, an der die Bewertung haengt.
    runway_width_m: record.runway_width_m ?? null,
    // Variante B (22.10.2026): die Begründung der Ausrichtung aus den
    // eingefrorenen Teilnoten — nur `off_runway_surface` setzt die zweite
    // Zahl „aufgesetzt X m neben der Bahn“.
    ausrichtung_grund: ausrichtungGrund(record.sub_scores),
    runway_exits: record.runway_exits ?? null,
    // Bahnansicht 2.1.8: die genutzte Ausfahrt und die Quelle der Rollwege
    // kommen vom Client — Kopf, Bild, Lupe und PDF zeigen nur diesen Namen.
    clearance_exit: record.clearance_exit ?? null,
    runway_exits_quelle: record.runway_exits_quelle ?? null,
    min_edge_clearance_m: record.min_edge_clearance_m ?? null,
    max_lateral_offset_m: record.max_lateral_offset_m ?? null,
    lateral_samples: record.lateral_samples ?? null,
    vorherige_durchgaenge: record.vorherige_durchgaenge ?? null,
    // Zwischenstand-Kennzeichen: `undefined` heisst „Flug von vor
    // dieser Fassung", nur ein ausdrueckliches `false` meldet sich.
    rollout_final: (record as unknown as Record<string, unknown>).rollout_final as
      | boolean
      | undefined,
    lateral_skip_reason: record.lateral_skip_reason ?? null,
    surface_paved: record.surface_paved ?? null,
    overrun_m: record.overrun_m ?? null,
    // Aircraft-Daten für die Landeeinschätzung
    aircraft_icao: record.aircraft_icao ?? null,
    aircraft_title: record.aircraft_title ?? null,
    aircraft_registration: record.aircraft_registration ?? null,
    landing_weight_kg: record.landing_weight_kg ?? null,
    planned_ldw_kg: record.planned_ldw_kg ?? null,
    landing_speed_kt: record.landing_speed_kt ?? null,
    landing_pitch_deg: record.landing_pitch_deg ?? null,
    landing_bank_deg: record.landing_bank_deg ?? null,
    landing_peak_g_force: record.landing_peak_g_force ?? null,
    // v0.12.3 (LE9): EMA-scored G into the RunwayDiagram mapping path.
    landing_scored_g_force: record.landing_scored_g_force ?? null,
    headwind_kt: record.headwind_kt ?? null,
    crosswind_kt: record.crosswind_kt ?? null,
    locale: "de",
  };
}

/** Begründung der Teilnote Ausrichtung ohne `landing.rat.`, sonst null. */
export function ausrichtungGrund(
  subs: ReadonlyArray<{ key: string; skipped?: boolean | null; rationale_key?: string | null }> | null | undefined,
): string | null {
  const a = (subs ?? []).find((s) => s.key === "alignment" && !s.skipped);
  return a?.rationale_key?.replace(/^landing\.rat\./, "") ?? null;
}
