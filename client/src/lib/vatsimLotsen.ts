// Lotsenliste der VATSIM-Seite: Gruppen, Marken, „nächster Lotse“ und
// „contact me“. Reine Funktionen (getestet in vatsimLotsen.test.ts).
//
// Vorbild ist das Handoff-Plugin (sushiat/vpilot-handoff), Abgleich-Liste
// F1–F4 in GSG/docs/vatsim-umbau-abgleichliste.md. Abweichung: Das Original
// prüft Boden- und Center-Bereiche gegen VATGlasses-Umrisse; hier zählen
// Entfernungen zum Sichtmittelpunkt des Lotsen, weil der Client die Umrisse
// nicht lädt. Für Center gilt deshalb der nächstgelegene im Umkreis.

import { entfernungNm } from "./vatsimNetz";

export interface LotseRoh {
  callsign: string;
  frequenz_khz: number;
  lat: number;
  lon: number;
}

export interface EigenePosition {
  lat: number;
  lon: number;
  hoehe_ft: number;
  agl_ft: number;
  gs_kt: number;
  vs_fpm: number;
  am_boden: boolean;
}

export interface NachrichtRoh {
  art: "privat" | "funk" | "rundruf";
  von: string;
  text: string;
  ausgehend: boolean;
  zeit_ms: number;
}

/** Wie lange „contact me“ und SELCAL an der Zeile stehen bleiben. */
export const MARKE_MS = 5 * 60_000;
/** Lotsen, die so kurz nach dem Verbinden auftauchen, sind nicht „neu“ (Verbindungsschwall). */
export const SCHWALL_MS = 15_000;

/** DEL→GND→TWR→APP/DEP→CTR; ATIS und Sonstiges stehen außerhalb der Kette. */
const STUFE: Record<string, number> = { DEL: 0, GND: 1, TWR: 2, APP: 3, DEP: 3, CTR: 4, FSS: 4 };

/** Funkwort je Platz-Station (international üblich, wie VATSIM Radar). */
const PLATZ_WORT: Record<string, string> = { DEL: "Delivery", GND: "Ground", TWR: "Tower", APP: "Approach", DEP: "Departure", ATIS: "ATIS", RMP: "Apron" };

/** Stationsname aus der ersten Info-Zeile des Lotsen (Feed `text_atis`), wie das
 *  Handoff-Plugin (VatAtisStationNameExtractor.cs, MIT): Trenner " - ", " | ",
 *  " / ", "."; Logon-Wörter CPDLC/DCL/PDC abschneiden; höchstens drei Wörter
 *  und ein Funkwort am Wortende, sonst null (Plauder-/Witztext). */
const ROLLEN = ["Tower", "Ground", "Delivery", "Approach", "Departure", "Control", "Centre", "Center", "Radar", "Radio", "Apron", "Clearance"];
export function stationAusInfo(zeilen: readonly string[] | undefined): string | null {
  const zeile = zeilen?.[0]?.trim();
  if (!zeile) return null;
  const zitat = /^(["'“])/.exec(zeile);
  let k: string;
  if (zitat) {
    const zu = zitat[1] === "“" ? "”" : zitat[1];
    const ende = zeile.indexOf(zu, 1);
    k = ende > 1 ? zeile.slice(1, ende) : "";
  } else {
    k = zeile.toLowerCase().startsWith("callsign ") ? zeile.slice(9) : zeile;
    const schnitte = [" - ", " | ", " / ", "."].map((s) => k.indexOf(s)).filter((i) => i >= 0);
    if (schnitte.length) k = k.slice(0, Math.min(...schnitte));
  }
  const woerter = k.split(/\s+/).filter(Boolean);
  const logon = woerter.findIndex((w) => w.split("/").some((teil) => ["CPDLC", "DCL", "PDC"].includes(teil.toUpperCase())));
  const name = (logon >= 0 ? woerter.slice(0, logon) : woerter).join(" ").replace(/[.\s]+$/, "");
  const w = name.split(/\s+/).filter(Boolean);
  if (w.length === 0 || w.length > 3) return null;
  if (!w.some((x) => ROLLEN.some((r) => x.toLowerCase().endsWith(r.toLowerCase())))) return null;
  return /[a-z]/.test(name) ? name : name.toLowerCase().replace(/(^|[\s-])(\p{L})/gu, (_m, a: string, b: string) => a + b.toUpperCase());
}

/** Name der Station zum Rufzeichen aus den VatSpy-Daten: Center „Langen Radar“
 *  (FIR-Name + Länderwort), Platz „Frankfurt Tower“. Unbekannt → null
 *  (vPilot liefert keinen Stationsnamen, nur Rufzeichen und Frequenz). */
export function stationsname(callsign: string, namen: { platzNamen: Map<string, string>; firNamen: Map<string, string> } | null): string | null {
  if (!namen) return null;
  const teile = callsign.toUpperCase().split("_");
  if (teile.length < 2) return null;
  const bereich = teile[teile.length - 1];
  const praefix = teile[0];
  if (bereich === "CTR" || bereich === "FSS") {
    return (teile.length > 2 ? namen.firNamen.get(`${praefix}_${teile[1]}`) : undefined) ?? namen.firNamen.get(praefix) ?? null;
  }
  const wort = PLATZ_WORT[bereich];
  if (!wort) return null;
  const platz = namen.platzNamen.get(praefix);
  if (platz) return `${platz} ${wort}`;
  // Sammel-Anflug ohne eigenen Platz (z. B. EDGG_APP): Name des Centers.
  return bereich === "APP" || bereich === "DEP" ? namen.firNamen.get(praefix) ?? null : null;
}

export function bereichVon(callsign: string): string {
  const teile = callsign.toUpperCase().split("_");
  const letzter = teile[teile.length - 1] ?? "";
  return ["DEL", "GND", "TWR", "APP", "DEP", "CTR", "FSS", "ATIS", "OBS"].includes(letzter) ? letzter : "SONST";
}

export function stufeVon(callsign: string): number | null {
  return STUFE[bereichVon(callsign)] ?? null;
}

/** Flughafen eines Platzlotsen (EDDF_N_GND → EDDF), sonst `null`. */
export function flughafenVon(callsign: string): string | null {
  const b = bereichVon(callsign);
  if (!["DEL", "GND", "TWR", "APP", "DEP", "ATIS"].includes(b)) return null;
  const vorn = callsign.toUpperCase().split("_")[0] ?? "";
  return /^[A-Z]{4}$/.test(vorn) ? vorn : null;
}

const istPlatz = (l: LotseRoh) => l.lat !== 0 || l.lon !== 0;

function abstand(p: EigenePosition, l: LotseRoh): number {
  return istPlatz(l) ? entfernungNm(p.lat, p.lon, l.lat, l.lon) : Number.POSITIVE_INFINITY;
}

/** Kommt der Lotse für diesen Flug jetzt in Frage (Vorauswahl je Phase)? */
export function inFrage(l: LotseRoh, p: EigenePosition | null, flughaefen: readonly string[], naechsterCenter: string | null): boolean {
  const b = bereichVon(l.callsign);
  const platz = flughafenVon(l.callsign);
  const nm = p ? abstand(p, l) : 0;
  const amBoden = !p || p.am_boden || p.agl_ft < 50;
  // Flughäfen des Flugs zählen immer, außer man ist in der Luft schon weit weg
  // (nach dem Abflug ist dessen Delivery kein „nächster“ mehr).
  // Ziel (zweiter Eintrag) schon ab 120 NM, damit der Anflug rechtzeitig erscheint.
  if (platz && flughaefen.includes(platz) && b !== "ATIS") return amBoden || nm <= (platz === flughaefen[0] ? 40 : 120);
  if (!p) return false;
  switch (b) {
    case "DEL":
    case "GND":
      return amBoden && nm <= 5;
    case "TWR":
      return amBoden ? nm <= 5 : p.agl_ft < 10_000 && nm <= 20;
    case "APP":
    case "DEP":
      return nm <= (amBoden ? 20 : 30);
    case "CTR":
    case "FSS":
      return l.callsign === naechsterCenter;
    default:
      return false;
  }
}

/** Nächstgelegener Center im Umkreis von 300 NM (Ersatz für den Umriss). */
export function naechsterCenter(lotsen: readonly LotseRoh[], p: EigenePosition | null): string | null {
  if (!p) return null;
  let best: { cs: string; nm: number } | null = null;
  for (const l of lotsen) {
    const b = bereichVon(l.callsign);
    if (b !== "CTR" && b !== "FSS") continue;
    const nm = abstand(p, l);
    if (nm <= 300 && (!best || nm < best.nm)) best = { cs: l.callsign, nm };
  }
  return best?.cs ?? null;
}

export interface Naechster {
  /** Genau einer kommt als nächster in Frage. */
  sicher: string | null;
  /** Mehrere auf derselben Stufe: alle „wahrscheinlich“. */
  wahrscheinlich: string[];
  /** Minuten bis zum Wechsel, nur im Horizontalflug oder über FL150. */
  etaMin: number | null;
  /** X2 wie Handoff (`etaMinutes` je Lotse): Minuten je Kandidat, auch bei mehreren „wahrscheinlich“. */
  etaJe?: Record<string, number>;
}

/** Text der ETA-Marke wie Handoff: „ETA 12′“, unter einer Minute „ETA <1′“. */
export function etaMarke(min: number | undefined): string | null {
  if (min === undefined || !Number.isFinite(min) || min < 0) return null;
  return min < 1 ? "ETA <1\u2032" : `ETA ${Math.round(min)}\u2032`;
}

/**
 * Nächster Lotse in der Kette. Ausgangspunkt ist der Lotse auf COM1; ohne
 * ihn die Stufe vor DEL. Abwärts (Landung) läuft die Kette, wenn man in der
 * Luft sinkt und dem Ziel näher ist als dem Abflug.
 */
export function naechsterLotse(
  lotsen: readonly LotseRoh[],
  p: EigenePosition | null,
  flughaefen: readonly string[],
  com1Khz: number | null,
  abflug: string | null,
  ziel: string | null,
): Naechster {
  const leer: Naechster = { sicher: null, wahrscheinlich: [], etaMin: null };
  const center = naechsterCenter(lotsen, p);
  const kandidaten = lotsen.filter((l) => stufeVon(l.callsign) !== null && inFrage(l, p, flughaefen, center));
  if (kandidaten.length === 0) return leer;

  const aktuell = lotsen.find((l) => com1Khz !== null && l.frequenz_khz === com1Khz && stufeVon(l.callsign) !== null);
  const abflugPlatz = lotsen.find((l) => flughafenVon(l.callsign) === abflug);
  const zielPlatz = lotsen.find((l) => flughafenVon(l.callsign) === ziel);
  const inDerLuft = p !== null && !p.am_boden && p.agl_ft >= 50;
  const zuZiel = p && zielPlatz ? abstand(p, zielPlatz) : Number.POSITIVE_INFINITY;
  const zuAbflug = p && abflugPlatz ? abstand(p, abflugPlatz) : Number.POSITIVE_INFINITY;
  const abwaerts = inDerLuft && (p?.vs_fpm ?? 0) < -300 && zuZiel < zuAbflug;

  const stufe = aktuell ? (stufeVon(aktuell.callsign) as number) : abwaerts ? 5 : -1;
  const weiter = kandidaten.filter((l) => {
    if (l.callsign === aktuell?.callsign) return false;
    const s = stufeVon(l.callsign) as number;
    const platz = flughafenVon(l.callsign);
    // Abwärts zählen Center und die Lotsen des Ziels, aufwärts alles außer dem Ziel.
    if (abwaerts) return s < stufe && (platz === null || platz === ziel);
    return s > stufe && (platz === null || platz !== ziel || ziel === abflug);
  });
  if (weiter.length === 0) return leer;
  const ziehen = abwaerts ? Math.max(...weiter.map((l) => stufeVon(l.callsign) as number)) : Math.min(...weiter.map((l) => stufeVon(l.callsign) as number));
  const stufeGleich = weiter.filter((l) => stufeVon(l.callsign) === ziehen);

  const etaJe: Record<string, number> = {};
  if (p && inDerLuft && p.gs_kt > 50 && (Math.abs(p.vs_fpm) < 300 || p.hoehe_ft > 15_000)) {
    for (const l of stufeGleich) {
      const nm = abstand(p, l);
      if (Number.isFinite(nm)) etaJe[l.callsign] = Math.max(0, (nm / p.gs_kt) * 60);
    }
  }
  if (stufeGleich.length === 1) {
    const roh = etaJe[stufeGleich[0].callsign];
    return { sicher: stufeGleich[0].callsign, wahrscheinlich: [], etaMin: roh === undefined ? null : Math.round(roh), etaJe };
  }
  return { sicher: null, wahrscheinlich: stufeGleich.map((l) => l.callsign), etaMin: null, etaJe };
}

const FREQUENZ_IM_TEXT = /\b1(?:[0-2]\d|3[0-6])\.\d{1,3}\b/;

/** „123.45“ → 123450 (kHz), sonst `null`. */
export function frequenzAusText(text: string): number | null {
  const m = FREQUENZ_IM_TEXT.exec(text);
  if (!m) return null;
  const [mhz, nach = ""] = m[0].split(".");
  return Number(mhz) * 1000 + Number(nach.padEnd(3, "0"));
}

export interface ContactMe {
  callsign: string;
  /** Frequenz aus der Nachricht (falls genannt). */
  khz: number | null;
  zeit_ms: number;
  /** Wortlaut des Lotsen, steht wie in Handoff direkt in der Zeile. */
  text: string;
}

/**
 * Lotsen, die per Privatnachricht „contact me“ geschrieben haben (je Absender
 * die jüngste, höchstens 5 min alt). Erledigt, sobald die genannte Frequenz
 * auf COM1 oder COM2 aktiv ist; nennt der Text keine, zählt die bekannte
 * Frequenz des Lotsen (`lotsen`, F1).
 */
export function contactMe(
  nachrichten: readonly NachrichtRoh[],
  jetzt: number,
  aktiv: readonly (number | null)[],
  lotsen: Readonly<Record<string, { frequenz_khz: number }>> = {},
): ContactMe[] {
  const je = new Map<string, ContactMe>();
  for (const n of nachrichten) {
    if (n.art !== "privat" || n.ausgehend || !/contact me/i.test(n.text)) continue;
    if (jetzt - n.zeit_ms > MARKE_MS) continue;
    const alt = je.get(n.von);
    if (!alt || alt.zeit_ms <= n.zeit_ms) je.set(n.von, { callsign: n.von, khz: frequenzAusText(n.text), zeit_ms: n.zeit_ms, text: n.text });
  }
  return [...je.values()].filter((c) => {
    const khz = c.khz ?? lotsen[c.callsign]?.frequenz_khz ?? null;
    return khz === null || !aktiv.includes(khz);
  });
}

/** SELCAL steht 5 min an der Zeile des rufenden Lotsen. */
export function selcalAktiv(selcal: { von: string; zeit_ms: number } | null, jetzt: number): string | null {
  return selcal && jetzt - selcal.zeit_ms <= MARKE_MS ? selcal.von : null;
}

export type Gruppe = "fest" | "hier" | "route" | "ziel";

/** Gruppe einer Zeile: Abflug („hier“), Ziel, sonst unterwegs. */
export function gruppeVon(callsign: string, abflug: string | null, ziel: string | null, angeheftet: readonly string[]): Gruppe {
  if (angeheftet.includes(callsign)) return "fest";
  const platz = flughafenVon(callsign);
  if (platz && platz === ziel && platz !== abflug) return "ziel";
  if (platz && platz === abflug) return "hier";
  return "route";
}

/**
 * Reihenfolge innerhalb einer Gruppe wie im Original: aktiv abgestimmt (COM1
 * vor COM2), Standby, „contact me“, SELCAL, nächster/wahrscheinlich, dann
 * Kette und Name.
 */
export function rang(
  l: LotseRoh,
  k: { com1: number | null; com2: number | null; standby: readonly (number | null)[]; contact: ReadonlySet<string>; selcal: string | null; naechster: Naechster },
): number {
  if (k.com1 !== null && l.frequenz_khz === k.com1) return 0;
  if (k.com2 !== null && l.frequenz_khz === k.com2) return 1;
  if (k.standby.includes(l.frequenz_khz)) return 2;
  if (k.contact.has(l.callsign)) return 3;
  if (k.selcal === l.callsign) return 4;
  if (k.naechster.sicher === l.callsign || k.naechster.wahrscheinlich.includes(l.callsign)) return 5;
  return 6;
}

export function sortieren<T extends LotseRoh>(lotsen: readonly T[], k: Parameters<typeof rang>[1]): T[] {
  return [...lotsen].sort((a, b) => {
    const r = rang(a, k) - rang(b, k);
    if (r !== 0) return r;
    const sa = stufeVon(a.callsign) ?? (bereichVon(a.callsign) === "ATIS" ? 9 : 8);
    const sb = stufeVon(b.callsign) ?? (bereichVon(b.callsign) === "ATIS" ? 9 : 8);
    return sa !== sb ? sa - sb : a.callsign.localeCompare(b.callsign);
  });
}
