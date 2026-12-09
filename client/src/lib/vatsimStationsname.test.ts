// Stationsnamen in der Lotsenliste (Feldbefund 09.12.2026: unter „Entlang der
// Route“ stand nicht, wie die Station heißt). vPilot liefert nur Rufzeichen
// und Frequenz, der Name kommt aus VATSpy.dat.
import { describe, expect, it, vi } from "vitest";
import { loadVatSpy } from "./vatsimKarte";
import { stationAusInfo, stationsname } from "./vatsimLotsen";

const DAT = [
  "[Countries]",
  "Germany|ED|Radar",
  "Austria|LO|Radar",
  "Slovenia|LJ|",
  "Hungary|LH|Control",
  "United States|K|Center",
  "[Airports]",
  "EDDF|Frankfurt|50.033333|8.570556||EDGG|0",
  "LHBP|Budapest-Ferihegy|47.439328|19.261808||LHCC|0",
  "KSFO|San Francisco Intl|37.618972|-122.374889|SFO|KZOA|0",
  "[FIRs]",
  "EDGG|Langen||EDGG",
  "LHCC|Budapest||LHCC",
  "EPWW|Warszawa High|EPWW_ALH|EPWW",
  "EDGG-N|Langen Radar (North) - Langen|EDGG_N|EDGG-N",
  // Fälle aus Handoff VatSpyStationNamingTests.cs
  "EDMM-ZUG|Muenchen ACC (Zugspitze) - Muenchen|EDMM_ZUG|EDMM-ZUG",
  "LJLA|Ljubljana||LJLA",
  "LOVV|Wien||LOVV",
  "KZOA|Oakland||KZOA",
  "[UIRs]",
].join("\n");

describe("VatSpy-Namen", () => {
  it("liest Platznamen, FIR-Namen und das Länderwort", async () => {
    vi.stubGlobal("fetch", vi.fn(() => Promise.resolve(new Response(DAT))));
    const d = await loadVatSpy();
    vi.unstubAllGlobals();
    expect(d.platzNamen.get("EDDF")).toBe("Frankfurt");
    expect(d.platzNamen.get("SFO")).toBe("San Francisco Intl");
    expect(d.firNamen.get("EDGG")).toBe("Langen Radar");
    expect(d.firNamen.get("LHCC")).toBe("Budapest Control");
    expect(d.firNamen.get("KZOA")).toBe("Oakland Center");
    // Ohne Länderwort (EP fehlt in [Countries]) wie Handoff „Center“.
    expect(d.firNamen.get("EPWW_ALH")).toBe("Warszawa High Center");

    expect(stationsname("EDGG_CTR", d)).toBe("Langen Radar");
    expect(stationsname("EDGG_G_CTR", d)).toBe("Langen Radar");
    // Teilsektor wie Handoff: Ort hinter dem letzten „ - “ plus Länderwort.
    expect(d.firNamen.get("EDGG_N")).toBe("Langen Radar");
    expect(stationsname("EDGG_N_CTR", d)).toBe("Langen Radar");
    expect(stationsname("EPWW_ALH_CTR", d)).toBe("Warszawa High Center");
    // Die drei Fälle aus VatSpyStationNamingTests.cs.
    expect(stationsname("EDMM_ZUG_CTR", d)).toBe("Muenchen Radar");
    expect(stationsname("LJLA_CTR", d)).toBe("Ljubljana Center");
    expect(stationsname("LOVV_CTR", d)).toBe("Wien Radar");
    expect(stationsname("LHCC_CTR", d)).toBe("Budapest Control");
    expect(stationsname("EDDF_TWR", d)).toBe("Frankfurt Tower");
    expect(stationsname("EDDF_N_APP", d)).toBe("Frankfurt Approach");
    expect(stationsname("EDDF_DEL", d)).toBe("Frankfurt Delivery");
    expect(stationsname("SFO_GND", d)).toBe("San Francisco Intl Ground");
    // Sammel-Anflug ohne Platz: Center-Name; Unbekanntes: null.
    expect(stationsname("EDGG_APP", d)).toBe("Langen Radar");
    expect(stationsname("XXXX_TWR", d)).toBeNull();
    expect(stationsname("EDDF_OBS", d)).toBeNull();
    expect(stationsname("EDDF", d)).toBeNull();
    expect(stationsname("EDDF_TWR", null)).toBeNull();
  });
});

// Fälle aus dem Handoff-Plugin (VatAtisStationNameExtractor.cs, Live-Scan des Feeds).
describe("stationAusInfo", () => {
  it.each([
    [["Praha Radar"], "Praha Radar"],
    [["Langen Radar - CPDLC [EDGS]"], "Langen Radar"],
    [["Ruzyne Ground | PDC available [LKPR]"], "Ruzyne Ground"],
    [["Zagreb Radar / CDDLC - LDZO"], "Zagreb Radar"],
    [["Wien Radar CPDLC/DCL LOWA"], "Wien Radar"],
    [["Wien Tower DCL LOWW"], "Wien Tower"],
    [["Krasnoyarsk-Control"], "Krasnoyarsk-Control"],
    [['"Muscat Control" - CPDLC [MUSN] - Solo'], "Muscat Control"],
    [["Callsign HAMBURG TOWER - PDC/DCL Logon EDDH"], "Hamburg Tower"],
    [["LUEBECK TOWER"], "Luebeck Tower"],
    [["Seoul Departure/Approach"], "Seoul Departure/Approach"],
  ])("%j → %s", (zeilen, name) => {
    expect(stationAusInfo(zeilen)).toBe(name);
  });
  it.each([
    [undefined], [[]], [[""]],
    [['its "Lindbergh Tower" NOT "san diego tower"']],
    [["Events, Discord, Feed back and more! at"]],
    [["Welcome to my session"]],
  ])("kein Name: %j", (zeilen) => {
    expect(stationAusInfo(zeilen as string[] | undefined)).toBeNull();
  });
});
