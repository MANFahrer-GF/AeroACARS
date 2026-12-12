// Gekoppelte Frequenzen (Thomas 12.12.2026). Grundlage sind echte Daten aus
// VATSIMs `transceivers-data.json` vom 12.12.2026 13:10 UTC (Auszug, Hz und
// Senderpositionen unverändert, doppelte Sender je Ort weggelassen).
import { afterEach, describe, expect, it, vi } from "vitest";
import { _senderCacheLeeren, khzAusHz, ladeSender, mitKopplung, reichweiteNm, senderAusRoh, weitereFrequenzen, zustaendigAuf } from "./vatsimKopplung";
import { aufFrequenz, contactMe, naechsterLotse, rang, type EigenePosition, type LotseRoh } from "./vatsimLotsen";

const t = (hz: number, lat: number, lon: number, agl: number) => ({ id: 0, frequency: hz, latDeg: lat, lonDeg: lon, heightMslM: 0, heightAglM: agl, rco: false });
const FRA = [50.0232, 8.5377] as const;
const ROH = [
  { callsign: "EDDF_N_APP", transceivers: [t(120805000, ...FRA, 30), t(125355000, ...FRA, 30), t(120155000, ...FRA, 30), t(136130000, ...FRA, 30)] },
  { callsign: "EDDF_C1_TWR", transceivers: [t(118780000, ...FRA, 30), t(119905000, ...FRA, 30), t(124855000, ...FRA, 30), t(136500000, ...FRA, 30)] },
  { callsign: "EDDK_GND", transceivers: [t(121730000, 50.8691, 7.1343, 5)] },
  { callsign: "EDDM_2_GND", transceivers: [t(121710000, 48.3526, 11.7859, 30), t(121730000, 48.3526, 11.7859, 30), t(121780000, 48.3526, 11.7859, 30), t(121930000, 48.3526, 11.7859, 30)] },
  { callsign: "EDDC_TWR", transceivers: [t(121500015, 51.1675, 13.8136, 60), t(122930000, 51.1675, 13.8136, 60)] },
  { callsign: "EDDC_GND", transceivers: [t(121500015, 51.1675, 13.8136, 60), t(121755000, 51.1675, 13.8136, 60), t(121980000, 51.1675, 13.8136, 60), t(122930000, 51.1675, 13.8136, 60)] },
  { callsign: "EDDW_TWR", transceivers: [t(120330000, 53.0506, 8.7886, 50), t(121755000, 53.0506, 8.7886, 50)] },
  { callsign: "EGLL_N_APP", transceivers: [t(119730000, 51.5419, -0.4533, 80), t(119730000, 51.2492, -0.2884, 95)] },
  { callsign: "EGLL_S_TWR", transceivers: [t(118505000, 51.4696, -0.4536, 30), t(119730000, 51.5419, -0.4533, 80)] },
  { callsign: "EDDF_D_ATIS", transceivers: [t(118730000, ...FRA, 30)] },
  // Pilot mit verrauschter Frequenz: steht im Verzeichnis, ist aber kein Lotse.
  { callsign: "DLH123", transceivers: [t(122800012, 50.1, 8.6, 1000)] },
];
const S = senderAusRoh(ROH);
const L = (callsign: string, mhz: number, lat = 0, lon = 0): LotseRoh => ({ callsign, frequenz_khz: Math.round(mhz * 1000), lat, lon });
const LOTSEN: LotseRoh[] = [
  L("EDDF_N_APP", 120.805), L("EDDF_C1_TWR", 118.78), L("EDDK_GND", 121.73), L("EDDM_2_GND", 121.71),
  L("EDDC_TWR", 122.93), L("EDDC_GND", 121.98), L("EDDW_TWR", 120.33), L("EGLL_N_APP", 119.73), L("EGLL_S_TWR", 118.505), L("EDDF_D_ATIS", 118.73),
];
const pos = (lat: number, lon: number, agl_ft = 0): EigenePosition => ({ lat, lon, hoehe_ft: agl_ft, agl_ft, gs_kt: 0, vs_fpm: 0, am_boden: agl_ft < 50 });
const AM_EDDF = pos(50.0379, 8.5622);
const AM_EDDK = pos(50.8659, 7.1427);
const AM_EDDM = pos(48.3538, 11.7861);
const AM_EDDC = pos(51.1328, 13.7672);
const AM_EDDW = pos(53.0475, 8.7867);
const je = (p: EigenePosition | null) => new Map(mitKopplung(LOTSEN, S, p).map((l) => [l.callsign, l]));

describe("Senderverzeichnis lesen", () => {
  it("rundet auf das 5-kHz-Raster der Kanalnamen und verwirft Werte daneben", () => {
    expect(khzAusHz(121500015)).toBe(121500);
    expect(khzAusHz(122800012)).toBe(122800);
    expect(khzAusHz(125355000)).toBe(125355);
    // 8,33-kHz-Istfrequenz statt Kanalname: nicht raten (gemessen 12.12.: kommt bei Lotsen nicht vor).
    expect(khzAusHz(132358333)).toBeNull();
    expect(senderAusRoh(null).size).toBe(0);
    expect(senderAusRoh([{ callsign: "X", transceivers: [{ frequency: "1" }] }]).size).toBe(0);
  });

  it("weitere Frequenzen: ohne Hauptfrequenz, Guard 121.500, Advisory, ATIS; sortiert und ohne Dubletten", () => {
    const k = je(null);
    expect(k.get("EDDF_N_APP")!.weitere).toEqual([120155, 125355, 136130]);
    expect(k.get("EDDF_C1_TWR")!.weitere).toEqual([119905, 124855, 136500]);
    expect(k.get("EDDC_TWR")!.weitere).toEqual([]);
    expect(k.get("EDDC_GND")!.weitere).toEqual([121755, 122930]);
    expect(k.get("EDDF_D_ATIS")!.weitere).toEqual([]);
    expect(weitereFrequenzen(L("EDDK_GND", 121.73), null)).toEqual([]);
  });

  it("Reichweite: Sichtlinie mit 20-NM-Untergrenze", () => {
    expect(reichweiteNm(5, 0)).toBe(20);
    expect(reichweiteNm(30, 35000)).toBeGreaterThan(230);
  });
});

describe("Erkennen: wer ist auf der gerasteten Frequenz", () => {
  it("Frankfurt: 119.905 (Turm Bahn 25L) und 120.155 (Abflug) gehören zu den koppelnden Lotsen", () => {
    const k = je(AM_EDDF);
    expect(aufFrequenz(k.get("EDDF_C1_TWR")!, 119905)).toBe(true);
    expect(aufFrequenz(k.get("EDDF_N_APP")!, 120155)).toBe(true);
    expect(aufFrequenz(k.get("EDDF_N_APP")!, 119905)).toBe(false);
    // Hauptfrequenz bleibt.
    expect(aufFrequenz(k.get("EDDF_C1_TWR")!, 118780)).toBe(true);
  });

  it("121.730 in Köln ist EDDK_GND, in München EDDM_2_GND (gleiche Frequenz, Funkreichweite entscheidet)", () => {
    const koeln = je(AM_EDDK);
    expect(aufFrequenz(koeln.get("EDDK_GND")!, 121730)).toBe(true);
    expect(aufFrequenz(koeln.get("EDDM_2_GND")!, 121730)).toBe(false);
    const muenchen = je(AM_EDDM);
    expect(aufFrequenz(muenchen.get("EDDM_2_GND")!, 121730)).toBe(true);
    // Bisher stand in München fälschlich EDDK_GND auf COM1 (nur Hauptfrequenz verglichen).
    expect(aufFrequenz(muenchen.get("EDDK_GND")!, 121730)).toBe(false);
  });

  it("121.755 in Dresden ist EDDC_GND, in Bremen EDDW_TWR", () => {
    expect(zustaendigAuf(121755, LOTSEN, S, AM_EDDC)).toBe("EDDC_GND");
    expect(zustaendigAuf(121755, LOTSEN, S, AM_EDDW)).toBe("EDDW_TWR");
  });

  it("Hauptfrequenz geht vor: 122.930 in Dresden ist EDDC_TWR, nicht der mithörende EDDC_GND", () => {
    const k = je(AM_EDDC);
    expect(aufFrequenz(k.get("EDDC_TWR")!, 122930)).toBe(true);
    expect(aufFrequenz(k.get("EDDC_GND")!, 122930)).toBe(false);
    // London: 119.730 senden beide vom selben Mast — der Anflug (Hauptfrequenz) zählt.
    expect(zustaendigAuf(119730, LOTSEN, S, pos(51.47, -0.45))).toBe("EGLL_N_APP");
  });

  it("außer Reichweite und ohne Konkurrenz: Hauptfrequenz zählt wie bisher, gekoppelte nicht", () => {
    const k = je(AM_EDDM);
    expect(aufFrequenz(k.get("EDDF_C1_TWR")!, 118780)).toBe(true);
    expect(aufFrequenz(k.get("EDDF_C1_TWR")!, 119905)).toBe(false);
  });

  it("in Reiseflughöhe reicht die Sichtlinie weit: 120.155 über Würzburg ist EDDF_N_APP", () => {
    expect(zustaendigAuf(120155, LOTSEN, S, pos(49.8, 9.9, 35000))).toBe("EDDF_N_APP");
  });

  it("ohne eigene Position: gekoppelt zählt nur, wenn genau ein Lotse die Frequenz hat", () => {
    const k = je(null);
    expect(aufFrequenz(k.get("EDDF_C1_TWR")!, 119905)).toBe(true);
    expect(aufFrequenz(k.get("EDDM_2_GND")!, 121730)).toBe(false);
    expect(aufFrequenz(k.get("EDDK_GND")!, 121730)).toBe(true);
  });

  it("Teilausfall: fehlen die Sender von EDDK_GND, bekommt EDDM_2_GND 121.730 nicht dazu (nicht zwei Lotsen „auf COM“)", () => {
    const ohneEddk = senderAusRoh(ROH.filter((e) => e.callsign !== "EDDK_GND"));
    const k = new Map(mitKopplung(LOTSEN, ohneEddk, AM_EDDM).map((l) => [l.callsign, l]));
    expect(aufFrequenz(k.get("EDDK_GND")!, 121730)).toBe(true);
    expect(aufFrequenz(k.get("EDDM_2_GND")!, 121730)).toBe(false);
    // Anzeige bleibt: die Frequenz steht weiter unter EDDM_2_GND.
    expect(k.get("EDDM_2_GND")!.weitere).toContain(121730);
    // Die übrigen gekoppelten Münchner Frequenzen zählen weiter.
    expect(aufFrequenz(k.get("EDDM_2_GND")!, 121780)).toBe(true);
  });

  it("ohne Verzeichnis (Abruf gescheitert) bleibt alles wie bisher", () => {
    const k = new Map(mitKopplung(LOTSEN, null, AM_EDDM).map((l) => [l.callsign, l]));
    expect(k.get("EDDK_GND")!.hoert).toEqual([121730]);
    expect(k.get("EDDF_C1_TWR")!.weitere).toEqual([]);
    expect(aufFrequenz(L("EDDK_GND", 121.73), 121730)).toBe(true);
  });
});

describe("Folgen in der Lotsenliste", () => {
  const k = mitKopplung(LOTSEN, S, AM_EDDF);
  const leer = { sicher: null, wahrscheinlich: [], etaMin: null };
  it("Rang: COM1 auf gekoppelter Frequenz steht oben wie auf der Hauptfrequenz", () => {
    const twr = k.find((l) => l.callsign === "EDDF_C1_TWR")!;
    expect(rang(twr, { com1: 119905, com2: null, standby: [], contact: new Set(), selcal: null, naechster: leer })).toBe(0);
    expect(rang(twr, { com1: null, com2: null, standby: [124855], contact: new Set(), selcal: null, naechster: leer })).toBe(2);
    expect(rang(L("EDDF_C1_TWR", 118.78), { com1: 119905, com2: null, standby: [], contact: new Set(), selcal: null, naechster: leer })).toBe(6);
  });

  it("contact me gilt als beantwortet, wenn eine gekoppelte Frequenz gerastet ist", () => {
    const n = [{ art: "privat" as const, von: "EDDF_N_APP", text: "contact me", ausgehend: false, zeit_ms: 1000 }];
    const rec = Object.fromEntries(k.map((l) => [l.callsign, l]));
    expect(contactMe(n, 2000, [120155, null], rec)).toEqual([]);
    expect(contactMe(n, 2000, [120155, null], { EDDF_N_APP: L("EDDF_N_APP", 120.805) })).toHaveLength(1);
  });

  it("nächster Lotse: auf 119.905 (Turm, gekoppelt) ist der Anflug der nächste", () => {
    const rollen = [k.find((l) => l.callsign === "EDDF_C1_TWR")!, k.find((l) => l.callsign === "EDDF_N_APP")!].map((l) => ({ ...l, lat: FRA[0], lon: FRA[1] }));
    const n = naechsterLotse(rollen, AM_EDDF, ["EDDF"], 119905, "EDDF", "EDDM");
    expect(n.sicher).toBe("EDDF_N_APP");
  });
});

describe("Abruf", () => {
  afterEach(() => {
    _senderCacheLeeren();
    vi.unstubAllGlobals();
  });
  it("teilt einen laufenden Abruf und hält 15 s vor", async () => {
    const f = vi.fn(async () => new Response(JSON.stringify(ROH)));
    vi.stubGlobal("fetch", f);
    const [a, b] = await Promise.all([ladeSender(), ladeSender()]);
    await ladeSender();
    expect(f).toHaveBeenCalledTimes(1);
    expect(a).toBe(b);
    expect(a.get("EDDF_N_APP")).toHaveLength(4);
  });
  it("HTTP-Fehler wirft (Aufrufer behält dann den alten Stand)", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => new Response("x", { status: 503 })));
    await expect(ladeSender()).rejects.toThrow("503");
  });
});
