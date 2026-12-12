// Gekoppelte Frequenzen (Cross-Couple) der Lotsen (Thomas 12.12.2026: „wir
// brauchen das oft in Europa bzw. Deutschland“).
//
// Ein Lotse kann über Audio for VATSIM auf mehreren Frequenzen senden und
// empfangen. vPilot und der Datafeed nennen nur seine Hauptfrequenz; die
// übrigen stehen allein im Senderverzeichnis `transceivers-data.json`. VATGER
// koppelt z. B. in Frankfurt alle Turm- und alle APP/DEP-Frequenzen immer
// (SOP FIR Langen) und schickt Piloten auf die Frequenz ihrer Bahn. Wer dann
// 119.905 rastet, spricht mit EDDF_C1_TWR (Hauptfrequenz 118.780) — ohne diese
// Daten erkannte AeroACARS das nicht („auf COM1“, „contact me“, nächster Lotse).
//
// Das Verzeichnis unterscheidet nicht zwischen gekoppelt, nur mitgehört und
// nur gesendet (AFV-Handbuch 6.3/6.5, gemessen 12.12.2026). Deshalb heißt es
// in der Anzeige neutral „auch auf“.
//
// Gleiche Frequenzen gibt es mehrfach (12.12.2026: 121.730 Hauptfrequenz von
// EDDK_GND und gekoppelt bei EDDM_2_GND). Wer auf einer Frequenz „zuständig“
// ist, entscheidet deshalb die Funkreichweite: AFV rechnet Sichtlinie
// (Handbuch „VHF Radio Range“), hier dieselbe Formel mit Untergrenze.

import { mitZeitgrenze } from "./abbruch";
import { entfernungNm } from "./vatsimNetz";
import { bereichVon, type EigenePosition, type LotseRoh } from "./vatsimLotsen";

const SENDER_URL = "https://data.vatsim.net/v3/transceivers-data.json";
/** VATSIM erneuert das Verzeichnis alle 15 s (Cache-Control max-age=15). */
const SENDER_CACHE_TTL_MS = 15_000;
/** Etwa 0,8 MB; dieselbe Zeitgrenze wie der Datafeed. */
const SENDER_ZEITGRENZE_MS = 15_000;

/** Notruffrequenz: hören einige Türme mit, ist aber keine Kopplung. */
const GUARD_KHZ = 121_500;
/** Advisory/Unicom: gehört keinem Lotsen. */
const ADVISORY_KHZ = 122_800;
/** Untergrenze der Reichweite: Bodenstation mit 5 m Mast und Flugzeug am Boden
 *  ergäben nach der Sichtlinienformel nur gut 3 NM — zu wenig für große Plätze.
 *  Zwei Plätze mit derselben Bodenfrequenz liegen in Deutschland weit weiter
 *  auseinander (gemessen 12.12.: EDDK/EDDM 121.730, EDDC/EDDW 121.755). */
const MIN_REICHWEITE_NM = 20;

export interface Sender {
  khz: number;
  lat: number;
  lon: number;
  agl_m: number;
}

/** Sender je Rufzeichen. */
export type SenderJe = ReadonlyMap<string, readonly Sender[]>;

/** Hz → kHz auf dem 5-kHz-Raster der Kanalnamen. Das Verzeichnis trägt
 *  Rauschen im Hz-Bereich (121500015); Werte, die weiter als 200 Hz vom Raster
 *  liegen, sind keine Kanalnamen und zählen nicht (gemessen 12.12.: 0 von 1619
 *  Lotsensendern). */
export function khzAusHz(hz: number): number | null {
  if (!Number.isFinite(hz)) return null;
  const rest = hz % 5000;
  if (Math.min(rest, 5000 - rest) > 200) return null;
  return Math.round(hz / 5000) * 5;
}

/** Wie `frequenzGueltig` (VatsimPanel.tsx): Flugfunkband, Kanalname. */
function funkKanal(khz: number): boolean {
  return khz >= 118_000 && khz <= 136_990 && khz % 5 === 0 && khz % 25 !== 20;
}

/** Rohdaten → Sender je Rufzeichen. Fehlerhafte Einträge fallen weg. */
export function senderAusRoh(roh: unknown): Map<string, Sender[]> {
  const je = new Map<string, Sender[]>();
  if (!Array.isArray(roh)) return je;
  for (const e of roh) {
    const cs = (e as { callsign?: unknown })?.callsign;
    const liste = (e as { transceivers?: unknown })?.transceivers;
    if (typeof cs !== "string" || !Array.isArray(liste)) continue;
    const s: Sender[] = [];
    for (const x of liste) {
      const t = x as { frequency?: unknown; latDeg?: unknown; lonDeg?: unknown; heightAglM?: unknown };
      if (typeof t.frequency !== "number" || typeof t.latDeg !== "number" || typeof t.lonDeg !== "number") continue;
      const khz = khzAusHz(t.frequency);
      if (khz === null || !Number.isFinite(t.latDeg) || !Number.isFinite(t.lonDeg)) continue;
      const agl = typeof t.heightAglM === "number" && Number.isFinite(t.heightAglM) ? Math.max(0, t.heightAglM) : 0;
      s.push({ khz, lat: t.latDeg, lon: t.lonDeg, agl_m: agl });
    }
    if (s.length) je.set(cs, s);
  }
  return je;
}

let senderCache: { daten: SenderJe; zeit: number } | null = null;
let senderLaeuft: Promise<SenderJe> | null = null;

/** Nur für Tests. */
export function _senderCacheLeeren(): void {
  senderCache = null;
  senderLaeuft = null;
}

/** Holt das Senderverzeichnis; wie `fetchVatsimData` mit 15-s-Speicher und
 *  einem geteilten Abruf für alle Aufrufer. */
export async function ladeSender(): Promise<SenderJe> {
  if (senderCache && Date.now() - senderCache.zeit < SENDER_CACHE_TTL_MS) return senderCache.daten;
  if (senderLaeuft) return senderLaeuft;
  senderLaeuft = (async () => {
    const res = await fetch(SENDER_URL, { signal: mitZeitgrenze(undefined, SENDER_ZEITGRENZE_MS) });
    if (!res.ok) throw new Error(`transceivers HTTP ${res.status}`);
    const daten = senderAusRoh(await res.json());
    senderCache = { daten, zeit: Date.now() };
    return daten as SenderJe;
  })().finally(() => {
    senderLaeuft = null;
  });
  return senderLaeuft;
}

/** Weitere Frequenzen eines Lotsen: alle Senderfrequenzen außer der
 *  Hauptfrequenz, ohne Notruf und Advisory, aufsteigend, ohne Dubletten.
 *  ATIS-Stationen haben keine. */
export function weitereFrequenzen(l: LotseRoh, sender: SenderJe | null): number[] {
  if (!sender || bereichVon(l.callsign) === "ATIS") return [];
  const s = sender.get(l.callsign);
  if (!s) return [];
  const r = new Set<number>();
  for (const x of s) {
    if (x.khz === l.frequenz_khz || x.khz === GUARD_KHZ || x.khz === ADVISORY_KHZ || !funkKanal(x.khz)) continue;
    r.add(x.khz);
  }
  return [...r].sort((a, b) => a - b);
}

/** Reichweite in NM nach der Sichtlinienformel 1,23·(√h₁ + √h₂), h in Fuß über
 *  Grund; nie unter {@link MIN_REICHWEITE_NM}. */
export function reichweiteNm(senderAglM: number, eigeneAglFt: number): number {
  const sicht = 1.23 * (Math.sqrt(Math.max(0, senderAglM) * 3.28084) + Math.sqrt(Math.max(0, eigeneAglFt)));
  return Math.max(MIN_REICHWEITE_NM, sicht);
}

/**
 * Wer auf `khz` für die eigene Position zuständig ist: unter allen Sendern auf
 * dieser Frequenz in Reichweite zuerst die Lotsen, deren Hauptfrequenz das ist
 * (dort der nächste), sonst der nächste gekoppelte. Ohne eigene Position: der
 * Lotse, wenn genau einer die Frequenz hat. Sonst `null` (nicht entscheidbar).
 */
export function zustaendigAuf(
  khz: number,
  lotsen: readonly LotseRoh[],
  sender: SenderJe | null,
  p: EigenePosition | null,
): string | null {
  if (!sender) return null;
  const mit = lotsen.filter((l) => bereichVon(l.callsign) !== "ATIS" && (l.frequenz_khz === khz || weitereFrequenzen(l, sender).includes(khz)));
  if (!p) return mit.length === 1 ? mit[0].callsign : null;
  let best: { cs: string; haupt: boolean; nm: number } | null = null;
  for (const l of mit) {
    const haupt = l.frequenz_khz === khz;
    for (const s of sender.get(l.callsign) ?? []) {
      if (s.khz !== khz) continue;
      const nm = entfernungNm(p.lat, p.lon, s.lat, s.lon);
      if (nm > reichweiteNm(s.agl_m, p.agl_ft)) continue;
      if (!best || (haupt && !best.haupt) || (haupt === best.haupt && nm < best.nm)) best = { cs: l.callsign, haupt, nm };
    }
  }
  return best?.cs ?? null;
}

/**
 * Lotsen mit Kopplung: `weitere` (Anzeige) und `hoert` (Frequenzen, auf denen
 * man ihn für die eigene Position erreicht; Grundlage für „auf COM1“,
 * Sortierung, nächster Lotse, „contact me“).
 *
 * - Hauptfrequenz: zählt wie bisher, außer das Verzeichnis kennt Sender des
 *   Lotsen und für die eigene Position ist auf ihr ein anderer zuständig
 *   (EDDK_GND 121.730, wenn man in München steht).
 * - Weitere Frequenz: zählt nur, wenn der Lotse auf ihr zuständig ist und kein
 *   Lotse ohne Sender im Verzeichnis sie als Hauptfrequenz hat.
 * Ohne Verzeichnis bleibt alles wie bisher (nur Hauptfrequenz).
 */
export function mitKopplung<T extends LotseRoh>(
  lotsen: readonly T[],
  sender: SenderJe | null,
  p: EigenePosition | null,
): (T & { weitere: number[]; hoert: number[] })[] {
  const zust = new Map<number, string | null>();
  const wer = (khz: number) => {
    if (!zust.has(khz)) zust.set(khz, zustaendigAuf(khz, lotsen, sender, p));
    return zust.get(khz) ?? null;
  };
  // Hauptfrequenzen von Lotsen, deren Sender (noch) fehlen: dort ist nicht
  // entscheidbar, wer zuständig ist, also bleibt es beim bisherigen Stand
  // (Hauptfrequenz zählt) und kein Koppelnder bekommt sie zusätzlich (Codex-Befund 12.12.).
  const hauptOhneSender = new Set(
    lotsen.filter((l) => bereichVon(l.callsign) !== "ATIS" && !(sender?.get(l.callsign)?.length)).map((l) => l.frequenz_khz),
  );
  return lotsen.map((l) => {
    const weitere = weitereFrequenzen(l, sender);
    const eigeneSender = (sender?.get(l.callsign)?.length ?? 0) > 0;
    const hoert: number[] = [];
    const z = eigeneSender ? wer(l.frequenz_khz) : null;
    if (!(z !== null && z !== l.callsign)) hoert.push(l.frequenz_khz);
    for (const k of weitere) if (!hauptOhneSender.has(k) && wer(k) === l.callsign) hoert.push(k);
    return { ...l, weitere, hoert };
  });
}
