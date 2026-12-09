// Center-Zuständigkeit und ETA wie Handoff (VatSpyBoundaryLookup.cs, ComputeBucket8Highlight,
// ComputeEtaMinutesByCallsign). Werte nach den Konstanten des Originals.
import { describe, expect, it } from "vitest";
import { centerBand as centerBandMit, centerEta, eintrittEntlangKurs, firUmrisse, imRing, neuesGedaechtnis, type BandGedaechtnis } from "./vatsimFir";

/** Ohne Vorgeschichte (die Dämpfung hat eigene Tests unten). */
const centerBand = (...a: Parameters<typeof centerBandMit>) => centerBandMit(a[0], a[1], a[2], a[3], neuesGedaechtnis());

const rechteck = (id: string, w: number, s: number, o: number, n: number) => ({
  type: "Feature" as const, properties: { id }, geometry: { type: "Polygon" as const, coordinates: [[[w, s], [o, s], [o, n], [w, n], [w, s]]] },
});
// EDGG 6–10° O / 49–51° N, EBBU 2–6° O / 49.5–51.5° N (grenzt bei 6° an EDGG).
const GEO = new Map([
  ["EDGG", rechteck("EDGG", 6, 49, 10, 51)],
  ["EBBU", rechteck("EBBU", 2, 49.5, 6, 51.5)],
  ["LFFF", { type: "Feature" as const, properties: { id: "LFFF" }, geometry: { type: "MultiPolygon" as const, coordinates: [[[[0, 46], [2, 46], [2, 48], [0, 48], [0, 46]]], [[[3, 46], [4, 46], [4, 47], [3, 47], [3, 46]]]] } }],
]);
const GRENZEN = [
  { id: "EDGG", name: "Langen", praefixe: ["EDGG"] },
  { id: "EBBU", name: "Brussels", praefixe: ["EBBU"] },
  { id: "LFFF", name: "Paris", praefixe: ["LFFF"] },
  { id: "XXXX", name: "Ohne Umriss", praefixe: ["XXXX"] },
];
const U = firUmrisse(GRENZEN, GEO);
const L = (callsign: string, frequenz_khz = 124725) => ({ callsign, frequenz_khz, lat: 50, lon: 8 });
const LOTSEN = [L("EDGG_KTG_CTR"), L("EBBU_W_CTR", 128205), L("EBBU_E_CTR", 131100), L("EDDF_TWR", 119900), L("LFFF_CTR", 128000)];

describe("FIR-Umrisse (VatSpyDataModel.Combine)", () => {
  it("Polygon und MultiPolygon werden Ringe, ohne Geometrie fällt die Grenze weg", () => {
    expect(U.map((u) => [u.id, u.ringe.length])).toEqual([["EDGG", 1], ["EBBU", 1], ["LFFF", 2]]);
    expect(imRing(50, 8, U[0].ringe[0])).toBe(true);
    expect(imRing(52, 8, U[0].ringe[0])).toBe(false);
  });
  it("Eintritt entlang des Kurses: Strahl gegen den Ring, sonst null", () => {
    // 50° N, 5° O, Kurs 090: Grenze bei 6° O ≈ 60·cos(50°) ≈ 38,6 NM.
    const nm = eintrittEntlangKurs(50, 5, 90, U[0].ringe[0])!;
    expect(nm).toBeCloseTo(60 * Math.cos((50 * Math.PI) / 180), 1);
    expect(eintrittEntlangKurs(50, 5, 270, U[0].ringe[0])).toBeNull();
  });
});

describe("Center-Band (Bucket 8) und ETA (8c)", () => {
  it("drin: Abstand 0, Band nur mit den Centern dieses Umrisses, keine ETA", () => {
    const b = centerBand(LOTSEN, { lat: 50, lon: 8, kurs_deg: 270 }, U, new Set());
    expect(b.nm).toEqual({ EDGG_KTG_CTR: 0 });
    expect(b.drin).toEqual(["EDGG_KTG_CTR"]);
    expect(centerEta(b, { gs_kt: 450, vs_fpm: 0, hoehe_ft: 36000 })).toEqual({});
  });
  it("kommt: entlang des Kurses binnen 100 NM, alle Center desselben Umrisses gleichauf", () => {
    // Im EBBU nach Osten Richtung EDGG: EDGG kommt, aber EBBU (drin) ist der Anker 0.
    const inEbbu = centerBand(LOTSEN, { lat: 50, lon: 5, kurs_deg: 90 }, U, new Set());
    expect(Object.keys(inEbbu.nm).sort()).toEqual(["EBBU_E_CTR", "EBBU_W_CTR"]);
    // Beide EBBU-Lotsen gerastet: sie fallen raus, EDGG wird Anker.
    const w = centerBand(LOTSEN, { lat: 50, lon: 5, kurs_deg: 90 }, U, new Set(["EBBU_W_CTR", "EBBU_E_CTR"]));
    expect(Object.keys(w.nm)).toEqual(["EDGG_KTG_CTR"]);
    expect(w.nm.EDGG_KTG_CTR).toBeCloseTo(38.6, 0);
    expect(w.drin).toEqual([]);
    // ETA = Strecke / GS: 38,6 NM bei 463 kt ≈ 5 min.
    expect(centerEta(w, { gs_kt: 463, vs_fpm: -200, hoehe_ft: 12000 }).EDGG_KTG_CTR).toBeCloseTo(5, 0);
  });
  it("ETA nur im Horizontalflug (|VS| < 500) oder über FL150, und mit Fahrt", () => {
    const w = centerBand(LOTSEN, { lat: 50, lon: 5, kurs_deg: 90 }, U, new Set(["EBBU_W_CTR", "EBBU_E_CTR"]));
    expect(centerEta(w, { gs_kt: 300, vs_fpm: -1500, hoehe_ft: 12000 })).toEqual({});
    expect(Object.keys(centerEta(w, { gs_kt: 300, vs_fpm: -1500, hoehe_ft: 16000 }))).toEqual(["EDGG_KTG_CTR"]);
    expect(centerEta(w, { gs_kt: 0, vs_fpm: 0, hoehe_ft: 36000 })).toEqual({});
  });
  it("weiter als 100 NM oder ohne Kurs (Client vor 3.3.1): kein „kommt“", () => {
    // 50° N, 3° O nach Osten: EDGG-Grenze bei 6° O ≈ 116 NM > 100.
    const weit = centerBand([L("EDGG_KTG_CTR")], { lat: 50, lon: 3, kurs_deg: 90 }, U, new Set());
    expect(weit.nm).toEqual({});
    expect(centerBand([L("EDGG_KTG_CTR")], { lat: 50, lon: 5 }, U, new Set()).nm).toEqual({});
  });
  it("Band: zweiter Umriss bis Anker × 1,10 gehört dazu, weiter weg nicht", () => {
    // Von 48,9° N nach Norden: A beginnt bei 49,0° (6 NM).
    const band = (suedB: number) => {
      const geo = new Map([["A", rechteck("A", 6, 49.0, 8, 50)], ["B", rechteck("B", 6, suedB, 8, 50)]]);
      const u = firUmrisse([{ id: "A", name: "A", praefixe: ["AAAA"] }, { id: "B", name: "B", praefixe: ["BBBB"] }], geo);
      return Object.keys(centerBand([L("AAAA_CTR"), L("BBBB_CTR")], { lat: 48.9, lon: 7, kurs_deg: 0 }, u, new Set()).nm).sort();
    };
    expect(band(49.005)).toEqual(["AAAA_CTR", "BBBB_CTR"]); // 6,3 NM ≤ 6,6
    expect(band(49.05)).toEqual(["AAAA_CTR"]); // 9 NM > 6,6
  });
  it("Band: Anker × 1,10 (TieBandMultiplier)", () => {
    // Zwischen EBBU (Grenze 2° O westlich) und EDGG (6° O östlich) auf Kurs 090 von 1,9° O:
    // EBBU 0,1° ≈ 3,9 NM, EDGG 4,1° ≈ 158 NM → nur EBBU.
    const b = centerBand(LOTSEN.filter((l) => l.callsign !== "EBBU_E_CTR"), { lat: 50, lon: 1.9, kurs_deg: 90 }, U, new Set());
    expect(Object.keys(b.nm)).toEqual(["EBBU_W_CTR"]);
  });
});

describe("Dämpfung wie Handoff (Flapping protection)", () => {
  const schritt = (g: BandGedaechtnis, lon: number, kurs = 90, ls = LOTSEN) => centerBandMit(ls, { lat: 50, lon, kurs_deg: kurs }, U, new Set(), g);
  it("drin bleibt bis 1 NM hinter der Grenze (PolygonContainmentDeadbandMarginNm)", () => {
    const g = neuesGedaechtnis();
    const nurEdgg = [L("EDGG_KTG_CTR")];
    // Nach Westen aus EDGG (Grenze 6° O) hinaus.
    expect(schritt(g, 6.05, 270, nurEdgg).drin).toEqual(["EDGG_KTG_CTR"]);
    // 0,01° ≈ 0,4 NM draußen: bleibt drin.
    expect(schritt(g, 5.99, 270, nurEdgg).drin).toEqual(["EDGG_KTG_CTR"]);
    // 0,05° ≈ 1,9 NM draußen: raus.
    expect(schritt(g, 5.95, 270, nurEdgg).drin).toEqual([]);
    // Ohne Vorgeschichte ist 0,4 NM draußen nicht drin.
    expect(schritt(neuesGedaechtnis(), 5.99, 270, nurEdgg).drin).toEqual([]);
  });
  it("„kommt“ bleibt, solange der Kurs den Umriss auf 3 NM streift (EnteringNearMissMarginNm)", () => {
    const g = neuesGedaechtnis();
    const nurEdgg = [L("EDGG_KTG_CTR")];
    // 50,5° N Kurs 090 auf EDGG zu: Treffer.
    expect(Object.keys(centerBandMit(nurEdgg, { lat: 50.5, lon: 5, kurs_deg: 90 }, U, new Set(), g).nm)).toEqual(["EDGG_KTG_CTR"]);
    // Nördlich an der Nordkante (51° N) vorbei, Querabstand ≈ 1,2 NM: kein Treffer, aber gedämpft.
    const knapp = centerBandMit(nurEdgg, { lat: 51.02, lon: 5, kurs_deg: 90 }, U, new Set(), g);
    expect(Object.keys(knapp.nm)).toEqual(["EDGG_KTG_CTR"]);
    expect(centerBandMit(nurEdgg, { lat: 51.02, lon: 5, kurs_deg: 90 }, U, new Set(), neuesGedaechtnis()).nm).toEqual({});
    // Weit vorbei (≈ 6 NM): fällt raus.
    expect(centerBandMit(nurEdgg, { lat: 51.1, lon: 5, kurs_deg: 90 }, U, new Set(), g).nm).toEqual({});
  });
  it("Band lässt erst bei Anker × 1,10 × 1,20 los (DeadbandExitMultiplier)", () => {
    const band = (g: BandGedaechtnis, suedB: number) => {
      const geo = new Map([["A", rechteck("A", 6, 49.0, 8, 50)], ["B", rechteck("B", 6, suedB, 8, 50)]]);
      const u = firUmrisse([{ id: "A", name: "A", praefixe: ["AAAA"] }, { id: "B", name: "B", praefixe: ["BBBB"] }], geo);
      return Object.keys(centerBandMit([L("AAAA_CTR"), L("BBBB_CTR")], { lat: 48.9, lon: 7, kurs_deg: 0 }, u, new Set(), g).nm).sort();
    };
    const g = neuesGedaechtnis();
    expect(band(g, 49.005)).toEqual(["AAAA_CTR", "BBBB_CTR"]); // 6,3 NM ≤ 6,6 hinein
    expect(band(g, 49.02)).toEqual(["AAAA_CTR", "BBBB_CTR"]); // 7,2 NM ≤ 7,92 bleibt
    expect(band(neuesGedaechtnis(), 49.02)).toEqual(["AAAA_CTR"]); // ohne Vorgeschichte nicht
    expect(band(g, 49.04)).toEqual(["AAAA_CTR"]); // 8,4 NM > 7,92 raus
  });
  it("FSS zählt nicht als Center (Handoff ControllerTier: Other)", () => {
    expect(centerBand([L("EDGG_FSS")], { lat: 50, lon: 8, kurs_deg: 0 }, U, new Set()).nm).toEqual({});
  });
});
