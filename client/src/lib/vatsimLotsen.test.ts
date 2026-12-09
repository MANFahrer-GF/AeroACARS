import { describe, expect, it } from "vitest";
import {
  contactMe,
  frequenzAusText,
  gruppeVon,
  inFrage,
  MARKE_MS,
  naechsterCenter,
  etaMarke, naechsterLotse,
  selcalAktiv,
  sortieren,
  type EigenePosition,
  type LotseRoh,
} from "./vatsimLotsen";

const L = (callsign: string, frequenz_khz: number, lat: number, lon: number): LotseRoh => ({ callsign, frequenz_khz, lat, lon });
// Frankfurt, Langen, Brüssel, London-Heathrow
const EDDF_DEL = L("EDDF_DEL", 121905, 50.033, 8.57);
const EDDF_GND = L("EDDF_N_GND", 121800, 50.033, 8.57);
const EDDF_TWR = L("EDDF_TWR", 119900, 50.033, 8.57);
const EDDF_DEP = L("EDDF_N_DEP", 120155, 50.033, 8.57);
const EDGG_CTR = L("EDGG_KTG_CTR", 124725, 50.2, 8.3);
const EBBU_CTR = L("EBBU_W_CTR", 128205, 50.9, 4.4);
const EGLL_APP = L("EGLL_N_APP", 119725, 51.47, -0.46);
const EGLL_TWR = L("EGLL_N_TWR", 118505, 51.47, -0.46);
const ALLE = [EDDF_DEL, EDDF_GND, EDDF_TWR, EDDF_DEP, EDGG_CTR, EBBU_CTR, EGLL_APP, EGLL_TWR];
const FLUG = ["EDDF", "EGLL"];

const amGate: EigenePosition = { lat: 50.04, lon: 8.56, hoehe_ft: 360, agl_ft: 0, gs_kt: 0, vs_fpm: 0, am_boden: true };
const steigend: EigenePosition = { lat: 50.1, lon: 8.3, hoehe_ft: 6000, agl_ft: 5600, gs_kt: 220, vs_fpm: 2500, am_boden: false };
const reise: EigenePosition = { lat: 50.6, lon: 5.0, hoehe_ft: 36000, agl_ft: 35500, gs_kt: 460, vs_fpm: 0, am_boden: false };
const sinkendVorLondon: EigenePosition = { lat: 51.3, lon: 0.5, hoehe_ft: 12000, agl_ft: 11800, gs_kt: 300, vs_fpm: -1800, am_boden: false };

describe("nächster Lotse (F2)", () => {
  it("am Gate ohne COM1-Lotsen: DEL ist der erste in der Kette", () => {
    expect(naechsterLotse(ALLE, amGate, FLUG, null, "EDDF", "EGLL").sicher).toBe("EDDF_DEL");
  });
  it("auf Ground abgestimmt: als nächstes Tower", () => {
    expect(naechsterLotse(ALLE, amGate, FLUG, 121800, "EDDF", "EGLL").sicher).toBe("EDDF_TWR");
  });
  it("nach dem Start auf Tower: Abflug-Radar", () => {
    expect(naechsterLotse(ALLE, steigend, FLUG, 119900, "EDDF", "EGLL").sicher).toBe("EDDF_N_DEP");
  });
  it("auf dem Radar: der nächstgelegene Center", () => {
    expect(naechsterLotse(ALLE, steigend, FLUG, 120155, "EDDF", "EGLL").sicher).toBe("EDGG_KTG_CTR");
  });
  it("im Reiseflug mit ETA, wenn der Center feststeht", () => {
    const n = naechsterLotse(ALLE, reise, FLUG, null, "EDDF", "EGLL");
    expect(n.sicher).toBe("EBBU_W_CTR");
    expect(n.etaMin).not.toBeNull();
  });
  it("im Sinkflug vor dem Ziel läuft die Kette abwärts: Ziel-Anflug vor Ziel-Tower", () => {
    expect(naechsterLotse(ALLE, sinkendVorLondon, FLUG, 128205, "EDDF", "EGLL").sicher).toBe("EGLL_N_APP");
    expect(naechsterLotse(ALLE, sinkendVorLondon, FLUG, 119725, "EDDF", "EGLL").sicher).toBe("EGLL_N_TWR");
  });
  it("X2 wie Handoff: ETA je Kandidat, auch bei zwei gleichrangigen Anflügen", () => {
    const zweiApp = [...ALLE, L("EGLL_S_APP", 134975, 51.2, -0.2)];
    const ueberFl150 = { ...sinkendVorLondon, hoehe_ft: 20_000, agl_ft: 19_800 };
    const n = naechsterLotse(zweiApp, ueberFl150, FLUG, 128205, "EDDF", "EGLL");
    expect(n.sicher).toBeNull();
    expect([...n.wahrscheinlich].sort()).toEqual(["EGLL_N_APP", "EGLL_S_APP"]);
    const e = n.etaJe ?? {};
    expect(Object.keys(e).sort()).toEqual(["EGLL_N_APP", "EGLL_S_APP"]);
    expect(e.EGLL_N_APP).toBeDefined();
    expect(e.EGLL_N_APP).not.toBe(e.EGLL_S_APP);
    expect(etaMarke(0.4)).toBe("ETA <1\u2032");
    expect(etaMarke(11.6)).toBe("ETA 12\u2032");
    expect(etaMarke(undefined)).toBeNull();
  });
  it("keine ETA im Steig- oder Sinkflug unter FL150", () => {
    expect(naechsterLotse(ALLE, sinkendVorLondon, FLUG, 128205, "EDDF", "EGLL").etaMin).toBeNull();
  });
  it("zwei Lotsen auf derselben Stufe: beide wahrscheinlich, keiner sicher", () => {
    const zweiGnd = [...ALLE, L("EDDF_S_GND", 121700, 50.03, 8.57)];
    const n = naechsterLotse(zweiGnd, amGate, FLUG, 121905, "EDDF", "EGLL");
    expect(n.sicher).toBeNull();
    expect(n.wahrscheinlich.sort()).toEqual(["EDDF_N_GND", "EDDF_S_GND"]);
  });
  it("ohne Position zählen nur die Flughäfen des Flugs", () => {
    expect(naechsterLotse(ALLE, null, FLUG, null, "EDDF", "EGLL").sicher).toBe("EDDF_DEL");
    expect(naechsterLotse([EBBU_CTR], null, FLUG, null, "EDDF", "EGLL").sicher).toBeNull();
  });
});

describe("Vorauswahl", () => {
  it("fremder Tower am Boden nur bis 5 NM, in der Luft unter 10.000 ft bis 20 NM", () => {
    const fremd = L("EDFE_TWR", 118600, 49.96, 8.64); // Egelsbach, ~5,6 NM
    expect(inFrage(fremd, amGate, FLUG, null)).toBe(false);
    expect(inFrage(fremd, { ...steigend, lat: 49.98, lon: 8.6 }, FLUG, null)).toBe(true);
    expect(inFrage(fremd, reise, FLUG, null)).toBe(false);
  });
  it("Center: nur der nächstgelegene im Umkreis von 300 NM", () => {
    expect(naechsterCenter(ALLE, reise)).toBe("EBBU_W_CTR");
    expect(naechsterCenter(ALLE, { ...reise, lat: 10, lon: 10 })).toBeNull();
  });
});

describe("contact me (F1)", () => {
  const jetzt = 1_000_000;
  const n = (von: string, text: string, alter: number, ausgehend = false) => ({ art: "privat" as const, von, text, ausgehend, zeit_ms: jetzt - alter });
  it("markiert den Absender mit der genannten Frequenz", () => {
    expect(contactMe([n("EDDF_TWR", "Please Contact me on 119.900", 1000)], jetzt, [121800, null])).toEqual([
      { callsign: "EDDF_TWR", khz: 119900, zeit_ms: jetzt - 1000, text: "Please Contact me on 119.900" },
    ]);
  });
  it("erledigt, sobald die Frequenz aktiv ist, oder nach 5 Minuten", () => {
    expect(contactMe([n("EDDF_TWR", "contact me 119.9", 1000)], jetzt, [119900, null])).toEqual([]);
    expect(contactMe([n("EDDF_TWR", "contact me", MARKE_MS + 1)], jetzt, [null, null])).toEqual([]);
    // Ohne Frequenz im Text: erledigt, sobald die bekannte Frequenz des Lotsen aktiv ist (F1).
    const lotsen = { EDDF_TWR: { frequenz_khz: 119900 } };
    expect(contactMe([n("EDDF_TWR", "contact me", 1000)], jetzt, [119900, null], lotsen)).toEqual([]);
    expect(contactMe([n("EDDF_TWR", "contact me", 1000)], jetzt, [121800, null], lotsen)).toHaveLength(1);
  });
  it("eigene, Funk- und andere Nachrichten zählen nicht", () => {
    expect(contactMe([n("EDDF_TWR", "contact me", 10, true), { ...n("X", "contact me", 10), art: "funk" }, n("Y", "hello", 10)], jetzt, [])).toEqual([]);
  });
  it("Frequenz im Text: nur Flugfunkband 118–136.xxx", () => {
    expect(frequenzAusText("on 121.5 please")).toBe(121500);
    expect(frequenzAusText("on 137.000")).toBeNull();
    expect(frequenzAusText("QNH 1013")).toBeNull();
  });
});

describe("SELCAL je Lotse (F3) und Gruppen", () => {
  it("SELCAL steht 5 Minuten beim rufenden Lotsen", () => {
    expect(selcalAktiv({ von: "EGGX_FSS", zeit_ms: 0 }, MARKE_MS)).toBe("EGGX_FSS");
    expect(selcalAktiv({ von: "EGGX_FSS", zeit_ms: 0 }, MARKE_MS + 1)).toBeNull();
    expect(selcalAktiv(null, 0)).toBeNull();
  });
  it("Gruppen: angeheftet, Abflug, Ziel, unterwegs", () => {
    expect(gruppeVon("EDDF_TWR", "EDDF", "EGLL", [])).toBe("hier");
    expect(gruppeVon("EGLL_N_APP", "EDDF", "EGLL", [])).toBe("ziel");
    expect(gruppeVon("EBBU_W_CTR", "EDDF", "EGLL", [])).toBe("route");
    expect(gruppeVon("EBBU_W_CTR", "EDDF", "EGLL", ["EBBU_W_CTR"])).toBe("fest");
  });
  it("Reihenfolge: COM1, COM2, Standby, contact me, SELCAL, nächster, Rest nach Kette", () => {
    const k = { com1: 119900, com2: 121800, standby: [118505], contact: new Set(["EGLL_N_APP"]), selcal: "EBBU_W_CTR", naechster: { sicher: "EDGG_KTG_CTR", wahrscheinlich: [], etaMin: null } };
    expect(sortieren(ALLE, k).map((l) => l.callsign)).toEqual([
      "EDDF_TWR", "EDDF_N_GND", "EGLL_N_TWR", "EGLL_N_APP", "EBBU_W_CTR", "EDGG_KTG_CTR", "EDDF_DEL", "EDDF_N_DEP",
    ]);
  });
});
