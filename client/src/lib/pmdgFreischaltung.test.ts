import { describe, expect, it } from "vitest";
import type { FlightPhase, PmdgStatus } from "../types";
import { hinweisWaehlen, lageAnzeige, type PmdgFreischaltung, type PmdgVariante } from "./pmdgFreischaltung";

const v = (x: Partial<PmdgVariante> = {}): PmdgVariante => ({
  id: "MSFS 2024 (Steam)|738", paket: "738", name: "737-800", auch: "BBJ2, BCF, BDSF", familie: "ng3",
  simulator: "MSFS 2024 (Steam)", lage: "aus", schreibungen: 0, eingetragen_am: null, daten_gesehen: false, fehler: false, ...x,
});
const status: PmdgStatus = { variant: "ng3", paket: "738", subscribed: true, ever_received: false, stale_secs: null, looks_like_sdk_disabled: true };
const waehle = (
  zustimmung: boolean | null,
  varianten: PmdgVariante[],
  x: Partial<Parameters<typeof hinweisWaehlen>[0]> = {},
) => {
  const stand: PmdgFreischaltung = { unterstuetzt: true, zustimmung, varianten };
  return hinweisWaehlen({ stand, status, datenFehlen: true, liefOhne: null, phase: null, spaeter: false, gesehen: [], ...x });
};

describe("hinweisWaehlen", () => {
  it("fragt nur ohne Antwort, ohne „Später“ und solange Daten fehlen", () => {
    expect(waehle(null, [v()])).toEqual({ art: "fragen", name: "737-800" });
    expect(waehle(null, [v()], { spaeter: true })).toBeNull();
    expect(waehle(false, [v()])).toBeNull();
    expect(waehle(null, [v()], { datenFehlen: false })).toBeNull();
    expect(waehle(null, [], { stand: null })).toBeNull();
  });

  it("schweigt vom Startlauf bis zur Parkposition", () => {
    const ruhe: FlightPhase[] = ["takeoff_roll", "takeoff", "climb", "cruise", "holding", "descent", "approach", "final", "landing", "taxi_in"];
    for (const phase of ruhe) expect(waehle(null, [v()], { phase }), phase).toBeNull();
    for (const phase of ["preflight", "boarding", "pushback", "taxi_out", "blocks_on", "arrived"] as FlightPhase[])
      expect(waehle(null, [v()], { phase })?.art, phase).toBe("fragen");
  });

  it("erinnert nach dem Flug, auch nach „Später“", () => {
    expect(waehle(null, [v()], { liefOhne: "737-800", spaeter: true, phase: "blocks_on" })?.art).toBe("nach_flug");
    expect(waehle(null, [v()], { liefOhne: "737-800", datenFehlen: false })?.art).toBe("nach_flug");
    expect(waehle(false, [v()], { liefOhne: "737-800" })).toBeNull();
  });

  it("zugestimmt: vorgemerkt, von Hand oder Neustart", () => {
    expect(waehle(true, [v()])?.art).toBe("nach_msfs");
    expect(waehle(true, [v({ lage: "nie_geladen" })])?.art).toBe("nach_msfs");
    expect(waehle(true, [v()], { gesehen: ["nach_msfs:738"] })).toBeNull();
    expect(waehle(true, [v({ fehler: true })])?.art).toBe("von_hand");
    expect(waehle(true, [])).toMatchObject({ art: "von_hand", name: "737" });
    expect(waehle(null, [v({ lage: "an" })])?.art).toBe("neustart");
  });

  it("eine andere Variante der Familie beantwortet nichts", () => {
    const andere = v({ id: "a|739", paket: "739", name: "737-900", lage: "an" });
    expect(waehle(null, [andere, v()])).toEqual({ art: "fragen", name: "737-800" });
  });

  it("meldet Einträge einmal und einen neuen wieder", () => {
    const a = v({ lage: "an", schreibungen: 1, eingetragen_am: 5 });
    const b = v({ id: "MSFS 2024 (Steam)|77w", paket: "77w", name: "777-300ER", lage: "an", schreibungen: 1, eingetragen_am: 6 });
    const h = waehle(true, [a, b], { datenFehlen: false });
    expect(h).toMatchObject({ art: "eingetragen", name: "737-800, 777-300ER" });
    const gesehen = (h as { merkmal: string }).merkmal.split("\n");
    expect(waehle(true, [a, b], { datenFehlen: false, gesehen })).toBeNull();
    expect(waehle(true, [{ ...a, eingetragen_am: 9 }, b], { datenFehlen: false, gesehen })).toMatchObject({ name: "737-800" });
    expect(waehle(true, [{ ...a, daten_gesehen: true }], { datenFehlen: false })).toBeNull();
    expect(waehle(true, [{ ...a, schreibungen: 2 }, b], { datenFehlen: false })?.art).toBe("verworfen");
  });
});

describe("lageAnzeige", () => {
  it("unterscheidet vor und nach der Zustimmung", () => {
    const s = (x: Partial<PmdgVariante>, an: boolean) => lageAnzeige(v(x), an).schluessel;
    expect(s({}, false)).toBe("aus");
    expect(s({ lage: "nie_geladen" }, false)).toBe("erst_laden");
    expect(s({ lage: "nie_geladen" }, true)).toBe("vorgemerkt");
    expect(s({}, true)).toBe("nach_msfs");
    expect(s({ fehler: true }, true)).toBe("fehler");
    expect(s({ lage: "an" }, true)).toBe("an");
    expect(s({ lage: "an", schreibungen: 1, eingetragen_am: 1 }, true)).toBe("naechster_start");
    expect(s({ lage: "an", schreibungen: 2, eingetragen_am: 1 }, true)).toBe("verworfen");
    expect(s({ lage: "an", schreibungen: 2, eingetragen_am: 1, daten_gesehen: true }, true)).toBe("an");
    expect(s({ lage: "unlesbar" }, true)).toBe("unlesbar");
  });
});
