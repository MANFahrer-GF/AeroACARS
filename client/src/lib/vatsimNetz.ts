// Auswertung des VATSIM-Datenfeeds für die VATSIM-Seite (vPilot-Brücke):
// Verkehr in der Nähe (R13) und Flugplan-Abgleich (R14/R15). Der Feed kommt
// aus `fetchVatsimData` (vatsimKarte.ts, mit 15-s-Zwischenspeicher), damit
// Karte und VATSIM-Seite nur einen Abruf teilen.
import type { VatsimPilot } from "./vatsimKarte";

/** Großkreis-Entfernung in Seemeilen. */
export function entfernungNm(lat1: number, lon1: number, lat2: number, lon2: number): number {
  const r = Math.PI / 180;
  const dLat = (lat2 - lat1) * r;
  const dLon = (lon2 - lon1) * r;
  const a = Math.sin(dLat / 2) ** 2 + Math.cos(lat1 * r) * Math.cos(lat2 * r) * Math.sin(dLon / 2) ** 2;
  return 3440.065 * 2 * Math.asin(Math.min(1, Math.sqrt(a)));
}

type Netz = { callsign: string; observer: boolean } | null | undefined;

/** Observer im Sinne von Kodex C3: Observer-Verbindung mit Rufzeichen auf _OBS. */
export function nurHoeren(netz: Netz): boolean {
  return !!netz && netz.observer && /_OBS$/i.test(netz.callsign);
}

/** Captain-Rufzeichen beim Shared Cockpit: das eigene ohne den angehängten Buchstaben. */
export function sharedMit(netz: Netz): string | null {
  if (!netz || !netz.observer || nurHoeren(netz)) return null;
  return /[A-Z]$/i.test(netz.callsign) && netz.callsign.length > 3 ? netz.callsign.slice(0, -1) : null;
}

export interface Verkehr {
  callsign: string;
  typ: string | null;
  nm: number;
  hoeheFt: number;
}

/**
 * Eigener Eintrag im Feed (F14): zuerst über die CID, sonst über das
 * Rufzeichen. Beim Shared Cockpit fliegt der Kapitän; sein Eintrag zählt.
 */
export function eigenerPilot(
  pilots: readonly VatsimPilot[],
  netz: { cid: string; callsign: string },
  captain: string | null = null,
): VatsimPilot | undefined {
  const cid = Number(netz.cid);
  const ruf = captain ?? netz.callsign;
  // Beim Shared Cockpit ist die eigene CID die Observer-Verbindung, nicht das Flugzeug.
  if (!captain && Number.isFinite(cid) && cid > 0) {
    const perCid = pilots.find((p) => p.cid === cid);
    if (perCid) return perCid;
  }
  return pilots.find((p) => p.callsign === ruf);
}

/** Wie Handoff `vatsimCidMismatch`: der gefundene Feed-Eintrag hat eine andere CID als
 *  die eigene Verbindung (nur über das Rufzeichen gefunden). Nur zur Warnung, der Plan
 *  wird weiter verwendet. Beim Shared Cockpit gehört der Eintrag dem Kapitän: keine Warnung. */
export function cidAbweichend(ich: VatsimPilot | undefined, netz: { cid: string }, captain: string | null = null): boolean {
  const cid = Number(netz.cid);
  return !!ich && !captain && Number.isFinite(cid) && cid > 0 && typeof ich.cid === "number" && ich.cid !== cid;
}

/** Beginn der eigenen Verbindung. Ist der Backend-Wert nur geschätzt (erste
 * Sichtung nach einem Neustart von AeroACARS mitten im Flug), zählt die frühere
 * Anmeldezeit im Feed; nach einem echten Verbinden nie (der Feed führt den alten
 * Eintrag noch 15–30 s). Shared Cockpit: der Feed-Eintrag gehört dem Kapitän. */
export function verbindungsBeginn(
  netz: { callsign: string; observer: boolean; seit_ms: number; seit_geschaetzt: boolean },
  ich: VatsimPilot | undefined,
): number {
  const eigen = netz.seit_geschaetzt && ich && !sharedMit(netz) && ich.callsign === netz.callsign ? ich.logon_ms : undefined;
  return eigen !== undefined ? Math.min(netz.seit_ms, eigen) : netz.seit_ms;
}

/**
 * Andere Piloten bis `maxNm` um das eigene Flugzeug, nächste zuerst. `ort`:
 * Position aus dem Simulator (F14; der Feed hinkt 15 s nach), sonst die des
 * eigenen Feed-Eintrags.
 */
export function verkehrInDerNaehe(
  pilots: readonly VatsimPilot[],
  eigenes: string,
  maxNm = 40,
  max = 30,
  ort?: { lat: number; lon: number } | null,
): Verkehr[] {
  const ich = pilots.find((p) => p.callsign === eigenes);
  const mitte = ort ?? (ich ? { lat: ich.latitude, lon: ich.longitude } : null);
  if (!mitte) return [];
  return pilots
    .filter((p) => p.callsign !== eigenes)
    .map((p) => ({
      callsign: p.callsign,
      typ: p.flight_plan?.aircraft_short ?? null,
      nm: entfernungNm(mitte.lat, mitte.lon, p.latitude, p.longitude),
      hoeheFt: p.altitude,
    }))
    .filter((v) => v.nm <= maxNm)
    .sort((a, b) => a.nm - b.nm)
    .slice(0, max);
}

export type FlugplanBefund =
  | { code: "kein_flugplan" }
  | { code: "abflug" | "ziel" | "typ"; vatsim: string; gebucht: string }
  | { code: "standort"; abflug: string; nm: number };

/** Am Boden weiter als das vom Abflughafen weg: falscher Standort (wie das Handoff-Plugin: 8 NM, große Plätze sind weitläufig). */
export const STANDORT_GRENZE_NM = 8;
/** Darunter gilt das Flugzeug als am Boden. */
export const BODEN_GS_KT = 40;

const gross = (s: string | null | undefined) => (s ?? "").trim().toUpperCase();

/**
 * VATSIM-Flugplan gegen Buchung und Standort. Leer, solange der eigene Pilot
 * noch nicht im Feed steht (der Feed hinkt dem Verbinden 15 bis 30 s nach).
 * `flughaefen`: ICAO → [lon, lat] (VATSpy).
 */
export function flugplanBefunde(
  ich: VatsimPilot | undefined,
  gebucht: { abflug: string | null; ziel: string | null; typ: string | null },
  flughaefen?: ReadonlyMap<string, [number, number]>,
  /** Position aus dem Simulator (der Feed hinkt 15 s nach) und ob man seit dem Verbinden schon abgehoben hat. */
  sim?: { lat: number; lon: number; gs_kt: number; abgehoben: boolean } | null,
): FlugplanBefund[] {
  if (!ich) return [];
  const fp = ich.flight_plan;
  if (!fp || (!gross(fp.departure) && !gross(fp.arrival))) return [{ code: "kein_flugplan" }];
  const befunde: FlugplanBefund[] = [];
  const vergleich = (code: "abflug" | "ziel" | "typ", vatsim: string | null | undefined, buchung: string | null) => {
    const v = gross(vatsim);
    const b = gross(buchung);
    if (v && b && v !== b) befunde.push({ code, vatsim: v, gebucht: b });
  };
  vergleich("abflug", fp.departure, gebucht.abflug);
  vergleich("ziel", fp.arrival, gebucht.ziel);
  vergleich("typ", fp.aircraft_short, gebucht.typ);
  const abflug = gross(fp.departure);
  const ort = abflug ? flughaefen?.get(abflug) : undefined;
  // Standort nur vor dem Abheben: nach der Landung steht man am Ziel, und das ist richtig.
  const lat = sim ? sim.lat : ich.latitude;
  const lon = sim ? sim.lon : ich.longitude;
  const gs = sim ? sim.gs_kt : ich.groundspeed;
  if (ort && gs < BODEN_GS_KT && !sim?.abgehoben) {
    const nm = entfernungNm(lat, lon, ort[1], ort[0]);
    if (nm > STANDORT_GRENZE_NM) befunde.push({ code: "standort", abflug, nm: Math.round(nm) });
  }
  return befunde;
}

/**
 * Ausweichziel (R15, wie das Handoff-Plugin `diversionPending`): Ändert sich
 * das Ziel im eigenen VATSIM-Flugplan, nachdem man abgehoben hat, wird nachgefragt,
 * bevor es gilt. Am Boden vor dem Start ist eine Zieländerung ein neuer bzw.
 * geänderter Plan, kein Ausweichen. Ein Feed-Schluckauf oder Tippfehler des
 * Lotsen setzt so nicht still das Ziel um.
 */
export interface Ausweich {
  /** Zuletzt im Feed gesehenes Ziel. */
  letztes: string | null;
  /** Neues Ziel, das auf Bestätigung wartet. */
  offen: string | null;
  /** Bestätigtes Ausweichziel; gilt statt des geplanten Ziels. */
  bestaetigt: string | null;
}
export const AUSWEICH_LEER: Ausweich = { letztes: null, offen: null, bestaetigt: null };

export function ausweichSchritt(a: Ausweich, feedZiel: string | null | undefined, abgehoben: boolean, geplant: string | null): Ausweich {
  const ziel = gross(feedZiel);
  if (!ziel) return a;
  // Wieder das geplante Ziel: kein Ausweichen (mehr).
  if (ziel === gross(geplant)) return { letztes: ziel, offen: null, bestaetigt: null };
  let offen = a.offen;
  if (a.letztes && ziel !== a.letztes && ziel !== a.bestaetigt && abgehoben) offen = ziel;
  if (offen && ziel !== offen) offen = null;
  return { letztes: ziel, offen, bestaetigt: a.bestaetigt };
}
