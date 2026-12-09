import { describe, expect, it } from "vitest";
import type { VatsimPilot } from "./vatsimKarte";
import { entfernungNm, flugplanBefunde, verbindungsBeginn, verkehrInDerNaehe } from "./vatsimNetz";

const pilot = (callsign: string, lat: number, lon: number, fp: VatsimPilot["flight_plan"] = null, gs = 0): VatsimPilot => ({
  callsign, latitude: lat, longitude: lon, altitude: 3000, groundspeed: gs, heading: 0, flight_plan: fp,
});
const EDDF: [number, number] = [8.5706, 50.0333];
const flughaefen = new Map([["EDDF", EDDF]]);

describe("Verbindungsbeginn (Online-Zeit)", () => {
  const ich = { callsign: "DLH4AB", latitude: 0, longitude: 0, altitude: 0, groundspeed: 0, heading: 0, flight_plan: null, logon_ms: 1_000 } as VatsimPilot;
  it("nach Neustart von AeroACARS (Beginn geschätzt) zählt die Anmeldezeit im Feed", () => {
    expect(verbindungsBeginn({ callsign: "DLH4AB", observer: false, seit_ms: 50_000, seit_geschaetzt: true }, ich)).toBe(1_000);
  });
  it("nach echtem Verbinden nie der alte Feed-Eintrag", () => {
    expect(verbindungsBeginn({ callsign: "DLH4AB", observer: false, seit_ms: 50_000, seit_geschaetzt: false }, ich)).toBe(50_000);
  });
  it("ohne Feed-Eintrag, anderes Rufzeichen oder Shared Cockpit: Backend-Wert", () => {
    expect(verbindungsBeginn({ callsign: "DLH4AB", observer: false, seit_ms: 50_000, seit_geschaetzt: true }, undefined)).toBe(50_000);
    expect(verbindungsBeginn({ callsign: "DLH9", observer: false, seit_ms: 50_000, seit_geschaetzt: true }, ich)).toBe(50_000);
    expect(verbindungsBeginn({ callsign: "DLH4ABA", observer: true, seit_ms: 50_000, seit_geschaetzt: true }, { ...ich, callsign: "DLH4ABA" })).toBe(50_000);
  });
});

describe("Entfernung", () => {
  it("ein Breitengrad sind 60 NM", () => {
    expect(entfernungNm(50, 8, 51, 8)).toBeCloseTo(60.04, 1);
    expect(entfernungNm(50, 8, 50, 8)).toBe(0);
  });
});

describe("Verkehr in der Nähe", () => {
  const ich = pilot("DLH4AB", 50, 8);
  it("nächste zuerst, ohne mich, nur im Umkreis", () => {
    const v = verkehrInDerNaehe([ich, pilot("FAR", 51, 8), pilot("NAH", 50.1, 8, { aircraft_short: "A320" }), pilot("MITTE", 50.3, 8)], "DLH4AB");
    expect(v.map((x) => x.callsign)).toEqual(["NAH", "MITTE"]);
    expect(v[0].typ).toBe("A320");
    expect(v[0].nm).toBeCloseTo(6, 0);
  });
  it("ohne eigenen Eintrag im Feed nichts", () => {
    expect(verkehrInDerNaehe([pilot("NAH", 50.1, 8)], "DLH4AB")).toEqual([]);
  });
});

describe("Flugplan-Abgleich", () => {
  const gebucht = { abflug: "EDDF", ziel: "LOWW", typ: "A320" };
  it("noch nicht im Feed: kein Befund", () => {
    expect(flugplanBefunde(undefined, gebucht, flughaefen)).toEqual([]);
  });
  it("kein Flugplan", () => {
    expect(flugplanBefunde(pilot("X", 50.0333, 8.5706), gebucht, flughaefen)).toEqual([{ code: "kein_flugplan" }]);
  });
  it("passt alles: kein Befund", () => {
    const ich = pilot("X", 50.0333, 8.5706, { departure: "EDDF", arrival: "LOWW", aircraft_short: "A320" });
    expect(flugplanBefunde(ich, gebucht, flughaefen)).toEqual([]);
  });
  it("Abweichungen bei Abflug, Ziel, Typ und Standort", () => {
    const ich = pilot("X", 50.5, 8.5706, { departure: "eddf", arrival: "LOWS", aircraft_short: "B738" });
    expect(flugplanBefunde(ich, gebucht, flughaefen)).toEqual([
      { code: "ziel", vatsim: "LOWS", gebucht: "LOWW" },
      { code: "typ", vatsim: "B738", gebucht: "A320" },
      { code: "standort", abflug: "EDDF", nm: 28 },
    ]);
  });
  it("in der Luft zählt der Standort nicht; ohne Buchung kein Vergleich", () => {
    const ich = pilot("X", 50.5, 8.5706, { departure: "EDDF", arrival: "LOWS" }, 250);
    expect(flugplanBefunde(ich, { abflug: null, ziel: null, typ: null }, flughaefen)).toEqual([]);
  });
  it("Standort aus dem Simulator, nur vor dem Abheben (Takeoff-Latch)", () => {
    const ich = { ...pilot("DLH4TK", 51.47, -0.46), flight_plan: { departure: "EDDF", arrival: "EGLL", aircraft_short: "A20N" } } as unknown as Parameters<typeof flugplanBefunde>[0];
    const gelandet = { lat: 51.47, lon: -0.46, gs_kt: 0, abgehoben: true };
    expect(flugplanBefunde(ich, { abflug: "EDDF", ziel: "EGLL", typ: "A20N" }, flughaefen, gelandet)).toEqual([]);
    const amGate = { lat: 50.04, lon: 8.56, gs_kt: 0, abgehoben: false };
    expect(flugplanBefunde(ich, { abflug: "EDDF", ziel: "EGLL", typ: "A20N" }, flughaefen, amGate)).toEqual([]);
    const falscherPlatz = { lat: 49.5, lon: 8.5, gs_kt: 0, abgehoben: false };
    expect(flugplanBefunde(ich, { abflug: "EDDF", ziel: "EGLL", typ: "A20N" }, flughaefen, falscherPlatz)[0]?.code).toBe("standort");
  });
});
