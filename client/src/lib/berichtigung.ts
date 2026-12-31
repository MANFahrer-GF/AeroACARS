// Berichtigung einer Landung (06.12.2026, Landeepisode KgJV LOT 566).
//
// GESPIEGELT in die Webapp (scripts/anzeige-sync.mjs, DATEIEN). Eine einmal
// nachgerechnete Landung steht auf live im Touchdown (`payload.berichtigung`).
// Die Webapp liest sie aus dem Payload, der Client holt sie ueber
// `/api/landing-berichtigungen` (nur die eigenen Fluege). Beide legen sie mit
// DIESER Funktion ueber den Datensatz — so koennen Client und Webapp fuer
// eine berichtigte Landung nichts Verschiedenes zeigen.
import type { LandingRecord } from "./landungsDatensatz";

/** Felder, die eine Berichtigung ersetzen darf (Namen wie im Datensatz). */
export const BERICHTIGUNG_FELDER = [
  "score_numeric",
  "grade_letter",
  "score_label",
  "score_deckel",
  "sub_scores",
  "landing_rate_fpm",
  "vs_at_edge_fpm",
  "landing_scored_g_force",
  "bounce_count",
  "forensic_bounce_count",
  "scored_bounce_count",
  "vs_at_edge_quelle",
  "kontakte",
  "haertester_kontakt_index",
  "td_distance_from_threshold_m",
  // Bahnbezug (19.12.2026, BTX 581 EETN 08): Wird der Aufsetzpunkt berichtigt,
  // weil die versetzte Schwelle falsch eingeordnet war, muessen Spur-Nullpunkt
  // und die Felder an der Schwelle mit — sonst zeichnet die Bahnansicht die
  // Spur weiter 239 m neben der Aufsetzmarke.
  "spur_nullpunkt_versatz_m",
  "pre_displaced_threshold",
  "td_in_tdz",
  "aim_delta_m",
  "aim_class",
  // Sinkrate neu gemessen (31.12.2026, FLI 584): Anteile und Abfangen gehen mit.
  "vs_eigensinken_fpm",
  "vs_gelaende_fpm",
  "abfangen",
] as const;

type Feld = (typeof BERICHTIGUNG_FELDER)[number];

export interface Berichtigung {
  /** Datum der Berichtigung (ISO, nur Anzeige). */
  am: string;
  /** Grund in einem Satz (Sprache der VA, wird unveraendert gezeigt). */
  grund: string;
  /** Werte vor der Berichtigung, fuer den Vermerk. */
  vorher: { landing_rate_fpm: number | null; score_numeric: number | null };
  /** Die neuen Werte; nur Felder aus BERICHTIGUNG_FELDER. */
  werte: Partial<Pick<LandingRecord, Feld>>;
}

const zahlOderNull = (x: unknown): number | null => (typeof x === "number" && Number.isFinite(x) ? x : null);

/** Prueft eine Berichtigung aus dem Netz; alles Unbrauchbare ist `null`. */
export function berichtigungAus(x: unknown): Berichtigung | null {
  if (x === null || typeof x !== "object") return null;
  const b = x as Record<string, unknown>;
  if (typeof b.am !== "string" || typeof b.grund !== "string" || b.grund.trim() === "") return null;
  if (b.werte === null || typeof b.werte !== "object") return null;
  const roh = b.werte as Record<string, unknown>;
  const werte: Record<string, unknown> = {};
  for (const f of BERICHTIGUNG_FELDER) if (f in roh) werte[f] = roh[f];
  if (Object.keys(werte).length === 0) return null;
  const v = (b.vorher ?? {}) as Record<string, unknown>;
  return {
    am: b.am,
    grund: b.grund,
    vorher: { landing_rate_fpm: zahlOderNull(v.landing_rate_fpm), score_numeric: zahlOderNull(v.score_numeric) },
    werte: werte as Berichtigung["werte"],
  };
}

/** Datensatz mit den berichtigten Werten und dem Vermerk; ohne Berichtigung unveraendert. */
export function mitBerichtigung<T extends LandingRecord>(r: T, b: Berichtigung | null | undefined): T {
  if (!b) return r;
  return { ...r, ...b.werte, berichtigung: b };
}

/** Client: Liste `/api/landing-berichtigungen` → Berichtigung je PIREP-Kennung. */
export function berichtigungenNachPirep(antwort: unknown): Map<string, Berichtigung> {
  const m = new Map<string, Berichtigung>();
  const liste = (antwort as { berichtigungen?: unknown } | null)?.berichtigungen;
  if (!Array.isArray(liste)) return m;
  for (const e of liste) {
    const id = (e as { pirep_id?: unknown } | null)?.pirep_id;
    const b = berichtigungAus((e as { berichtigung?: unknown } | null)?.berichtigung);
    if (typeof id === "string" && b) m.set(id, b);
  }
  return m;
}
