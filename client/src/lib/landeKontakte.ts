// Landeepisode (06.12.2026, Konzept docs/konzept-landeepisode-mehrfachkontakt.md
// Kap. 4a): die Kontakte einer Landung fuer die Anzeige. Liest nur
// `kontakte`, `haertester_kontakt_index` und die Aufsetzdistanz aus dem
// Datensatz; eine Datei fuer Client und Webapp (anzeige-sync).
import type { LandeKontakt, LandingRecord } from "./landungsDatensatz";

export interface Landeablauf {
  kontakte: LandeKontakt[];
  /** Index des haertesten (gewerteten) Kontakts nach der Sinkrate. */
  haertester: number;
  /**
   * Index des Kontakts mit dem hoechsten G. Gewertet wird das G-Maximum der
   * Episode (Rust `scored` = Maximum ueber alle Kontakte), das kann ein
   * anderer Kontakt sein als der mit der haertesten Sinkrate.
   */
  hoechstesG: number;
}

type MitKontakten = Pick<LandingRecord, "kontakte" | "haertester_kontakt_index">;

/** `null`, wenn es nur einen Kontakt gab oder der Datensatz keine Liste traegt (Altbestand, D7). */
export function landeablauf(record: MitKontakten): Landeablauf | null {
  const kontakte = Array.isArray(record.kontakte)
    ? record.kontakte.filter((k) => k != null && Number.isFinite(k.t_ms))
    : [];
  if (kontakte.length < 2) return null;
  const i = record.haertester_kontakt_index;
  const haertester = typeof i === "number" && i >= 0 && i < kontakte.length ? i : 0;
  let hoechstesG = 0;
  kontakte.forEach((k, j) => {
    const g = k.scored_g;
    const best = kontakte[hoechstesG]!.scored_g;
    if (g != null && Number.isFinite(g) && (best == null || !Number.isFinite(best) || g > best)) hoechstesG = j;
  });
  return { kontakte, haertester, hoechstesG };
}

/**
 * D2/D4: Bahnposition eines Kontakts in Metern hinter der Schwelle. Kontakt 1
 * ist der Aufsetzpunkt (L4, `td_distance_from_threshold_m`), jeder weitere
 * liegt um seinen Weg ab Kontakt 1 dahinter. Ohne Aufsetzdistanz `null`.
 */
export function bahnPositionM(
  record: Pick<LandingRecord, "td_distance_from_threshold_m">,
  k: LandeKontakt,
): number | null {
  const td = record.td_distance_from_threshold_m;
  if (td == null || !Number.isFinite(td) || k.strecke_m == null || !Number.isFinite(k.strecke_m)) return null;
  return td + k.strecke_m;
}

/** D6: hoechster Hopser der Episode in ft (nur Kontakte mit Hopser danach). */
export function hoechsterHopserFt(ablauf: Landeablauf | null): number | null {
  if (ablauf == null) return null;
  const h = ablauf.kontakte.map((k) => k.hopser_danach_ft).filter((v): v is number => v != null && Number.isFinite(v));
  return h.length > 0 ? Math.max(...h) : null;
}

/** L5/D5: Sinkrate des gewerteten (haertesten) Kontakts, `null` ohne Liste. */
export function haertesteSinkrate(record: MitKontakten): number | null {
  const a = landeablauf(record);
  const v = a?.kontakte[a.haertester]?.vs_fpm;
  return v != null && Number.isFinite(v) && v < 0 ? v : null;
}

/** D4: die Kontakte als Bahnmarken (m hinter der Schwelle); `null` ohne Mehrfachkontakt oder Aufsetzdistanz. */
export function kontakteAufDerBahn(
  record: MitKontakten & Pick<LandingRecord, "td_distance_from_threshold_m">,
): Array<{ nr: number; m: number; gewertet: boolean }> | null {
  const a = landeablauf(record);
  if (a == null) return null;
  const marken = a.kontakte.flatMap((k, i) => {
    const m = bahnPositionM(record, k);
    return m == null ? [] : [{ nr: i + 1, m, gewertet: i === a.haertester }];
  });
  return marken.length >= 2 ? marken : null;
}

/**
 * D3: Ende der Nahaufnahme in ms nach Kontakt 1. Normal 10 s, bei
 * Mehrfachkontakt bis 3 s nach dem letzten Kontakt, hoechstens 60 s — wie das
 * Profil im Client (`profil_ende_ms`, Rust).
 */
export function kurvenEndeMs(ablauf: Landeablauf | null | undefined): number {
  if (ablauf == null) return 10_000;
  const letzter = ablauf.kontakte[ablauf.kontakte.length - 1]!.t_ms;
  return Math.max(10_000, Math.min(letzter + 3_000, 60_000));
}

/** D3: Luftphasen der Hopser als Zeitspannen [von, bis] in ms (endet am Folgekontakt). */
export function hopserSpannen(ablauf: Landeablauf | null | undefined): Array<[number, number]> {
  if (ablauf == null) return [];
  return ablauf.kontakte.flatMap((k, i) => {
    const naechster = ablauf.kontakte[i + 1];
    const dauer = k.hopser_danach_ms;
    if (naechster == null || dauer == null || !Number.isFinite(dauer) || dauer <= 0) return [];
    return [[Math.max(k.t_ms, naechster.t_ms - dauer), naechster.t_ms] as [number, number]];
  });
}
