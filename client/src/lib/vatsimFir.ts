// Center-Zuständigkeit über die VATSpy-FIR-Umrisse wie im Handoff-Plugin
// (sushiat/vpilot-handoff, MIT): VatSpyBoundaryLookup.cs, VatSpyOwnershipResolver.cs
// und ControllerRankingModel.ComputeBucket8Highlight / ComputeEtaMinutesByCallsign.
//
// - „drin“ (satisfied): die eigene Position liegt im Umriss → Abstand 0, keine ETA.
// - „kommt“ (converging): der Kursstrahl schneidet den Umriss binnen 100 NM →
//   Abstand bis zum Eintritt.
// - Band: der nächste Treffer ist der Anker, alle bis Anker × 1,10 gehören dazu.
//
// - Dämpfung wie das Original: drin bleibt bis 1 NM hinter der Grenze, „kommt“ bleibt,
//   solange der Kurs den Umriss auf 3 NM streift, das Band lässt erst bei × 1,20 los.
//
// Nicht übernommen: VATGlasses-Sektoren mit Höhenbändern und die Routenprojektion
// über die SimBrief-Wegpunkte (dort 150 NM). Das Original nimmt ohne Route
// ebenfalls den Kurs; ohne Kurs (Client vor 3.3.1) bleibt nur „drin“.

import type { LotseRoh } from "./vatsimLotsen";

const NM_JE_GRAD = 60;
/** LateralApproachMaxNauticalMiles */
export const KURS_MAX_NM = 100;
/** TieBandMultiplier */
export const BAND_FAKTOR = 1.1;
/** VerticalTrendThresholdFpm (Horizontalflug für die ETA) */
export const ETA_VS_MAX_FPM = 500;
/** EtaClimbDescendMinFl */
export const ETA_STEIGEN_MIN_FT = 15_000;

export interface FirUmriss {
  id: string;
  praefixe: string[];
  /** Außenringe als [lon, lat]. */
  ringe: [number, number][][];
  /** Hüllrechteck je Ring: [minLon, minLat, maxLon, maxLat]. */
  huellen: [number, number, number, number][];
}

/** Umrisse aus Boundaries.geojson und den [FIRs]-Präfixen (VatSpyDataModel.Combine). */
export function firUmrisse(
  grenzen: readonly { id: string; praefixe: string[] }[],
  geometrie: ReadonlyMap<string, GeoJSON.Feature<GeoJSON.Polygon | GeoJSON.MultiPolygon>>,
): FirUmriss[] {
  const r: FirUmriss[] = [];
  for (const g of grenzen) {
    const f = geometrie.get(g.id) ?? geometrie.get(g.id.toUpperCase());
    if (!f?.geometry) continue;
    const polys = f.geometry.type === "Polygon" ? [f.geometry.coordinates] : f.geometry.coordinates;
    const ringe = polys.map((p) => (p[0] ?? []).map(([lon, lat]) => [lon, lat] as [number, number])).filter((x) => x.length >= 3);
    if (ringe.length === 0) continue;
    const huellen = ringe.map((ring) => {
      let a = Infinity, b = Infinity, c = -Infinity, d = -Infinity;
      for (const [lon, lat] of ring) { a = Math.min(a, lon); b = Math.min(b, lat); c = Math.max(c, lon); d = Math.max(d, lat); }
      return [a, b, c, d] as [number, number, number, number];
    });
    r.push({ id: g.id, praefixe: g.praefixe, ringe, huellen });
  }
  return r;
}

/** IsPointInPolygon (Strahlverfahren, Ring geschlossen letzter → erster). */
export function imRing(lat: number, lon: number, ring: readonly [number, number][]): boolean {
  let drin = false;
  for (let i = 0, j = ring.length - 1; i < ring.length; j = i++) {
    const [xi, yi] = ring[i];
    const [xj, yj] = ring[j];
    if ((yi > lat) !== (yj > lat) && lon < ((xj - xi) * (lat - yi)) / (yj - yi) + xi) drin = !drin;
  }
  return drin;
}

/** Project: flache NM-Ebene um den eigenen Standort (x Ost, y Nord). */
function projiziere(lat0: number, lon0: number, lat: number, lon: number): [number, number] {
  return [(lon - lon0) * NM_JE_GRAD * Math.cos((lat0 * Math.PI) / 180), (lat - lat0) * NM_JE_GRAD];
}

/** DistanceToPolygonAlongHeadingNm: nächster Schnitt des Kursstrahls mit dem Ring, sonst null. */
export function eintrittEntlangKurs(lat: number, lon: number, kursDeg: number, ring: readonly [number, number][]): number | null {
  if (ring.length < 3) return null;
  const dx = Math.sin((kursDeg * Math.PI) / 180);
  const dy = Math.cos((kursDeg * Math.PI) / 180);
  let best: number | null = null;
  for (let i = 0, j = ring.length - 1; i < ring.length; j = i++) {
    const [ax, ay] = projiziere(lat, lon, ring[j][1], ring[j][0]);
    const [bx, by] = projiziere(lat, lon, ring[i][1], ring[i][0]);
    const ex = bx - ax;
    const ey = by - ay;
    const nenner = dx * ey - dy * ex;
    if (Math.abs(nenner) < 1e-12) continue;
    const t = (ax * ey - ay * ex) / nenner;
    const u = (ax * dy - ay * dx) / nenner;
    if (t >= 0 && u >= 0 && u <= 1 && (best === null || t < best)) best = t;
  }
  return best;
}

/** DistanceToBoundingBoxNm (grob, für den Vorfilter). */
function abstandZurHuelle(lat: number, lon: number, h: [number, number, number, number]): number {
  const cl = Math.max(h[0], Math.min(lon, h[2]));
  const ca = Math.max(h[1], Math.min(lat, h[3]));
  const [x, y] = projiziere(lat, lon, ca, cl);
  return Math.hypot(x, y);
}

// Wie Handoff (ControllerTier): nur _CTR ist Center; FSS zählt dort zu „Other“.
const istCenter = (cs: string) => /_CTR$/i.test(cs);

/** VatSpyOwnershipResolver.ResolveOnlineControllers: alle Center, deren Rufzeichen mit einem Präfix beginnt. */
function besitzer(u: FirUmriss, lotsen: readonly LotseRoh[]): LotseRoh[] {
  return lotsen.filter((l) => istCenter(l.callsign) && u.praefixe.some((p) => p.length > 0 && l.callsign.toUpperCase().startsWith(p)));
}

/** DistanceToBoundaryNm: kürzester Abstand zum Ring, drinnen wie draußen. */
export function abstandZumRing(lat: number, lon: number, ring: readonly [number, number][]): number {
  let min = Infinity;
  for (let i = 0, j = ring.length - 1; i < ring.length; j = i++) {
    const [ax, ay] = projiziere(lat, lon, ring[j][1], ring[j][0]);
    const [bx, by] = projiziere(lat, lon, ring[i][1], ring[i][0]);
    const ex = bx - ax;
    const ey = by - ay;
    const l2 = ex * ex + ey * ey;
    const t = l2 < 1e-9 ? 0 : Math.max(0, Math.min(1, (-ax * ex - ay * ey) / l2));
    min = Math.min(min, Math.hypot(ax + t * ex, ay + t * ey));
  }
  return min;
}

/** NearestApproachAlongHeadingNm: kleinster Querabstand eines Ringpunkts vor dem Flugzeug zum Kursstrahl. */
export function vorbeiflugAbstand(lat: number, lon: number, kursDeg: number, ring: readonly [number, number][]): number | null {
  const dx = Math.sin((kursDeg * Math.PI) / 180);
  const dy = Math.cos((kursDeg * Math.PI) / 180);
  let best: number | null = null;
  for (const [plon, plat] of ring) {
    const [x, y] = projiziere(lat, lon, plat, plon);
    if (x * dx + y * dy < 0) continue;
    const quer = Math.abs(x * dy - y * dx);
    if (best === null || quer < best) best = quer;
  }
  return best;
}

export interface CenterBand {
  /** Abstand je Center im Band (0 = drin). */
  nm: Record<string, number>;
  /** Center, in deren Umriss man schon ist (keine ETA). */
  drin: string[];
}

/** Dämpfung wie Handoff gegen Springen an Grenzen (ControllerRankingModel „Flapping protection“). */
export interface BandGedaechtnis {
  /** _ctrVatSpySatisfiedCommitted */
  drin: Set<string>;
  /** _ctrVatSpyEnteringCommitted: letzter Abstand bis zum Eintritt */
  kommt: Map<string, number>;
  /** _tieBandCommitted */
  band: Set<string>;
}
/** PolygonContainmentDeadbandMarginNm */
export const DRIN_RAND_NM = 1;
/** EnteringNearMissMarginNm */
export const VORBEI_RAND_NM = 3;
/** DeadbandExitMultiplier */
export const AUSSTIEG_FAKTOR = 1.2;

export const neuesGedaechtnis = (): BandGedaechtnis => ({ drin: new Set(), kommt: new Map(), band: new Set() });
const gedaechtnisModul = neuesGedaechtnis();

/**
 * Bucket 8 für Center aus VATSpy (ComputeBucket8Highlight): drin oder entlang des
 * Kurses binnen 100 NM, ohne die gerade gerasteten (`gerastet`), mit der Dämpfung
 * des Originals; dann das Band um den nächsten.
 */
export function centerBand(
  lotsen: readonly LotseRoh[],
  pos: { lat: number; lon: number; kurs_deg?: number } | null,
  umrisse: readonly FirUmriss[],
  gerastet: ReadonlySet<string>,
  g: BandGedaechtnis = gedaechtnisModul,
): CenterBand {
  const leer: CenterBand = { nm: {}, drin: [] };
  // PruneDeadbandCommitted: nur, wer noch online ist.
  const online = new Set(lotsen.map((l) => l.callsign));
  for (const cs of [...g.drin]) if (!online.has(cs)) g.drin.delete(cs);
  for (const cs of [...g.kommt.keys()]) if (!online.has(cs)) g.kommt.delete(cs);
  for (const cs of [...g.band]) if (!online.has(cs) || !istCenter(cs)) g.band.delete(cs);
  if (!pos) return leer;
  const kurs = pos.kurs_deg !== undefined && Number.isFinite(pos.kurs_deg) ? pos.kurs_deg : null;
  const treffer = new Map<string, { nm: number; drin: boolean }>();
  const merke = (cs: string, nm: number, drin: boolean) => {
    const alt = treffer.get(cs);
    if (!alt || nm < alt.nm) treffer.set(cs, { nm, drin });
  };
  const drinJetzt = new Set<string>();
  const kommtJetzt = new Map<string, number>();
  const ringeVon = new Map<string, [number, number][][]>();
  for (const u of umrisse) {
    const wer = besitzer(u, lotsen);
    if (wer.length === 0) continue;
    for (const l of wer) ringeVon.set(l.callsign, [...(ringeVon.get(l.callsign) ?? []), ...u.ringe]);
    for (let k = 0; k < u.ringe.length; k++) {
      if (abstandZurHuelle(pos.lat, pos.lon, u.huellen[k]) > KURS_MAX_NM) continue;
      if (imRing(pos.lat, pos.lon, u.ringe[k])) {
        for (const l of wer) drinJetzt.add(l.callsign);
        continue;
      }
      if (kurs === null) continue;
      const nm = eintrittEntlangKurs(pos.lat, pos.lon, kurs, u.ringe[k]);
      if (nm === null || nm > KURS_MAX_NM) continue;
      for (const l of wer) kommtJetzt.set(l.callsign, Math.min(nm, kommtJetzt.get(l.callsign) ?? Infinity));
    }
  }
  // drin; wer es war, bleibt bis 1 NM hinter der Grenze.
  for (const cs of drinJetzt) {
    if (gerastet.has(cs)) continue;
    g.drin.add(cs);
    merke(cs, 0, true);
  }
  for (const cs of [...g.drin]) {
    if (drinJetzt.has(cs)) continue;
    const ringe = ringeVon.get(cs) ?? [];
    const bleibt = !gerastet.has(cs) && ringe.some((r) => abstandZumRing(pos.lat, pos.lon, r) <= DRIN_RAND_NM);
    if (bleibt) merke(cs, 0, true);
    else g.drin.delete(cs);
  }
  // kommt; wer es war, bleibt, solange der Kurs den Umriss noch auf 3 NM streift.
  for (const [cs, nm] of kommtJetzt) {
    if (gerastet.has(cs) || drinJetzt.has(cs)) continue;
    g.kommt.set(cs, nm);
    merke(cs, nm, false);
  }
  for (const [cs, nm] of [...g.kommt]) {
    if (kommtJetzt.has(cs) && !gerastet.has(cs) && !drinJetzt.has(cs)) continue;
    const ringe = ringeVon.get(cs) ?? [];
    const quer = kurs === null ? null : Math.min(...ringe.map((r) => vorbeiflugAbstand(pos.lat, pos.lon, kurs, r) ?? Infinity));
    const bleibt = !gerastet.has(cs) && quer !== null && quer <= VORBEI_RAND_NM;
    if (bleibt) merke(cs, nm, false);
    else g.kommt.delete(cs);
  }
  if (treffer.size === 0) {
    g.band.clear();
    return leer;
  }
  const anker = Math.min(...[...treffer.values()].map((x) => x.nm));
  const band: CenterBand = { nm: {}, drin: [] };
  for (const [cs, x] of treffer) {
    // PassesDeadband: hinein bis Anker × 1,10, wer drin ist, bleibt bis × 1,10 × 1,20.
    const grenze = anker * BAND_FAKTOR * (g.band.has(cs) ? AUSSTIEG_FAKTOR : 1);
    if (x.nm > grenze) { g.band.delete(cs); continue; }
    g.band.add(cs);
    band.nm[cs] = x.nm;
    if (x.drin) band.drin.push(cs);
  }
  for (const cs of [...g.band]) if (!treffer.has(cs)) g.band.delete(cs);
  return band;
}

/** ComputeEtaMinutesByCallsign: nur Center im Band, die nicht schon „drin“ sind;
 *  im Horizontalflug (|VS| < 500) oder über FL150, mit Fahrt über Grund. */
export function centerEta(
  band: CenterBand,
  p: { gs_kt: number; vs_fpm: number; hoehe_ft: number } | null,
): Record<string, number> {
  const r: Record<string, number> = {};
  if (!p) return r;
  const geeignet = Math.abs(p.vs_fpm) < ETA_VS_MAX_FPM || p.hoehe_ft > ETA_STEIGEN_MIN_FT;
  if (!geeignet || !(p.gs_kt > 1)) return r;
  for (const [cs, nm] of Object.entries(band.nm)) if (!band.drin.includes(cs)) r[cs] = (nm / p.gs_kt) * 60;
  return r;
}
