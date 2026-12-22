// VATSIM-Seite und Pilot Ears (vPilot-Brücke): Hilfsfunktionen, Startzustände,
// Verbinden als Pilot/Shared Cockpit/Observer, Funkleiste, Lotsenliste,
// Prüfzeile, Pilot-Ears-Seite und Einstellungen.
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from "vitest";
const ipc = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn(() => Promise.resolve(() => undefined)), openExternal: vi.fn() }));
vi.mock("../lib/ipc", () => ({
  isTauri: true, invoke: ipc.invoke, listen: ipc.listen, openExternal: ipc.openExternal, formatIpcError: (e: unknown) => String(e),
}));
const netz = vi.hoisted(() => ({
  daten: {
    pilots: [
      { callsign: "DLH4AB", latitude: 50.0333, longitude: 8.5706, altitude: 0, groundspeed: 0, heading: 0,
        flight_plan: { departure: "EDDF", arrival: "LOWW", aircraft_short: "A320" } },
      { callsign: "BAW12", latitude: 50.1, longitude: 8.6, altitude: 5000, groundspeed: 200, heading: 0, flight_plan: { aircraft_short: "A388" } },
    ],
    controllers: [{ callsign: "EDDF_TWR", frequency: "119.900", facility: 4, rating: 5, latitude: null, longitude: null, name: "Max Muster" }],
    atis: [],
    prefiles: [],
  },
}));
vi.mock("../lib/vatsimKarte", async (orig) => ({
  ...(await orig<typeof import("../lib/vatsimKarte")>()),
  // Wie der echte Abruf: jedes Mal ein neues Objekt (sonst überspringt React das Neuzeichnen).
  fetchVatsimData: () => Promise.resolve({ ...netz.daten, pilots: netz.daten.pilots.map((p) => ({ ...p, flight_plan: p.flight_plan && { ...p.flight_plan } })) }),
  loadVatSpy: () => Promise.resolve({
    airports: new Map([["EDDF", [8.5706, 50.0333]]]), prefixToBoundary: new Map(),
    platzNamen: new Map([["EDDF", "Frankfurt"]]), firNamen: new Map([["EDGG", "Langen Radar"]]),
  }),
  // Ohne Umrisse: Rückfall „nächster Center im Umkreis“, keine ETA (eigene Tests in vatsimFir.test.ts).
  loadBoundaries: () => Promise.resolve(new Map()),
}));
// Senderverzeichnis (gekoppelte Frequenzen): kein Netzabruf im Test; Standard leer.
const sender = vi.hoisted(() => ({ roh: [] as unknown[] }));
vi.mock("../lib/vatsimKopplung", async (orig) => {
  const echt = await orig<typeof import("../lib/vatsimKopplung")>();
  return { ...echt, ladeSender: () => Promise.resolve(echt.senderAusRoh(sender.roh)) };
});
import {
  VatsimPanel, anMichGerichtet, eingriffUebernommen, frequenzAusEingabe, frequenzGueltig, frequenzText,
  squawkAusEingabe, type VatsimFunk, type VatsimStatus,
  zielErreicht,
} from "./VatsimPanel";
import { lesestandVereint } from "./vatsim/Nachrichten";
import { ADVISORY_KHZ, CTAF_URL, OhneLotsen, ctafVergessen } from "./vatsim/OhneLotsen";
import { GRUENSCHWAECHE, ROTSCHWAECHE, farbVariablen, ANZEIGE_STANDARD, anzeigeAus, themaLoeschen, themaSpeichern, THEMEN_MAX } from "../lib/vatsimEinstellungen";
import { Sidebar, erlaubterReiter } from "./Sidebar";
import { vatsimVerfuegbar } from "../lib/vatsimVerfuegbar";
import { cidAbweichend, eigenerPilot, nurHoeren, sharedMit, verkehrInDerNaehe } from "../lib/vatsimNetz";
import { entwurfVergessen, rufzeichenOk } from "./vatsim/VerbindenMaske";
import { chatHoechstHoehe, reiterZuruecksetzen } from "./vatsim/Nachrichten";
import {
  PilotEarsSeite, driftText, pttTastenText, pilotEarsStufe, pilotEarsVeraltet, pilotEarsZustand, profilAnhaengen, programmName, schwelleDb, schwelleLinear, type PilotEarsStatus,
} from "./PilotEarsSeite";
import { glattePfad, laufende } from "./vatsim/PegelVerlauf";
import { ANLEITUNG_ZUSATZPROGRAMME, VatsimEinstellungen } from "./vatsim/VatsimEinstellungen";
import { MENUE_KEY, menueLesen } from "../lib/menueProgramme";

// Zuerst aushängen, dann zurücksetzen: Vitest führt afterEach-Hooks rückwärts
// aus, das automatische cleanup() von Testing Library lief also erst NACH dem
// Zurücksetzen. Stand der Effekt der Maske beim Aushängen noch aus (CI-Last),
// schrieb er den Entwurf danach wieder in den Modulspeicher, und der nächste
// Test übernahm ihn (PR #246, „Ein anderer Flug verwirft den Entwurf“).
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});
beforeEach(() => {
  localStorage.clear();
  entwurfVergessen();
  reiterZuruecksetzen();
});

describe("Hilfsfunktionen", () => {
  it("Frequenz aus kHz, ungültig als Strich", () => {
    expect(frequenzText(123725)).toBe("123.725");
    expect(frequenzText(121500)).toBe("121.500");
    expect(frequenzText(0)).toBe("—");
    expect(frequenzText(Number.NaN)).toBe("—");
  });
  it("an mich gerichtet nur als eigenes Wort", () => {
    expect(anMichGerichtet("DLH4AB, contact Langen 124.725", "DLH4AB")).toBe(true);
    expect(anMichGerichtet("DLH4ABC descend", "DLH4AB")).toBe(false);
    expect(anMichGerichtet("DLH4AB", null)).toBe(false);
  });
  it("Frequenz-Raster, Tastenfeld-Eingabe und Squawk wie im Kern", () => {
    expect(frequenzGueltig(123725)).toBe(true);
    expect(frequenzGueltig(123720)).toBe(false);
    expect(frequenzAusEingabe("23725")).toBe(123725);
    expect(frequenzAusEingabe("12172")).toBe(121725);
    expect(frequenzAusEingabe("199")).toBe(119900);
    expect(frequenzAusEingabe("123720")).toBeNull();
    expect(squawkAusEingabe("7000")).toBe(7000);
    expect(squawkAusEingabe("7800")).toBeNull();
  });
  it("Übernahme je Eingriff erkennen", () => {
    expect(eingriffUebernommen({ art: "standby", com: 1, khz: 118000 }, funkLeer)).toBe(true);
    expect(eingriffUebernommen({ art: "aktiv", com: 2, khz: 121500 }, funkLeer)).toBe(false);
    expect(eingriffUebernommen({ art: "squawk", code: 2000 }, funkLeer)).toBe(true);
  });
  it("Rufzeichen je Verbindungsart (C3: Observer auf _OBS)", () => {
    expect(rufzeichenOk("observer", "TK_OBS")).toBe(true);
    expect(rufzeichenOk("observer", "DLH4AB")).toBe(false);
    expect(rufzeichenOk("pilot", "DLH4AB")).toBe(true);
    expect(rufzeichenOk("pilot", "X")).toBe(false);
    expect(rufzeichenOk("shared", "DLH4ABA")).toBe(true);
  });
  it("Observer hört nur, Shared Cockpit (Observer-Verbindung ohne _OBS) darf funken", () => {
    const n = (callsign: string, observer: boolean) => ({ cid: "1", callsign, type_code: "", selcal: "", observer });
    expect(nurHoeren(n("TK_OBS", true))).toBe(true);
    expect(nurHoeren(n("DLH4ABA", true))).toBe(false);
    expect(nurHoeren(n("DLH4AB", false))).toBe(false);
    expect(sharedMit(n("DLH4ABA", true))).toBe("DLH4AB");
    expect(sharedMit(n("TK_OBS", true))).toBeNull();
    expect(sharedMit(n("DLH4AB", false))).toBeNull();
  });
  it("eigener Feed-Eintrag über CID, Shared Cockpit über den Kapitän (F14)", () => {
    const p = (callsign: string, cid: number) => ({ callsign, cid, latitude: 50, longitude: 8, altitude: 0, groundspeed: 0, heading: 0, flight_plan: null });
    const feed = [p("DLH4AB", 111), p("XYZ1", 222)];
    expect(eigenerPilot(feed, { cid: "222", callsign: "DLH4AB" })?.callsign).toBe("XYZ1");
    expect(eigenerPilot(feed, { cid: "999", callsign: "DLH4AB" })?.callsign).toBe("DLH4AB");
    expect(eigenerPilot(feed, { cid: "222", callsign: "DLH4ABA" }, "DLH4AB")?.callsign).toBe("DLH4AB");
    // Wie Handoff vatsimCidMismatch: nur über das Rufzeichen gefunden, andere CID → Warnung.
    const perRuf = eigenerPilot(feed, { cid: "999", callsign: "DLH4AB" });
    expect(cidAbweichend(perRuf, { cid: "999" })).toBe(true);
    expect(cidAbweichend(eigenerPilot(feed, { cid: "222", callsign: "DLH4AB" }), { cid: "222" })).toBe(false);
    expect(cidAbweichend(perRuf, { cid: "999" }, "DLH4AB")).toBe(false); // Shared Cockpit: Kapitän
    expect(cidAbweichend(undefined, { cid: "999" })).toBe(false);
    expect(cidAbweichend({ ...perRuf!, cid: undefined as unknown as number }, { cid: "999" })).toBe(false); // Feed ohne CID
  });
  it("Verkehr um die Sim-Position, auch ohne eigenen Feed-Eintrag (F14, F16)", () => {
    const p = (callsign: string, lat: number) => ({ callsign, latitude: lat, longitude: 8, altitude: 0, groundspeed: 0, heading: 0, flight_plan: null });
    expect(verkehrInDerNaehe([p("NAH", 50.1)], "DLH4AB", 20, 30, { lat: 50, lon: 8 }).map((v) => v.callsign)).toEqual(["NAH"]);
    expect(verkehrInDerNaehe([p("NAH", 50.1)], "DLH4AB", 20)).toEqual([]);
    expect(verkehrInDerNaehe([p("WEIT", 51)], "DLH4AB", 20, 30, { lat: 50, lon: 8 })).toEqual([]);
  });
  it("Farbschema: Standard ohne Variablen, Vorlage und eigene Farben gesetzt, Unsinn verworfen", () => {
    expect(farbVariablen(ANZEIGE_STANDARD)).toEqual({});
    // Handoff: Deuteranopie Tower #D55E00, Protanopie Tower #E69F00.
    expect(farbVariablen({ ...ANZEIGE_STANDARD, vorlage: "gruen" })["--vatsim-farbe-twr"]).toBe("#D55E00");
    expect(farbVariablen({ ...ANZEIGE_STANDARD, vorlage: "rot" })["--vatsim-farbe-twr"]).toBe("#E69F00");
    const eigen = farbVariablen({ ...ANZEIGE_STANDARD, vorlage: "eigen", eigen: { ...GRUENSCHWAECHE, twr: "#123456", ctr: "rot" } });
    expect(eigen["--vatsim-farbe-twr"]).toBe("#123456");
    expect(eigen["--vatsim-farbe-ctr"]).toBeUndefined();
    expect(farbVariablen({ ...ANZEIGE_STANDARD, zeilenton: 35 })).toEqual({ "--vatsim-zeilenton": "35%" });
  });
  it("R18 wie Handoff: alte Vorlage „farbenblind“ wird Grünschwäche, Zeilenton begrenzt, kaputte Themen verworfen", () => {
    const a = anzeigeAus({ vorlage: "farbenblind" as never, zeilenton: 99, themen: [{ name: "", farben: ROTSCHWAECHE }, { name: "Nacht", farben: { twr: "#111111" } as never }] });
    expect(a.vorlage).toBe("gruen");
    expect(a.zeilenton).toBe(45);
    expect(a.themen.map((x) => x.name)).toEqual(["Nacht"]);
    expect(a.themen[0].farben.twr).toBe("#111111");
    expect(a.themen[0].farben.gnd).toBeTruthy(); // fehlende Gruppen aus Standard
  });
  it("R18 wie Handoff: Thema speichern (gleicher Name ersetzt), wählen, löschen setzt Standard", () => {
    let a = themaSpeichern({ ...ANZEIGE_STANDARD, vorlage: "rot" }, "  Nacht ");
    expect(a.themen).toEqual([{ name: "Nacht", farben: ROTSCHWAECHE }]);
    expect([a.vorlage, a.thema]).toEqual(["eigen", "Nacht"]);
    a = themaSpeichern({ ...a, eigen: { ...a.eigen, twr: "#222222" } }, "Nacht");
    expect(a.themen).toHaveLength(1);
    expect(a.themen[0].farben.twr).toBe("#222222");
    expect(themaSpeichern(a, "   ")).toBe(a);
    let voll = { ...ANZEIGE_STANDARD };
    for (let i = 0; i < THEMEN_MAX + 2; i++) voll = themaSpeichern(voll, `T${i}`);
    expect(voll.themen).toHaveLength(THEMEN_MAX);
    const weg = themaLoeschen(a, "Nacht");
    expect([weg.themen.length, weg.vorlage, weg.thema]).toEqual([0, "standard", null]);
  });
});

describe("Mac-Ausblendung", () => {
  const ja = () => Promise.resolve({ unterstuetzt: true });
  it("Reiter nur mit Fähigkeit vatsim-1 UND Windows-Host", async () => {
    expect(await vatsimVerfuegbar(["vatsim-1"], ja)).toBe(true);
    expect(await vatsimVerfuegbar(["bilder-1"], ja)).toBe(false);
    expect(await vatsimVerfuegbar(["vatsim-1"], () => Promise.resolve({ unterstuetzt: false }))).toBe(false);
    expect(await vatsimVerfuegbar(["vatsim-1"], () => Promise.reject(new Error("unbekannt")))).toBe(false);
  });
  it("tab=vatsim und tab=pilotears fallen ohne Freigabe auf Flug zurück", () => {
    expect(erlaubterReiter("vatsim", false)).toBe("flug");
    expect(erlaubterReiter("pilotears", false, false)).toBe("flug");
    expect(erlaubterReiter("vatsim", false, true)).toBe("vatsim");
    expect(erlaubterReiter("pilotears", false, true)).toBe("pilotears");
  });
  it("Sidebar zeigt VATSIM und Pilot Ears nur mit vatsimAn", () => {
    const basis = {
      tab: "flug" as const, setTab: () => undefined, collapsed: false, onToggleCollapsed: () => undefined, cpdlcEnabled: false, cpdlcPendingCount: 0,
      onCpdlcOpen: () => undefined, chatAn: false, chatUngelesen: 0, onChatOpen: () => undefined, unreadNews: 0, hasActiveFlight: false,
      phpvmsConnected: true, simConnected: true, simConnecting: false, simLabel: "MSFS 2024",
    };
    const { rerender } = render(<Sidebar {...basis} />);
    expect(screen.queryByRole("button", { name: "VATSIM" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Pilot Ears" })).toBeNull();
    rerender(<Sidebar {...basis} vatsimAn={true} />);
    expect(screen.getByRole("button", { name: "VATSIM" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Pilot Ears" })).toBeInTheDocument();
  });
});

const funkLeer: VatsimFunk = {
  verfuegbar: true, com1_aktiv_khz: 121500, com1_standby_khz: 118000, com2_aktiv_khz: 122800, com2_standby_khz: null,
  sendet: 1, com1_hoert: true, com2_hoert: false, squawk: 2000, xpdr_modus: "ALT", strom: true,
  position: { lat: 50.0333, lon: 8.5706, hoehe_ft: 364, agl_ft: 0, gs_kt: 0, vs_fpm: 0, am_boden: true },
};

function status(teil: Partial<VatsimStatus> = {}): VatsimStatus {
  return {
    unterstuetzt: true, vpilot_installiert: true, vpilot_laeuft: true, plugin_installiert: true, plugin_aktuell: true,
    plugin_enthalten: true, plugin_verbunden: true, plugin_version: "1.0.0", vpilot_version: "3.12.1", netzwerk: null,
    lotsen: { EDDF_TWR: { callsign: "EDDF_TWR", frequenz_khz: 119900, lat: 50, lon: 8 } }, nachrichten: [], metars: {}, atis: {},
    selcal: null,
    vorschlag: { rufzeichen: "DLH4AB", typ: "A320", selcal: null, flugzeug: null, simbrief_rufzeichen: "DLH4AB", flugnummer: "DLH5364", zuletzt: null, ofp: true, geplant_typ: "A320" },
    sitzung: 1, auto_wetter: true, flughaefen: ["EDDF", "LOWS"], abflug: "EDDF", ziel: "LOWS", abgehoben: false, funk: funkLeer,
    vpilot_autostart: false, pilotears_autostart: true, ...teil,
  };
}
/** Verbunden mit festem Zeitpunkt (der Schwall zählt ab `netzwerk.seit_ms`, wie Handoff ab
 *  NetworkConnected); `verbunden()` rechnet ihn bei jeder Abfrage neu aus der Uhr. */
const frischVerbunden = (teil: Partial<VatsimStatus> = {}, seit = Date.now()) => {
  const s = verbunden(teil);
  return { ...s, netzwerk: s.netzwerk && { ...s.netzwerk, seit_ms: seit } };
};
const verbunden = (teil: Partial<VatsimStatus> = {}, callsign = "DLH4AB", observer = false) =>
  status({ netzwerk: { cid: "1", callsign, type_code: observer ? "" : "A320", selcal: "", observer, seit_ms: Date.now() - 65 * 60_000, abgehoben: false, seit_geschaetzt: false }, ...teil });

function antwortet(st: () => VatsimStatus) {
  ipc.invoke.mockReset();
  ipc.invoke.mockImplementation((b: string) => Promise.resolve(b === "vatsim_status" ? st() : null));
}

describe("Startzustände (vPilot/Plugin fehlt oder läuft nicht)", () => {
  it("vPilot nicht installiert: Hinweis mit Link, kein Knopf", async () => {
    antwortet(() => status({ vpilot_installiert: false, vpilot_laeuft: false }));
    render(<VatsimPanel />);
    expect(await screen.findByText("vPilot ist nicht installiert")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "vpilot.rosscarlson.dev" }));
    expect(ipc.openExternal).toHaveBeenCalledWith("https://vpilot.rosscarlson.dev");
  });
  it("Plugin fehlt, vPilot läuft: erst schließen, kein Einrichten-Knopf", async () => {
    antwortet(() => status({ plugin_installiert: false }));
    render(<VatsimPanel />);
    expect(await screen.findByText(/Bitte vPilot schließen/)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Plugin einrichten" })).toBeNull();
  });
  it("vPilot aus: Knopf startet vPilot", async () => {
    antwortet(() => status({ vpilot_laeuft: false }));
    render(<VatsimPanel />);
    fireEvent.click(await screen.findByRole("button", { name: "vPilot starten" }));
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("vatsim_vpilot_starten", undefined));
  });
  it("vPilot läuft, Plugin noch nicht gemeldet: Warten", async () => {
    antwortet(() => status({ plugin_verbunden: false }));
    render(<VatsimPanel />);
    expect(await screen.findByText("Warte auf vPilot")).toBeInTheDocument();
  });
});

describe("Verbinden als Pilot, Shared Cockpit, Observer", () => {
  it("Observer: Rufzeichen auf _OBS Pflicht, verbindet mit beobachter und ohne Typ", async () => {
    antwortet(() => status());
    render(<VatsimPanel />);
    fireEvent.click(await screen.findByRole("radio", { name: /Observer/ }));
    const knopf = screen.getByRole("button", { name: "Als Observer verbinden" });
    fireEvent.click(screen.getByRole("checkbox"));
    const feld = screen.getByPlaceholderText("TK_OBS");
    fireEvent.change(feld, { target: { value: "tk" } });
    expect(knopf).toBeDisabled();
    fireEvent.change(feld, { target: { value: "tk_obs" } });
    expect(knopf).toBeEnabled();
    fireEvent.click(knopf);
    await waitFor(() =>
      expect(ipc.invoke).toHaveBeenCalledWith("vatsim_verbinden", { args: { rufzeichen: "TK_OBS", typ: "", selcal: "", beobachter: true, flugzeug: null } }),
    );
  });
  it("Shared Cockpit: Vorschlag ist Captain-Rufzeichen plus Buchstabe", async () => {
    antwortet(() => status());
    render(<VatsimPanel />);
    fireEvent.click(await screen.findByRole("radio", { name: /Shared Cockpit/ }));
    expect(screen.getByDisplayValue("DLH4ABA")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("checkbox"));
    fireEvent.click(screen.getByRole("button", { name: "Als zweiter Pilot verbinden" }));
    await waitFor(() =>
      expect(ipc.invoke).toHaveBeenCalledWith("vatsim_verbinden", expect.objectContaining({ args: expect.objectContaining({ rufzeichen: "DLH4ABA", beobachter: true }) })),
    );
  });
  it("Eingaben überstehen den Tab-Wechsel (Feldbefund 09.12.2026)", async () => {
    antwortet(() => status());
    const { unmount } = render(<VatsimPanel />);
    const ruf = await screen.findByDisplayValue("DLH4AB");
    fireEvent.change(ruf, { target: { value: "dlh9tk" } });
    fireEvent.change(screen.getByDisplayValue("A320"), { target: { value: "a321" } });
    fireEvent.change(screen.getByPlaceholderText("AB-CD"), { target: { value: "ab-cd" } });
    unmount();
    render(<VatsimPanel />);
    expect(await screen.findByDisplayValue("DLH9TK")).toBeInTheDocument();
    expect(screen.getByDisplayValue("A321")).toBeInTheDocument();
    expect(screen.getByDisplayValue("AB-CD")).toBeInTheDocument();
  });
  it("Aufräumen I: ein Entwurf wird erst nach dem Aufräumen dieses Tests geschrieben", async () => {
    // Stellt nach, was unter CI-Last geschah: Der Einhänge-Effekt der Maske lief
    // erst beim Aushängen, also nach dem Zurücksetzen des Modulspeichers.
    onTestFinished(async () => {
      antwortet(() => status());
      const { unmount } = render(<VatsimPanel />);
      fireEvent.change(await screen.findByDisplayValue("DLH4AB"), { target: { value: "DLH9TK" } });
      unmount();
    });
  });
  it("Aufräumen II: der Entwurf aus dem vorigen Test hängt nicht nach", async () => {
    antwortet(() => status());
    render(<VatsimPanel />);
    expect(await screen.findByDisplayValue("DLH4AB")).toBeInTheDocument();
    expect(screen.queryByDisplayValue("DLH9TK")).toBeNull();
  });
  it("Ein anderer Flug verwirft den Entwurf: sein Vorschlag gilt", async () => {
    antwortet(() => status());
    const { unmount } = render(<VatsimPanel />);
    fireEvent.change(await screen.findByDisplayValue("DLH4AB"), { target: { value: "DLH9TK" } });
    unmount();
    antwortet(() => status({ vorschlag: { rufzeichen: "BTX566", typ: "A319", selcal: null, flugzeug: null, simbrief_rufzeichen: "BTX566", flugnummer: "BTX566", zuletzt: null, ofp: true, geplant_typ: "A319" } }));
    render(<VatsimPanel />);
    expect(await screen.findByDisplayValue("BTX566")).toBeInTheDocument();
    expect(screen.queryByDisplayValue("DLH9TK")).toBeNull();
  });
  it("Nur Buchung ohne OFP: Rufzeichen und Abflug ja, keine SimBrief-Zeile, zuletzt benutzter Typ nicht „wie in SimBrief“", async () => {
    // Plan mit Typ A320 für BTX566; im Feld steht der zuletzt benutzte B738 → keine Typwarnung „geplant B738“.
    netz.daten.pilots.push({ callsign: "BTX566", latitude: 47.43, longitude: 19.26, altitude: 0, groundspeed: 0, heading: 0, flight_plan: { departure: "LHBP", arrival: "EPWA", aircraft_short: "A320" } });
    try {
      antwortet(() => status({ vorschlag: { rufzeichen: "BTX566", typ: "B738", selcal: null, flugzeug: null, simbrief_rufzeichen: null, flugnummer: "BTX566", zuletzt: null, ofp: false, geplant_typ: null }, abflug: "LHBP", ziel: "EPWA" }));
      render(<VatsimPanel />);
      expect(await screen.findByDisplayValue("BTX566")).toBeInTheDocument();
      expect(screen.getByText("Kein Flug mit SimBrief-OFP geladen (Tab Flug): Abgleich entfällt.")).toBeInTheDocument();
      expect(screen.queryByText(/^SimBrief:/)).toBeNull();
      expect(screen.queryByText("wie in SimBrief")).toBeNull();
      // Ohne geplanten Typ wird nicht verglichen: „passt“ statt „Typ A320, geplant B738“.
      expect(await screen.findByText("VATSIM-Flugplan passt.")).toBeInTheDocument();
      expect(screen.queryByText(/geplant B738/)).toBeNull();
    } finally {
      netz.daten.pilots.pop();
    }
  });
  it("Vorschlag wechselt bei offener Maske: unveränderte Felder folgen, eigene Eingaben bleiben", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      let vorschlag = { ...status().vorschlag, selcal: "EF-GH" };
      antwortet(() => status({ vorschlag }));
      render(<VatsimPanel />);
      await screen.findByDisplayValue("DLH4AB");
      expect(screen.getByDisplayValue("EF-GH")).toBeInTheDocument();
      fireEvent.change(screen.getByPlaceholderText("z. B. A20N"), { target: { value: "B38M" } });
      vorschlag = { ...vorschlag, rufzeichen: "BTX566", typ: "A319", selcal: null, simbrief_rufzeichen: "BTX566", flugnummer: "BTX566", geplant_typ: "A319" };
      // Die Seite fragt alle 5 s nach (VatsimPanel.tsx, Takt); so kommt der neue Vorschlag an.
      await act(async () => { vi.advanceTimersByTime(5000); });
      expect(await screen.findByDisplayValue("BTX566")).toBeInTheDocument();
      // Eigene Eingabe bleibt; unverändertes SELCAL folgt dem leeren Vorschlag.
      expect(screen.getByDisplayValue("B38M")).toBeInTheDocument();
      expect(screen.queryByDisplayValue("EF-GH")).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });
  it("Art Observer und Observer-Rufzeichen überstehen den Tab-Wechsel", async () => {
    antwortet(() => status());
    const { unmount } = render(<VatsimPanel />);
    fireEvent.click(await screen.findByRole("radio", { name: /Observer/ }));
    fireEvent.change(screen.getByPlaceholderText("TK_OBS"), { target: { value: "tk_obs" } });
    unmount();
    render(<VatsimPanel />);
    expect(await screen.findByDisplayValue("TK_OBS")).toBeInTheDocument();
    expect(screen.getByRole("radio", { name: /Observer/ })).toBeChecked();
  });
  it("Ohne Rufzeichen kein „Für  liegt …“, sondern ein Hinweis", async () => {
    antwortet(() => status({ vorschlag: { rufzeichen: null, typ: null, selcal: null, flugzeug: null, simbrief_rufzeichen: null, flugnummer: null, zuletzt: null, ofp: false, geplant_typ: null }, abflug: null, ziel: null }));
    render(<VatsimPanel />);
    expect(await screen.findByText("Rufzeichen eingeben, um den VATSIM-Flugplan zu prüfen.")).toBeInTheDocument();
    expect(screen.getByText("Kein Flug mit SimBrief-OFP geladen (Tab Flug): Abgleich entfällt.")).toBeInTheDocument();
    expect(screen.queryByText(/liegt noch kein VATSIM-Flugplan vor/)).toBeNull();
  });
  it("Kodex wird einmal bestätigt und gemerkt", async () => {
    antwortet(() => status());
    const { unmount } = render(<VatsimPanel />);
    const knopf = await screen.findByRole("button", { name: "Mit VATSIM verbinden" });
    expect(knopf).toBeDisabled();
    fireEvent.click(screen.getByRole("checkbox"));
    fireEvent.click(knopf);
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("vatsim_verbinden", expect.anything()));
    unmount();
    render(<VatsimPanel />);
    await screen.findByRole("button", { name: "Mit VATSIM verbinden" });
    expect(screen.queryByRole("checkbox")).toBeNull();
  });
});

describe("Verbundene Seite", () => {
  it("Nachrichtenkasten: wächst mit, endet aber am unteren Rand (Thomas 11.12.2026)", async () => {
    // Kasten beginnt 340 px unter dem Fensteroberrand, Fenster 1150 hoch → höchstens 798 px (endet bei 1138).
    expect(chatHoechstHoehe(340, 1150, 1150)).toBe(798);
    // Darunter nur 100 px Platz: 88 px, die Unterkante bleibt auch vor dem Scrollen im Bild.
    expect(chatHoechstHoehe(600, 700, 700)).toBe(88);
    // Nach dem Scrollen klebt er oben (oben = 0): fast der ganze Bereich.
    expect(chatHoechstHoehe(0, 700, 700)).toBe(688);
    // Unter dem Rand (noch nicht sichtbar): 0, nie negativ.
    expect(chatHoechstHoehe(900, 600, 600)).toBe(0);
    // Für jede Lage: Unterkante (oben + Höhe) nie unter dem Rand, nie höher als der Bereich.
    for (const [o, u, h] of [[0, 300, 300], [500, 520, 520], [10, 2000, 2000], [600, 700, 700], [-50, 800, 800], [150, 200, 200]]) {
      const x = chatHoechstHoehe(o, u, h);
      expect(x).toBeLessThanOrEqual(h);
      if (x > 0) expect(o + x).toBeLessThanOrEqual(u);
    }
    antwortet(() => verbunden());
    const { container } = render(<VatsimPanel />);
    await screen.findByRole("button", { name: "Trennen" });
    const chat = container.querySelector(".vt-chat") as HTMLElement;
    // jsdom: Rechteck 0, Fenster 768 → 756 px als Höchstmaß gesetzt (keine feste Höhe).
    await waitFor(() => expect(chat.style.getPropertyValue("--vt-chat-max")).toBe(`${chatHoechstHoehe(0, window.innerHeight, window.innerHeight)}px`));
    expect(chat.style.height).toBe("");
  });
  it("Ohne OFP kein „✓ SimBrief …“, obwohl Abflug und Ziel aus der Buchung bekannt sind", async () => {
    const ohne = { ...status().vorschlag, simbrief_rufzeichen: null, ofp: false, geplant_typ: null };
    antwortet(() => verbunden({ vorschlag: ohne, abflug: "LHBP", ziel: "EPWA" }));
    render(<VatsimPanel />);
    await screen.findAllByText(/DLH4AB/);
    expect(screen.queryByText(/SimBrief LHBP → EPWA/)).toBeNull();
  });
  it("Mit OFP steht „✓ SimBrief …“", async () => {
    antwortet(() => verbunden({ abflug: "LHBP", ziel: "EPWA" }));
    render(<VatsimPanel />);
    expect(await screen.findByText(/SimBrief LHBP → EPWA/)).toBeInTheDocument();
  });
  it("Tastenfeld über die COM1-Kachel: 23725 auf Standby", async () => {
    antwortet(() => verbunden());
    render(<VatsimPanel />);
    fireEvent.click(await screen.findByRole("button", { name: "COM1 einstellen" }));
    const dialog = screen.getByRole("dialog", { name: "COM1 einstellen" });
    // Wie Handoff vorbelegt mit der aktiven Frequenz (121.500), CLR leert.
    expect(within(dialog).getByText("121.500", { selector: ".vt-dialog__anzeige" })).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole("button", { name: "CLR" }));
    for (const z of ["2", "3", "7", "2", "5"]) fireEvent.click(within(dialog).getByRole("button", { name: z }));
    expect(within(dialog).getByText("123.725")).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole("button", { name: "Auf Standby" }));
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("vatsim_funk", { eingriff: { art: "standby", com: 1, khz: 123725 } }));
    expect(screen.queryByRole("dialog")).toBeNull();
  });
  it("X7 wie Handoff: Statuszeile mit Verbindungen und Versionen", async () => {
    antwortet(() => verbunden());
    const { container } = render(<VatsimPanel />);
    await screen.findByRole("button", { name: "Trennen" });
    const zeile = container.querySelector(".vt-verbstatus")!;
    expect(zeile).not.toBeNull();
    expect(within(zeile as HTMLElement).getByText(/Mit dem vPilot-Plugin verbunden/)).toBeInTheDocument();
    expect(within(zeile as HTMLElement).getByText(/VATSIM-Datenfeed geladen/)).toBeInTheDocument();
    expect(within(zeile as HTMLElement).getByText(/^vPilot .* · Plugin /)).toBeInTheDocument();
  });
  it("X7: ohne SimBrief-OFP (VFR, Observer) zeigt die Ampel keinen Fehler", async () => {
    const st = verbunden();
    antwortet(() => ({ ...st, vorschlag: { ...st.vorschlag, ofp: false } }));
    const { container } = render(<VatsimPanel />);
    await screen.findByRole("button", { name: "Trennen" });
    await waitFor(() => expect(container.querySelector(".vt-verbstatus")).toHaveTextContent("Alle Verbindungen stehen"));
    const simbrief = within(container.querySelector(".vt-verbstatus") as HTMLElement).getByText(/SimBrief/);
    expect(simbrief).toHaveClass("vt-dim");
    expect(simbrief).toHaveTextContent("– Kein SimBrief-Flugplan (VFR, Observer)");
    expect(container.querySelector(".vt-verbstatus--nein")).toBeNull();
  });
  it("R9 wie Handoff: Raster im Tastenfeld je Eingabe umschalten", async () => {
    antwortet(() => verbunden());
    render(<VatsimPanel />);
    fireEvent.click(await screen.findByRole("button", { name: "COM1 einstellen" }));
    const dialog = screen.getByRole("dialog", { name: "COM1 einstellen" });
    fireEvent.click(within(dialog).getByRole("button", { name: "CLR" }));
    for (const z of ["2", "1", "8", "0", "5"]) fireEvent.click(within(dialog).getByRole("button", { name: z }));
    const aktiv = within(dialog).getByRole("button", { name: "Aktiv setzen" });
    expect(aktiv).toBeEnabled(); // 121.805 ist ein 8,33-Kanal (Vorgabe)
    const raster = within(dialog).getByRole("button", { name: /Raster für diese Eingabe/ });
    expect(raster).toHaveTextContent("Raster 8,33 kHz");
    fireEvent.click(raster);
    expect(raster).toHaveTextContent("Raster 25 kHz");
    expect(aktiv).toBeDisabled();
    // Grund wie Handoff, mit dem anderen Raster als Vorschlag.
    expect(within(dialog).getByRole("alert")).toHaveTextContent("Kein gültiger 25-kHz-Kanal – auf 8,33 kHz umschalten?");
    fireEvent.click(raster);
    expect(aktiv).toBeEnabled();
    expect(within(dialog).queryByRole("alert")).toBeNull();
    // Außerhalb des Bands; kein Vorschlag, wenn das andere Raster auch nicht passt.
    fireEvent.click(within(dialog).getByRole("button", { name: "CLR" }));
    for (const z of ["1", "4", "0"]) fireEvent.click(within(dialog).getByRole("button", { name: z }));
    expect(within(dialog).getByRole("alert")).toHaveTextContent("Außerhalb des Flugfunkbands");
    fireEvent.click(within(dialog).getByRole("button", { name: "CLR" }));
    for (const z of ["1", "1", "8", "0", "2", "0"]) fireEvent.click(within(dialog).getByRole("button", { name: z }));
    expect(within(dialog).getByRole("alert")).toHaveTextContent(/^Kein gültiger 8,33-kHz-Kanal\.$/);
  });
  it("Lotse antippen öffnet das Menü, STBY 1 setzt die Frequenz", async () => {
    antwortet(() => verbunden());
    render(<VatsimPanel />);
    fireEvent.click(await screen.findByRole("button", { name: /^EDDF_TWR/ }));
    fireEvent.click(within(screen.getByRole("dialog", { name: "EDDF_TWR" })).getByRole("button", { name: "STBY 1" }));
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("vatsim_funk", { eingriff: { art: "standby", com: 1, khz: 119900 } }));
  });
  it("Gekoppelte Frequenzen (Thomas 12.12.2026): COM1 auf 119.905 = EDDF_C1_TWR „AUF COM1“, weitere klein unter der Hauptfrequenz", async () => {
    const tx = (hz: number) => ({ frequency: hz, latDeg: 50.0232, lonDeg: 8.5377, heightAglM: 30 });
    sender.roh = [
      { callsign: "EDDF_C1_TWR", transceivers: [tx(118780000), tx(119905000), tx(124855000), tx(136500000), tx(121500015)] },
      { callsign: "EDDF_N_APP", transceivers: [tx(120805000)] },
    ];
    onTestFinished(() => { sender.roh = []; });
    antwortet(() => verbunden({
      lotsen: {
        EDDF_C1_TWR: { callsign: "EDDF_C1_TWR", frequenz_khz: 118780, lat: 50.03, lon: 8.57 },
        EDDF_N_APP: { callsign: "EDDF_N_APP", frequenz_khz: 120805, lat: 50.03, lon: 8.57 },
      },
      funk: { ...funkLeer, com1_aktiv_khz: 119905 },
    }));
    render(<VatsimPanel />);
    await screen.findByRole("button", { name: /^EDDF_C1_TWR/ });
    // Mit dem Verzeichnis rutscht die Zeile in die Gruppe „aktiv“ (neu eingehängt): neu suchen.
    await waitFor(() => expect(screen.getByRole("button", { name: /^EDDF_C1_TWR/ })).toHaveTextContent("AUF COM1"));
    const zeile = screen.getByRole("button", { name: /^EDDF_C1_TWR/ });
    const weitere = zeile.querySelector(".vt-zeile__weitere")!;
    expect(weitere).toHaveTextContent("auch auf119.905124.855136.500");
    // Guard 121.500 steht nicht da; die gerastete ist hervorgehoben.
    expect(weitere.textContent).not.toContain("121.500");
    expect(within(weitere as HTMLElement).getByText("119.905")).toHaveClass("vt-zeile__weitere--an");
    // Der Anflug koppelt nichts: keine Zeile.
    expect(screen.getByRole("button", { name: /^EDDF_N_APP/ }).querySelector(".vt-zeile__weitere")).toBeNull();
    // Aufklapper nennt sie ebenfalls; rasten bleibt bei der Hauptfrequenz (Punkt 3 weggelassen).
    fireEvent.click(zeile);
    const menue = screen.getByRole("dialog", { name: "EDDF_C1_TWR" });
    expect(menue).toHaveTextContent("Auch auf 119.905 · 124.855 · 136.500 (gekoppelt)");
    fireEvent.click(within(menue).getByRole("button", { name: "COM2" }));
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("vatsim_funk", { eingriff: { art: "aktiv", com: 2, khz: 118780 } }));
  });
  it("„contact me … 120.805“, COM1 auf der gekoppelten 120.155: kein Knopf „auf COM1“ (man ist schon beim Lotsen)", async () => {
    const tx = (hz: number) => ({ frequency: hz, latDeg: 50.0232, lonDeg: 8.5377, heightAglM: 30 });
    sender.roh = [{ callsign: "EDDF_N_APP", transceivers: [tx(120805000), tx(120155000)] }];
    onTestFinished(() => { sender.roh = []; });
    const bitte = { nr: 1, zeit_ms: Date.now() - 60_000, art: "privat" as const, von: "EDDF_N_APP", partner: "EDDF_N_APP", text: "Please contact me on 120.805", ausgehend: false, frequenzen_khz: [] };
    const st = (com1: number) => verbunden({
      lotsen: { EDDF_N_APP: { callsign: "EDDF_N_APP", frequenz_khz: 120805, lat: 50.03, lon: 8.57 } },
      nachrichten: [bitte],
      funk: { ...funkLeer, com1_aktiv_khz: com1 },
    });
    let com1 = 120155;
    antwortet(() => st(com1));
    render(<VatsimPanel />);
    fireEvent.click(await screen.findByRole("button", { name: /^EDDF_N_APP/ }));
    fireEvent.click(within(screen.getByRole("dialog", { name: "EDDF_N_APP" })).getByRole("button", { name: "Nachricht" }));
    expect(await screen.findByText("Please contact me on 120.805")).toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole("button", { name: /^EDDF_N_APP/ })).toHaveTextContent("AUF COM1"));
    expect(screen.queryByRole("button", { name: "120.805 auf COM1" })).toBeNull();
    // Gegenprobe (frisch gezeichnet): auf einer fremden Frequenz erscheint der Knopf.
    cleanup();
    com1 = 121500;
    render(<VatsimPanel />);
    fireEvent.click(await screen.findByRole("button", { name: /^EDDF_N_APP/ }));
    fireEvent.click(within(screen.getByRole("dialog", { name: "EDDF_N_APP" })).getByRole("button", { name: "Nachricht" }));
    expect(await screen.findByRole("button", { name: "120.805 auf COM1" })).toBeInTheDocument();
  });
  it("Ohne Senderverzeichnis: COM1 auf 119.905 markiert niemanden (bisheriges Verhalten)", async () => {
    antwortet(() => verbunden({
      lotsen: { EDDF_C1_TWR: { callsign: "EDDF_C1_TWR", frequenz_khz: 118780, lat: 50.03, lon: 8.57 } },
      funk: { ...funkLeer, com1_aktiv_khz: 119905 },
    }));
    render(<VatsimPanel />);
    const zeile = await screen.findByRole("button", { name: /^EDDF_C1_TWR/ });
    expect(zeile).not.toHaveTextContent("AUF COM1");
    expect(zeile.querySelector(".vt-zeile__weitere")).toBeNull();
  });
  it("„Info“ bei einer fremden Station: Antwort steht im Menü (nicht nur Abflug/Ziel)", async () => {
    antwortet(() => verbunden({
      lotsen: { EDGG_KTG_CTR: { callsign: "EDGG_KTG_CTR", frequenz_khz: 124725, lat: 50, lon: 8 } },
      atis: { EDGG_KTG_CTR: { callsign: "EDGG_KTG_CTR", zeilen: ["Langen Radar", "vatger.de"], kennung: null, neu: true, zeit_ms: 1 } },
    }));
    render(<VatsimPanel />);
    fireEvent.click(await screen.findByRole("button", { name: /^EDGG_KTG_CTR/ }));
    const menue = screen.getByRole("dialog", { name: "EDGG_KTG_CTR" });
    fireEvent.click(within(menue).getByRole("button", { name: "Info" }));
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("vatsim_atis_anfordern", { rufzeichen: "EDGG_KTG_CTR" }));
    expect(within(screen.getByRole("dialog", { name: "EDGG_KTG_CTR" })).getByRole("note")).toHaveTextContent("Langen Radar");
  });
  it("Observer: Senden, Transponder und Schreiben gesperrt, Hinweis statt Prüfzeile", async () => {
    antwortet(() => verbunden({}, "TK_OBS", true));
    render(<VatsimPanel />);
    expect(await screen.findByText(/Observer: Du hörst und liest mit/)).toBeInTheDocument();
    for (const k of screen.getAllByRole("button", { name: "SENDEN" })) expect(k).toBeDisabled();
    expect(screen.getByRole("button", { name: "IDENT" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Squawk einstellen" })).toBeDisabled();
    expect(screen.getByPlaceholderText(/Als Observer kannst du nicht schreiben/)).toBeDisabled();
    // Hören bleibt erlaubt.
    expect(screen.getAllByRole("button", { name: "HÖREN" })[0]).toBeEnabled();
  });
  it("Shared Cockpit: Kopf nennt den Captain, Senden bleibt frei", async () => {
    antwortet(() => verbunden({}, "DLH4ABA", true));
    render(<VatsimPanel />);
    expect(await screen.findByText(/Shared Cockpit mit DLH4AB/)).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: "SENDEN" })[0]).toBeEnabled();
    expect(screen.queryByText(/Observer: Du hörst und liest mit/)).toBeNull();
  });
  it("Rating und Name aus dem Feed, Anheften gemerkt, Nachricht öffnet den Reiter", async () => {
    antwortet(() => verbunden());
    render(<VatsimPanel />);
    // Zeile: Stationsname aus VatSpy (Feldbefund 09.12.2026), der Lotse klein darunter.
    const station = await screen.findByText("Frankfurt Tower");
    expect(station.closest(".vt-zeile__wer")).toHaveTextContent("Max Muster");
    expect(screen.getByText("C1")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Anheften" }));
    expect(screen.getByRole("button", { name: "Lösen" })).toBeInTheDocument();
    expect(JSON.parse(localStorage.getItem("aeroacars.vatsim.angeheftet.v1")!)).toEqual(["EDDF_TWR"]);
    expect(screen.getByText("Angeheftet")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Nachricht" }));
    expect(screen.getByRole("tab", { name: "EDDF_TWR" })).toHaveAttribute("aria-selected", "true");
  });
  it("R5/R11/R18 PC und Tablet: geteilte Anheftung, Lesestand und Anzeige aus AeroACARS", async () => {
    localStorage.clear();
    const geteilt = {
      angeheftet: ["EDDF_TWR"],
      anzeige: { vorlage: "gedeckt" },
      gelesen: null as unknown,
    };
    antwortet(() => verbunden({ geteilt }));
    render(<VatsimPanel />);
    // Am anderen Gerät angeheftet: hier auch angeheftet, Gerätespeicher folgt.
    expect(await screen.findByRole("button", { name: "Lösen" })).toBeInTheDocument();
    expect(JSON.parse(localStorage.getItem("aeroacars.vatsim.angeheftet.v1")!)).toEqual(["EDDF_TWR"]);
    // Anzeige des anderen Geräts übernommen, ohne sie zurückzuschicken.
    await waitFor(() => expect(JSON.parse(localStorage.getItem("aeroacars.vatsim.anzeige.v2")!).vorlage).toBe("gedeckt"));
    expect(ipc.invoke).not.toHaveBeenCalledWith("vatsim_geteilt_setzen", expect.objectContaining({ feld: "anzeige" }));
    // Lösen geht an AeroACARS (für das andere Gerät).
    fireEvent.click(screen.getByRole("button", { name: "Lösen" }));
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("vatsim_geteilt_setzen", { feld: "angeheftet", wert: [] }));
  });
  it("R5: bisherige Anheftung des Geräts geht einmal an AeroACARS, wenn dort noch keine ist", async () => {
    localStorage.clear();
    localStorage.setItem("aeroacars.vatsim.angeheftet.v1", JSON.stringify(["EDGG_KTG_CTR"]));
    antwortet(() => verbunden({ geteilt: { angeheftet: [], anzeige: null, gelesen: null } }));
    render(<VatsimPanel />);
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("vatsim_geteilt_setzen", { feld: "angeheftet", wert: ["EDGG_KTG_CTR"] }));
  });
  it("R5: lehnt AeroACARS den Umzug ab (älterer Client), gilt er nicht als erledigt und wird später nachgeholt", async () => {
    localStorage.clear();
    localStorage.setItem("aeroacars.vatsim.angeheftet.v1", JSON.stringify(["EDGG_KTG_CTR"]));
    localStorage.setItem("aeroacars.vatsim.anzeige.v2", JSON.stringify({ vorlage: "rot", wach: true }));
    const st = () => verbunden({ geteilt: { angeheftet: [], anzeige: null, gelesen: null } });
    ipc.invoke.mockReset();
    ipc.invoke.mockImplementation((b: string) => (b === "vatsim_geteilt_setzen" ? Promise.reject(new Error("not allowed")) : Promise.resolve(b === "vatsim_status" ? st() : null)));
    const erster = render(<VatsimPanel />);
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("vatsim_geteilt_setzen", { feld: "angeheftet", wert: ["EDGG_KTG_CTR"] }));
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("vatsim_geteilt_setzen", expect.objectContaining({ feld: "anzeige" })));
    await act(async () => { await Promise.resolve(); });
    expect(localStorage.getItem("aeroacars.vatsim.angeheftet.geteilt.v1")).toBeNull();
    expect(localStorage.getItem("aeroacars.vatsim.anzeige.geteilt.v1")).toBeNull();
    erster.unmount();
    antwortet(st);
    render(<VatsimPanel />);
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("vatsim_geteilt_setzen", { feld: "angeheftet", wert: ["EDGG_KTG_CTR"] }));
    await waitFor(() => expect(localStorage.getItem("aeroacars.vatsim.angeheftet.geteilt.v1")).toBe("true"));
    await waitFor(() => expect(localStorage.getItem("aeroacars.vatsim.anzeige.geteilt.v1")).toBe("1"));
    // Geteilt werden nur die Farben, Wachhalten bleibt am Gerät.
    const anzeigeRuf = ipc.invoke.mock.calls.find((c) => c[0] === "vatsim_geteilt_setzen" && (c[1] as { feld: string }).feld === "anzeige")!;
    expect((anzeigeRuf[1] as { wert: object }).wert).toEqual({ vorlage: "rot", eigen: expect.any(Object), themen: [], thema: null, zeilenton: 20 });
  });
  it("R18: vom anderen Gerät kommen nur die Farben, Wachhalten und Ton bleiben je Gerät", async () => {
    localStorage.clear();
    localStorage.setItem("aeroacars.vatsim.anzeige.v2", JSON.stringify({ wach: false, ton: true }));
    antwortet(() => verbunden({ geteilt: { angeheftet: [], anzeige: { vorlage: "gedeckt", wach: true, ton: false }, gelesen: null } }));
    render(<VatsimPanel />);
    await waitFor(() => expect(JSON.parse(localStorage.getItem("aeroacars.vatsim.anzeige.v2")!).vorlage).toBe("gedeckt"));
    const a = JSON.parse(localStorage.getItem("aeroacars.vatsim.anzeige.v2")!);
    expect([a.wach, a.ton]).toEqual([false, true]);
  });
  it("R11: Lesestand des anderen Geräts zählt je Reiter mit der höheren Nummer, nur in derselben Sitzung", () => {
    const lokal = { sitzung: 7, je: { funk: 3, EDDF_TWR: 5 } };
    expect(lesestandVereint(lokal, { sitzung: 7, je: { funk: 9, EDDF_TWR: 2, EGLL_N_APP: 4 } }, 7)).toEqual({ funk: 9, EDDF_TWR: 5, EGLL_N_APP: 4 });
    expect(lesestandVereint(lokal, { sitzung: 6, je: { funk: 99 } }, 7)).toEqual({ funk: 3, EDDF_TWR: 5 });
    expect(lesestandVereint(lokal, "kaputt", 7)).toEqual({ funk: 3, EDDF_TWR: 5 });
    expect(lesestandVereint({ sitzung: 1, je: { funk: 3 } }, null, 7)).toEqual({});
  });
  it("Prüfzeile: Rufzeichen wie SimBrief, Zielabweichung im VATSIM-Flugplan", async () => {
    antwortet(() => verbunden());
    render(<VatsimPanel />);
    expect(await screen.findByText(/Rufzeichen DLH4AB = SimBrief/)).toBeInTheDocument();
    expect(await screen.findByText(/VATSIM-Flugplan: Ziel LOWW, geplant LOWS/)).toBeInTheDocument();
  });
  it("Trennen-Rückfrage: Abbrechen trennt nicht", async () => {
    antwortet(() => verbunden());
    render(<VatsimPanel />);
    fireEvent.click(await screen.findByRole("button", { name: "Trennen" }));
    expect(screen.getByText("Verbindung zu VATSIM wirklich trennen?")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Abbrechen" }));
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(ipc.invoke).not.toHaveBeenCalledWith("vatsim_trennen", undefined);
  });
  it("Neu laden holt den Feed sofort (geänderter VATSIM-Plan ohne 15-s-Warten)", async () => {
    const ich = netz.daten.pilots[0];
    const alt = ich.flight_plan.arrival;
    try {
      antwortet(() => verbunden());
      render(<VatsimPanel />);
      expect(await screen.findByText(/VATSIM-Flugplan: Ziel LOWW, geplant LOWS/)).toBeInTheDocument();
      ich.flight_plan.arrival = "LOWS";
      fireEvent.click(screen.getByRole("button", { name: "↻ Neu laden" }));
      await waitFor(() => expect(screen.queryByText(/VATSIM-Flugplan: Ziel LOWW, geplant LOWS/)).toBeNull());
    } finally {
      ich.flight_plan.arrival = alt;
    }
  });
  it("Trennen, obwohl vPilot schon getrennt hat: kein Fehler, Ziel erreicht (F8)", async () => {
    antwortet(() => verbunden());
    const normal = ipc.invoke.getMockImplementation()!;
    ipc.invoke.mockImplementation((b: string, a?: unknown) =>
      b === "vatsim_trennen" ? Promise.reject({ code: "not_connected", message: "x" }) : normal(b, a),
    );
    render(<VatsimPanel />);
    fireEvent.click(await screen.findByRole("button", { name: "Trennen" }));
    // Erst die Rückfrage (wie Handoff), dann trennen.
    expect(ipc.invoke).not.toHaveBeenCalledWith("vatsim_trennen", undefined);
    fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Trennen" }));
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("vatsim_trennen", undefined));
    expect(screen.queryByRole("alert")).toBeNull();
    expect(zielErreicht("vatsim_verbinden", { code: "already_connected" })).toBe(true);
    expect(zielErreicht("vatsim_verbinden", { code: "not_connected" })).toBe(false);
    expect(zielErreicht("vatsim_ident", { code: "not_connected" })).toBe(false);
  });
  it("IDENT: „gesendet“ nur, wenn vPilot es angenommen hat", async () => {
    antwortet(() => verbunden());
    const normal = ipc.invoke.getMockImplementation()!;
    ipc.invoke.mockImplementation((b: string, a?: unknown) =>
      b === "vatsim_ident" ? Promise.reject({ code: "not_connected", message: "x" }) : normal(b, a),
    );
    render(<VatsimPanel />);
    fireEvent.click(await screen.findByRole("button", { name: "IDENT" }));
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("vatsim_ident", undefined));
    expect(screen.queryByText("IDENT gesendet")).toBeNull();
  });
  it("Online-Zeit im Kopf ab dem Verbinden laut Backend, nicht ab dem Öffnen des Reiters", async () => {
    antwortet(() => verbunden());
    render(<VatsimPanel />);
    expect(await screen.findByText(/online 1:05/)).toBeInTheDocument();
  });
  it("Standortwarnung nur vor dem Abheben laut Flugzustand (F13)", async () => {
    const weit = { ...funkLeer, position: { ...funkLeer.position!, lat: 48.35, lon: 11.78 } };
    antwortet(() => verbunden({ funk: weit, abgehoben: false }));
    const { unmount } = render(<VatsimPanel />);
    expect(await screen.findByText(/Du stehst \d+ NM von EDDF entfernt/)).toBeInTheDocument();
    unmount();
    antwortet(() => verbunden({ funk: weit, abgehoben: true }));
    render(<VatsimPanel />);
    await screen.findByText(/Rufzeichen DLH4AB = SimBrief/);
    expect(screen.queryByText(/Du stehst/)).toBeNull();
  });
  it("Verkehr in der Nähe im Reiter Verkehr", async () => {
    antwortet(() => verbunden());
    render(<VatsimPanel />);
    fireEvent.click(await screen.findByRole("tab", { name: /Verkehr \(1\)/ }));
    expect(screen.getByText("BAW12")).toBeInTheDocument();
  });
  it("Gruppen angeglichen (Thomas 09.12.): Abgestimmtes ganz oben, nach dem Abheben der Abflug nach unten", async () => {
    const lotsen = {
      EDDF_DEL: { callsign: "EDDF_DEL", frequenz_khz: 121900, lat: 50.03, lon: 8.57 },
      EDGG_KTG_CTR: { callsign: "EDGG_KTG_CTR", frequenz_khz: 124725, lat: 50.2, lon: 8.3 },
      LOWW_TWR: { callsign: "LOWW_TWR", frequenz_khz: 119400, lat: 48.1, lon: 16.6 },
    };
    const reihenfolge = (c: HTMLElement) => [...c.querySelectorAll(".vt-gruppe")].map((g) => g.textContent);
    const funk = { ...funkLeer, com1_aktiv_khz: 124725 };
    antwortet(() => verbunden({ lotsen, funk, abgehoben: false }));
    const vorher = render(<VatsimPanel />);
    await screen.findByRole("button", { name: /^EDGG_KTG_CTR/ });
    // Ziel wie Handoff aus dem eigenen VATSIM-Plan (EDDF → LOWW im Test-Feed), nicht aus dem OFP.
    await waitFor(() => expect(reihenfolge(vorher.container)).toEqual(["Auf Frequenz und Anfragen", "Hier EDDF", "Ziel LOWW"]));
    vorher.unmount();
    antwortet(() => verbunden({ lotsen, funk: { ...funk, com1_aktiv_khz: 121500 }, abgehoben: true }));
    const nachher = render(<VatsimPanel />);
    await screen.findByRole("button", { name: /^EDGG_KTG_CTR/ });
    await waitFor(() => expect(reihenfolge(nachher.container)).toEqual(["Ziel LOWW", "Entlang der Route", "Hier EDDF"]));
  });
  it("F1 wie Handoff: Antippen der Zeile lässt „contact me“ stehen", async () => {
    const jetzt = Date.now();
    antwortet(() =>
      verbunden({
        nachrichten: [{ nr: 1, zeit_ms: jetzt, art: "privat", von: "EDDF_TWR", partner: "EDDF_TWR", text: "contact me", ausgehend: false, frequenzen_khz: [] }],
        sitzung: 41,
      }),
    );
    render(<VatsimPanel />);
    const zeile = await screen.findByRole("button", { name: /^EDDF_TWR/ });
    expect(within(zeile).getByText("RUFT DICH")).toBeInTheDocument();
    fireEvent.click(zeile);
    fireEvent.keyDown(document, { key: "Escape" });
    const danach = await screen.findByRole("button", { name: /^EDDF_TWR/ });
    expect(within(danach).getByText("RUFT DICH")).toBeInTheDocument();
    expect(within(danach).getByText("contact me")).toBeInTheDocument();
  });
  it("„contact me“ von unbekanntem Lotsen: eigene Zeile mit RUFT DICH", async () => {
    const jetzt = Date.now();
    antwortet(() =>
      verbunden({
        nachrichten: [{ nr: 1, zeit_ms: jetzt, art: "privat", von: "EDGG_KTG_CTR", partner: "EDGG_KTG_CTR", text: "Please contact me on 124.725", ausgehend: false, frequenzen_khz: [] }],
      }),
    );
    render(<VatsimPanel />);
    const zeile = await screen.findByRole("button", { name: /^EDGG_KTG_CTR/ });
    expect(within(zeile).getByText("RUFT DICH")).toBeInTheDocument();
    // X1 wie Handoff: der Wortlaut steht direkt in der Zeile.
    expect(within(zeile).getByText("Please contact me on 124.725")).toBeInTheDocument();
    expect(within(zeile).getByText("124.725")).toBeInTheDocument();
  });
  // Unter Volllast (cargo parallel) brauchte der Abruf länger als die
  // Standard-Sekunde von findBy — einmal so gerissen (19.12.2026).
  const LAST = { timeout: 5000 };
  it("Ausweichziel: neues Ziel im VATSIM-Plan nach dem Abheben wird erst nach Bestätigung übernommen", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const ich = netz.daten.pilots[0];
    const alt = ich.flight_plan.arrival;
    try {
      ich.flight_plan.arrival = "LOWS";
      antwortet(() => verbunden({ abgehoben: true }));
      render(<VatsimPanel />);
      await screen.findAllByText(/EDDF → LOWS/, {}, LAST);
      // „EDDF → LOWS“ steht schon aus dem Flug da; erst der Lotse aus dem Abruf
      // zeigt, dass das alte Ziel LOWS gelesen ist (sonst fällt der Wechsel aus).
      await screen.findAllByText(/EDDF_TWR/, {}, LAST);
      ich.flight_plan.arrival = "LOWI";
      await act(async () => { vi.advanceTimersByTime(15_000); });
      expect(await screen.findByText(/neues Ziel: LOWI \(geplant LOWS\)/, {}, LAST)).toBeInTheDocument();
      // Verwerfen: Ziel bleibt, Hinweis weg.
      fireEvent.click(screen.getByRole("button", { name: "Verwerfen" }));
      expect(screen.queryByRole("alert")).toBeNull();
      expect(document.querySelector(".vt-kopf")).toHaveTextContent("EDDF → LOWS");
      // Erneute Änderung: Übernehmen stellt Kopf und Wetter um.
      ich.flight_plan.arrival = "LOWG";
      await act(async () => { vi.advanceTimersByTime(15_000); });
      fireEvent.click(await screen.findByRole("button", { name: "Übernehmen" }, LAST));
      expect(await screen.findByText(/Ausweichziel LOWG \(geplant LOWS\)/, {}, LAST)).toBeInTheDocument();
      expect(document.querySelector(".vt-kopf")).toHaveTextContent("EDDF → LOWG");
      expect(ipc.invoke).toHaveBeenCalledWith("vatsim_metar_anfordern", { station: "LOWG" });
    } finally {
      ich.flight_plan.arrival = alt;
      vi.useRealTimers();
    }
  });
  it("Ausweichziel: am Boden vor dem Start ist eine Zieländerung ein neuer Plan, keine Rückfrage", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const ich = netz.daten.pilots[0];
    const alt = ich.flight_plan.arrival;
    try {
      ich.flight_plan.arrival = "LOWS";
      antwortet(() => verbunden({ abgehoben: false }));
      render(<VatsimPanel />);
      await screen.findAllByText(/EDDF → LOWS/);
      ich.flight_plan.arrival = "LOWI";
      await act(async () => { vi.advanceTimersByTime(15_000); });
      await act(async () => { await Promise.resolve(); });
      expect(screen.queryByText(/Als Ausweichziel übernehmen/)).toBeNull();
    } finally {
      ich.flight_plan.arrival = alt;
      vi.useRealTimers();
    }
  });
  it("Privat-Reiter lässt sich schließen und kommt mit neuer Nachricht zurück", async () => {
    const jetzt = Date.now();
    const msg = (nr: number, text: string) => ({ nr, zeit_ms: jetzt, art: "privat" as const, von: "DLH12", partner: "DLH12", text, ausgehend: false, frequenzen_khz: [] });
    let nachrichten = [msg(1, "hallo")];
    antwortet(() => verbunden({ nachrichten }));
    const ruf: { f?: () => void } = {};
    ipc.listen.mockImplementation(((_n: string, f: () => void) => { ruf.f = f; return Promise.resolve(() => undefined); }) as never);
    const { unmount } = render(<VatsimPanel />);
    fireEvent.click(await screen.findByRole("tab", { name: /DLH12/ }));
    fireEvent.click(screen.getByRole("button", { name: "Gespräch mit DLH12 schließen" }));
    expect(screen.queryByRole("tab", { name: /DLH12/ })).toBeNull();
    expect(screen.getByRole("tab", { name: "Funk" })).toHaveAttribute("aria-selected", "true");
    // Bleibt zu über den Tab-Wechsel der App.
    unmount();
    render(<VatsimPanel />);
    await screen.findByRole("tab", { name: "Funk" });
    expect(screen.queryByRole("tab", { name: /DLH12/ })).toBeNull();
    // Neue Nachricht des Partners holt den Reiter samt Verlauf zurück.
    nachrichten = [...nachrichten, msg(2, "noch da?")];
    act(() => ruf.f?.());
    fireEvent.click(await screen.findByRole("tab", { name: /DLH12/ }));
    expect(screen.getByText("hallo")).toBeInTheDocument();
    expect(screen.getByText("noch da?")).toBeInTheDocument();
  });
  it("neueste Nachricht steht oben, auch wenn eine neue dazukommt", async () => {
    const jetzt = Date.now();
    const msg = (nr: number, text: string) => ({ nr, zeit_ms: jetzt + nr, art: "funk" as const, von: "EDDF_TWR", partner: null, text, ausgehend: false, frequenzen_khz: [119900] });
    let nachrichten = [msg(1, "erste"), msg(2, "zweite")];
    antwortet(() => verbunden({ nachrichten }));
    const ruf: { f?: () => void } = {};
    ipc.listen.mockImplementation(((_n: string, f: () => void) => { ruf.f = f; return Promise.resolve(() => undefined); }) as never);
    const { container } = render(<VatsimPanel />);
    await screen.findByText("zweite");
    const texte = () => [...container.querySelectorAll(".vt-chat__liste .vt-msg")].map((e) => e.textContent ?? "");
    expect(texte()[0]).toContain("zweite");
    expect(texte()[1]).toContain("erste");
    nachrichten = [...nachrichten, msg(3, "dritte")];
    act(() => ruf.f?.());
    await screen.findByText("dritte");
    expect(texte().map((t) => ["erste", "zweite", "dritte"].find((w) => t.includes(w)))).toEqual(["dritte", "zweite", "erste"]);
  });
  it("geschlossener Reiter gilt nur in seiner Sitzung: nach Neustart von AeroACARS (Nummern ab 1) kommt die Nachricht", async () => {
    const jetzt = Date.now();
    const msg = (nr: number, text: string) => ({ nr, zeit_ms: jetzt, art: "privat" as const, von: "DLH12", partner: "DLH12", text, ausgehend: false, frequenzen_khz: [] });
    let sitzung = 1;
    let nachrichten = [msg(1, "hallo"), msg(2, "da?")];
    antwortet(() => verbunden({ nachrichten, sitzung }));
    const ruf: { f?: () => void } = {};
    ipc.listen.mockImplementation(((_n: string, f: () => void) => { ruf.f = f; return Promise.resolve(() => undefined); }) as never);
    render(<VatsimPanel />);
    fireEvent.click(await screen.findByRole("tab", { name: /DLH12/ }));
    fireEvent.click(screen.getByRole("button", { name: "Gespräch mit DLH12 schließen" }));
    expect(screen.queryByRole("tab", { name: /DLH12/ })).toBeNull();
    // AeroACARS neu gestartet: neue Sitzung, Nachricht Nr. 1 (kleiner als der Merker 2).
    sitzung = 2;
    nachrichten = [msg(1, "neu verbunden")];
    act(() => ruf.f?.());
    fireEvent.click(await screen.findByRole("tab", { name: /DLH12/ }));
    expect(screen.getByText("neu verbunden")).toBeInTheDocument();
  });
  it("neuer Lotse nach dem Verbindungsschwall wird markiert, bis man ihn antippt", async () => {
    let t0 = 1_000_000;
    vi.spyOn(Date, "now").mockImplementation(() => t0);
    let lotsen: VatsimStatus["lotsen"] = { EDDF_TWR: { callsign: "EDDF_TWR", frequenz_khz: 119900, lat: 0, lon: 0 } };
    // Verbindung seit 65 min: der Schwall zählt ab dem ersten Blick auf diese Verbindung.
    antwortet(() => frischVerbunden({ lotsen }, 1_000_000 - 65 * 60_000));
    const ruf: { f?: () => void } = {};
    ipc.listen.mockImplementation(((_n: string, f: () => void) => { ruf.f = f; return Promise.resolve(() => undefined); }) as never);
    const { container } = render(<VatsimPanel />);
    await screen.findByRole("button", { name: /^EDDF_TWR/ });
    expect(container.querySelector(".vt-zeile--neu")).toBeNull();
    t0 += 20_000;
    lotsen = { ...lotsen, EDDF_APP: { callsign: "EDDF_APP", frequenz_khz: 120800, lat: 0, lon: 0 } };
    act(() => ruf.f?.());
    await waitFor(() => expect(container.querySelector(".vt-zeile--neu")).not.toBeNull());
    fireEvent.click(container.querySelector(".vt-zeile--neu")!);
    expect(container.querySelector(".vt-zeile--neu")).toBeNull();
  });
  it("neue Station wie Handoff: nur am Abflughafen, vor dem Start, blinkt ~5 s; Rückkehr binnen 2 min ist nicht neu", async () => {
    let t0 = 3_000_000;
    vi.spyOn(Date, "now").mockImplementation(() => t0);
    let lotsen: VatsimStatus["lotsen"] = {};
    antwortet(() => frischVerbunden({ lotsen }, 3_000_000 - 65 * 60_000));
    const ruf: { f?: () => void } = {};
    ipc.listen.mockImplementation(((_n: string, f: () => void) => { ruf.f = f; return Promise.resolve(() => undefined); }) as never);
    const { container } = render(<VatsimPanel />);
    await screen.findByRole("button", { name: "Trennen" });
    t0 += 20_000;
    // Fremder Platz und Center: nicht neu. Abflughafen EDDF: neu.
    lotsen = {
      LOWW_TWR: { callsign: "LOWW_TWR", frequenz_khz: 119400, lat: 0, lon: 0 },
      EDGG_CTR: { callsign: "EDGG_CTR", frequenz_khz: 124725, lat: 0, lon: 0 },
      EDDF_DEL: { callsign: "EDDF_DEL", frequenz_khz: 121900, lat: 0, lon: 0 },
    };
    // Blink-Zeitgeber unter vorgespulter Uhr (läuft nebenher weiter, damit waitFor arbeitet).
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"], shouldAdvanceTime: true });
    try {
      act(() => ruf.f?.());
      await waitFor(() => expect(container.querySelectorAll(".vt-zeile--neu")).toHaveLength(1));
      expect(container.querySelector(".vt-zeile--neu")).toHaveTextContent("EDDF_DEL");
      // Nach etwa 5 s von selbst aus.
      act(() => { vi.advanceTimersByTime(4500); });
      expect(container.querySelector(".vt-zeile--neu")).not.toBeNull();
      act(() => { vi.advanceTimersByTime(700); });
    } finally {
      vi.useRealTimers();
    }
    expect(container.querySelector(".vt-zeile--neu")).toBeNull();
    // Kurz weg und binnen 2 min zurück: nicht neu.
    lotsen = { LOWW_TWR: lotsen.LOWW_TWR, EDGG_CTR: lotsen.EDGG_CTR };
    act(() => ruf.f?.());
    t0 += 30_000;
    lotsen = { ...lotsen, EDDF_DEL: { callsign: "EDDF_DEL", frequenz_khz: 121900, lat: 0, lon: 0 } };
    act(() => ruf.f?.());
    await screen.findByRole("button", { name: /^EDDF_DEL/ });
    expect(container.querySelector(".vt-zeile--neu")).toBeNull();
  });
  it("B2: Seite neu öffnen (Reiterwechsel) markiert die längst bekannten Stationen nicht als neu", async () => {
    let t0 = 4_000_000;
    vi.spyOn(Date, "now").mockImplementation(() => t0);
    const lotsen: VatsimStatus["lotsen"] = {
      EDDF_TWR: { callsign: "EDDF_TWR", frequenz_khz: 119900, lat: 0, lon: 0 },
      EDDF_APP: { callsign: "EDDF_APP", frequenz_khz: 120800, lat: 0, lon: 0 },
    };
    antwortet(() => frischVerbunden({ lotsen }, 4_000_000 - 65 * 60_000));
    const erst = render(<VatsimPanel />);
    await screen.findByRole("button", { name: /^EDDF_APP/ });
    erst.unmount();
    t0 += 60_000;
    const wieder = render(<VatsimPanel />);
    await screen.findByRole("button", { name: /^EDDF_APP/ });
    await new Promise((r) => setTimeout(r, 20));
    expect(wieder.container.querySelector(".vt-zeile--neu")).toBeNull();
  });
  it("N1: Station öffnet, während die Seite zu ist → beim Zurückwechseln nicht „neu“ (Handoff: nur 5 s ab Öffnen)", async () => {
    let t0 = 5_000_000;
    vi.spyOn(Date, "now").mockImplementation(() => t0);
    let lotsen: VatsimStatus["lotsen"] = { EDDF_TWR: { callsign: "EDDF_TWR", frequenz_khz: 119900, lat: 0, lon: 0 } };
    antwortet(() => frischVerbunden({ lotsen }, 5_000_000 - 65 * 60_000));
    const erst = render(<VatsimPanel />);
    await screen.findByRole("button", { name: /^EDDF_TWR/ });
    erst.unmount();
    // Seite zu: am Abflughafen öffnet Ground, 10 min später zurück.
    lotsen = { ...lotsen, EDDF_GND: { callsign: "EDDF_GND", frequenz_khz: 121800, lat: 0, lon: 0 } };
    t0 += 10 * 60_000;
    const wieder = render(<VatsimPanel />);
    await screen.findByRole("button", { name: /^EDDF_GND/ });
    await new Promise((r) => setTimeout(r, 20));
    expect(wieder.container.querySelector(".vt-zeile--neu")).toBeNull();
  });
  it("N3: Station fällt bei zuer Seite weg und kommt kurz nach dem Zurückwechseln wieder → nicht „neu“", async () => {
    let t0 = 6_000_000;
    vi.spyOn(Date, "now").mockImplementation(() => t0);
    const twr = { callsign: "EDDF_TWR", frequenz_khz: 119900, lat: 0, lon: 0 };
    const gnd = { callsign: "EDDF_GND", frequenz_khz: 121800, lat: 0, lon: 0 };
    let lotsen: VatsimStatus["lotsen"] = { EDDF_TWR: twr, EDDF_GND: gnd };
    antwortet(() => frischVerbunden({ lotsen }, 6_000_000 - 65 * 60_000));
    const ruf: { f?: () => void } = {};
    ipc.listen.mockImplementation(((_n: string, f: () => void) => { ruf.f = f; return Promise.resolve(() => undefined); }) as never);
    const erst = render(<VatsimPanel />);
    await screen.findByRole("button", { name: /^EDDF_GND/ });
    erst.unmount();
    // Seite zu: Ground fällt weg (FSD-Aussetzer).
    lotsen = { EDDF_TWR: twr };
    t0 += 30_000;
    const wieder = render(<VatsimPanel />);
    await screen.findByRole("button", { name: /^EDDF_TWR/ });
    await new Promise((r) => setTimeout(r, 20));
    // 30 s später zurück, binnen 2 min.
    t0 += 30_000;
    lotsen = { EDDF_TWR: twr, EDDF_GND: gnd };
    act(() => ruf.f?.());
    await screen.findByRole("button", { name: /^EDDF_GND/ });
    expect(wieder.container.querySelector(".vt-zeile--neu")).toBeNull();
  });
  it("im Schwall direkt nach dem Verbinden: keine NEU-Marke (F4)", async () => {
    const t0 = 2_000_000;
    vi.spyOn(Date, "now").mockImplementation(() => t0);
    let lotsen: VatsimStatus["lotsen"] = {};
    antwortet(() => frischVerbunden({ lotsen }, 2_000_000));
    const ruf: { f?: () => void } = {};
    ipc.listen.mockImplementation(((_n: string, f: () => void) => { ruf.f = f; return Promise.resolve(() => undefined); }) as never);
    const { container } = render(<VatsimPanel />);
    await screen.findByRole("button", { name: "Trennen" });
    lotsen = { EDDF_APP: { callsign: "EDDF_APP", frequenz_khz: 120800, lat: 0, lon: 0 } };
    act(() => ruf.f?.());
    await screen.findByRole("button", { name: /^EDDF_APP/ });
    expect(container.querySelector(".vt-zeile--neu")).toBeNull();
  });
});

const peBasis: PilotEarsStatus = {
  unterstuetzt: true, installiert: true, verbunden: true, api: 1, app_version: "2.1.0",
  status: { running: true, state: "running", preset: "VATSIM", presetIsCustom: false, vpilotDetected: true, latencyMs: 30 },
  pegel: { inPeak: -30, outPeak: -18, agcGainDb: 6, limiterReductionDb: 0, discordLevel: 1 },
  presets: [{ name: "VATSIM", builtIn: true }, { name: "Mein Headset", builtIn: false }],
  letzter_fehler: null, prozess_laeuft: true,
};

describe("Pilot Ears", () => {
  it("Zustände: nicht installiert, zu alt (läuft ohne Pipe), nicht verbunden, an", () => {
    expect(pilotEarsZustand({ ...peBasis, verbunden: false, installiert: false, prozess_laeuft: false })).toBe("nicht_installiert");
    expect(pilotEarsZustand({ ...peBasis, verbunden: false, prozess_laeuft: true, zu_alt: true })).toBe("zu_alt");
    // P5: kurz nach dem Start (Pipe noch zu) ist Pilot Ears 2.0 nicht „zu alt“.
    expect(pilotEarsZustand({ ...peBasis, verbunden: false, prozess_laeuft: true, zu_alt: false })).toBe("startet");
    // Pipe offen, hello scheitert wiederholt: eigener Zustand statt ewig „startet“.
    expect(pilotEarsZustand({ ...peBasis, verbunden: false, prozess_laeuft: true, zu_alt: false, antwortet_nicht: true })).toBe("antwortet_nicht");
    expect(pilotEarsZustand({ ...peBasis, verbunden: false, prozess_laeuft: false })).toBe("nicht_verbunden");
    expect(pilotEarsZustand(peBasis)).toBe("laeuft");
  });
  it("eigenes Profil: Regeln der API, gleicher Name überschreibt", () => {
    const cfg = { normalizerTargetDb: -16, limiterCeilingDb: -2, limiterReleaseMs: 60, limiterLookaheadMs: 5, pan: 0, customPresets: [] };
    expect(profilAnhaengen(cfg, "  ", ["VATSIM"])).toEqual({ fehler: "name_leer" });
    expect(profilAnhaengen(cfg, "x".repeat(41), ["VATSIM"])).toEqual({ fehler: "name_lang" });
    expect(profilAnhaengen(cfg, "vatsim", ["VATSIM"])).toEqual({ fehler: "name_vergeben" });
    const r = profilAnhaengen({ ...cfg, customPresets: [{ name: "Headset", targetDb: -20, ceilingDb: -1, releaseMs: 50, lookaheadMs: 5, pan: 0 }] }, "headset", ["VATSIM"]);
    expect(r).toEqual({ liste: [{ name: "headset", targetDb: -16, ceilingDb: -2, releaseMs: 60, lookaheadMs: 5, pan: 0 }] });
  });
  it("Schwelle linear ↔ dB", () => {
    expect(schwelleDb(0.01)).toBe(-40);
    expect(schwelleLinear(-40)).toBeCloseTo(0.01);
    expect(schwelleLinear(-200)).toBe(1e-4);
  });
  function peAntwortet(st: PilotEarsStatus) {
    ipc.invoke.mockReset();
    ipc.invoke.mockImplementation((b: string, a?: { cmd?: string }) => {
      if (b === "pilotears_status") return Promise.resolve(st);
      if (b === "pilotears_befehl" && a?.cmd === "getConfig") return Promise.resolve({ normalizerTargetDb: -18, duckEnabled: true, duckAmount: 0.75, customPresets: [] });
      if (b === "pilotears_befehl" && a?.cmd === "getDevices") return Promise.resolve({ render: [{ id: "a", name: "Headset", isDefault: true }] });
      return Promise.resolve({ ok: true });
    });
  }
  it("nicht installiert: Download-Link", async () => {
    peAntwortet({ ...peBasis, verbunden: false, installiert: false, prozess_laeuft: false });
    render(<PilotEarsSeite />);
    fireEvent.click(await screen.findByRole("button", { name: "Pilot Ears herunterladen" }));
    expect(ipc.openExternal).toHaveBeenCalledWith("https://github.com/MANFahrer-GF/PilotEars/releases/latest");
  });
  it("zu alt: Hinweis statt Start-Knopf", async () => {
    peAntwortet({ ...peBasis, verbunden: false, prozess_laeuft: true, zu_alt: true });
    render(<PilotEarsSeite />);
    expect(await screen.findByText("Pilot Ears ist zu alt")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /starten/ })).toBeNull();
  });
  it("A/B: gedrückt halten schaltet Bypass an, Loslassen wieder aus", async () => {
    peAntwortet(peBasis);
    render(<PilotEarsSeite />);
    const ab = await screen.findByRole("button", { name: /A\/B/ });
    fireEvent.pointerDown(ab);
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("pilotears_befehl", { cmd: "setBypass", args: { on: true } }));
    fireEvent.pointerUp(ab);
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("pilotears_befehl", { cmd: "setBypass", args: { on: false } }));
  });
  it("Pegelverlauf wie im Programm: glatte Kurve, läuft zwischen den Abfragen weiter", () => {
    // Quadratische Stücke durch die Mittelpunkte (ScopeView.Trace).
    expect(glattePfad([[0, 10], [10, 20], [20, 0]])).toBe("M0,10 Q10,20 15,10 L20,0");
    expect(glattePfad([])).toBe("");
    // 30 Hz, 10 Punkte Puffer: direkt nach dem Empfang steht Punkt nr−10 am Rand,
    // nach 100 ms drei Punkte weiter, nie über den neuesten hinaus.
    expect(laufende(500, 1000, 1000)).toBe(490);
    expect(laufende(500, 1000, 1100)).toBeCloseTo(493);
    expect(laufende(500, 1000, 9000)).toBe(500);
  });
  it("Pegelverlauf aus dem Backend wird gezeichnet (Fläche, Linie, Discord-Band)", async () => {
    const verlauf = Array.from({ length: 150 }, (_, i) => [-30 + (i % 10), -18, i > 100 ? 0.75 : 0] as [number, number, number]);
    peAntwortet({ ...peBasis, verlauf, verlauf_nr: 900 });
    const { container } = render(<PilotEarsSeite />);
    await waitFor(() => expect(container.querySelector(".vt-verlauf__aus")).not.toBeNull());
    expect(container.querySelector(".vt-verlauf__aus")!.getAttribute("d")).toMatch(/^M[-\d.]+,[\d.]+ Q/);
    expect(container.querySelector(".vt-verlauf__ein")!.getAttribute("d")).toMatch(/Z$/);
    expect(container.querySelectorAll(".vt-verlauf__duck").length).toBeGreaterThan(30);
    expect(screen.getByText(/letzte 5 s/)).toBeInTheDocument();
  });
  it("Ziel-Lautstärke reicht nur bis −12 dB, dort wird sie gesendet", async () => {
    peAntwortet(peBasis);
    render(<PilotEarsSeite />);
    const regler = await screen.findByRole("slider", { name: /Ziel-Lautstärke/ });
    expect([regler.getAttribute("min"), regler.getAttribute("max")]).toEqual(["-30", "-12"]);
    expect(screen.getByText(/Lauter als −12 dB würde nur abgeschnitten/)).toBeInTheDocument();
    fireEvent.change(regler, { target: { value: "-12" } });
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("pilotears_befehl", { cmd: "setConfig", args: { normalizerTargetDb: -12 } }), { timeout: 2000 });
  });
  it("älter gespeicherte −6 dB (Pilot Ears vor 2.0.7): Anzeige und Regler stehen auf −12", async () => {
    peMit(peBasis, (cmd) => (cmd === "getConfig" ? { normalizerTargetDb: -6, inputDeviceId: "q", outputDeviceId: "a" } : undefined));
    render(<PilotEarsSeite />);
    const regler = await screen.findByRole("slider", { name: /Ziel-Lautstärke/ });
    await waitFor(() => expect(regler).toHaveValue("-12"));
    expect(regler.closest("label")!.querySelector("b")!.textContent).toBe("-12 dB");
  });
  it("Profil antippen wendet es an, Testton fragt Pilot Ears", async () => {
    peAntwortet(peBasis);
    render(<PilotEarsSeite />);
    fireEvent.click(await screen.findByRole("radio", { name: /Mein Headset/ }));
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("pilotears_befehl", { cmd: "applyPreset", args: { name: "Mein Headset", custom: true } }));
    fireEvent.click(await screen.findByRole("button", { name: "Testton abspielen" }));
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("pilotears_befehl", { cmd: "playTestTone", args: {} }));
  });

  // Abgleich mit dem Fenster von Pilot Ears (Thomas 10.12.2026: Bluetooth-Headset aus und wieder an).
  const geraetWeg = { code: "device_lost", message: "audio device stopped" };
  function peMit(st: PilotEarsStatus, extra: (cmd?: string, args?: Record<string, unknown>) => unknown = () => undefined) {
    ipc.invoke.mockReset();
    ipc.invoke.mockImplementation((b: string, a?: { cmd?: string; args?: Record<string, unknown> }) => {
      if (b === "pilotears_status") return Promise.resolve(st);
      const r = b === "pilotears_befehl" ? extra(a?.cmd, a?.args) : undefined;
      if (r !== undefined) return Promise.resolve(r);
      if (a?.cmd === "getConfig") return Promise.resolve({ normalizerTargetDb: -18, inputDeviceId: "q", outputDeviceId: "a", customPresets: [{ name: "Mein Headset", targetDb: -20, ceilingDb: -1, releaseMs: 50, lookaheadMs: 5, pan: 0 }] });
      if (a?.cmd === "getDevices") return Promise.resolve({ render: [{ id: "q", name: "Quelle" }, { id: "a", name: "Headset", isDefault: true }] });
      return Promise.resolve({ ok: true });
    });
  }
  it("Stufen wie im Fenster: Gerät weg, Discord leiser, Live 3 s, wartet, Einrichtung, aus", () => {
    const cfg = { inputDeviceId: "q", outputDeviceId: "a" };
    expect(pilotEarsStufe("verbindet", false, 10, cfg)).toBe("verloren");
    expect(pilotEarsStufe("laeuft", true, 10, cfg)).toBe("geduckt");
    expect(pilotEarsStufe("laeuft", false, 2999, cfg)).toBe("live");
    expect(pilotEarsStufe("laeuft", false, 3000, cfg)).toBe("wartet");
    expect(pilotEarsStufe("laeuft", false, null, cfg)).toBe("wartet");
    expect(pilotEarsStufe("aus", false, null, { inputDeviceId: "q", outputDeviceId: "Q" })).toBe("einrichtung");
    expect(pilotEarsStufe("aus", false, null, { outputDeviceId: "a" })).toBe("einrichtung");
    expect(pilotEarsStufe("aus", false, null, cfg)).toBe("aus");
    expect(pilotEarsStufe("aus", false, null, null)).toBe("aus");
    expect([driftText(3.4), driftText(-2.6), driftText(0.2)]).toEqual(["+3", "−3", "0"]);
    expect(programmName('  "C:\\Tools\\MeinClient.EXE" ')).toBe("MeinClient");
    expect(programmName("swift")).toBe("swift");
  });
  it("Gerät weg: rote Stufe mit Versuchen; wieder da: Meldung verschwindet, obwohl das error-Ereignis stehen bleibt", async () => {
    peMit({ ...peBasis, status: { ...peBasis.status, running: false, state: "reconnecting", reconnectAttempts: 3, lastError: geraetWeg }, letzter_fehler: geraetWeg });
    const { unmount } = render(<PilotEarsSeite />);
    expect(await screen.findByText("Gerät weg · verbinde neu … (Versuch 3)")).toBeInTheDocument();
    expect(screen.getByText("Das Audiogerät ist weg, Pilot Ears verbindet neu.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /SUCHT/ })).toHaveClass("vt-power__knopf--weg");
    expect(screen.queryByText("Ein · bearbeitet den Funkton")).toBeNull();
    unmount();
    // Pilot Ears hat neu verbunden: lastError im Status ist leer, `letzter_fehler` (Backend) steht noch.
    peMit({ ...peBasis, status: { ...peBasis.status, lastError: null }, letzter_fehler: geraetWeg });
    render(<PilotEarsSeite />);
    expect(await screen.findByText(/^Ein · /)).toBeInTheDocument();
    expect(screen.queryByText("Das Audiogerät ist weg, Pilot Ears verbindet neu.")).toBeNull();
  });
  it("Geräteliste wird beim Öffnen neu gelesen; ein gewähltes, gerade fehlendes Gerät bleibt gewählt", async () => {
    let liste = [{ id: "q", name: "Quelle" }];
    peMit(peBasis, (cmd) => (cmd === "getDevices" ? { render: liste } : undefined));
    render(<PilotEarsSeite />);
    const ausgabe = (await screen.findByRole("combobox", { name: "Ausgabe an" })) as HTMLSelectElement;
    await waitFor(() => expect(ausgabe.value).toBe("a"));
    expect(ausgabe.selectedOptions[0].textContent).toBe("Gewähltes Gerät ist gerade nicht verbunden");
    liste = [{ id: "q", name: "Quelle" }, { id: "a", name: "Bose NC 700" }];   // Headset wieder an
    fireEvent.focus(ausgabe);
    await waitFor(() => expect(ausgabe.selectedOptions[0].textContent).toBe("Bose NC 700"));
  });
  it("Eigenes Profil löschen: erster Klick fragt, zweiter löscht", async () => {
    peMit(peBasis);
    render(<PilotEarsSeite />);
    const x = await screen.findByRole("button", { name: "Profil „Mein Headset“ löschen" });
    await waitFor(() => expect(x).not.toBeDisabled());
    fireEvent.click(x);
    expect(ipc.invoke).not.toHaveBeenCalledWith("pilotears_befehl", expect.objectContaining({ cmd: "setConfig" }));
    fireEvent.click(screen.getByRole("button", { name: "Profil „Mein Headset“ löschen" }));
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("pilotears_befehl", { cmd: "setConfig", args: { customPresets: [] } }));
  });
  it("Pilot Ears 2.0.3: Discord, Signal (auch aus) und Diagnose aus getStatus", async () => {
    const details = {
      discord: { found: true, deviceNames: "Kopfhörer (Bose)", sessions: 1, ducking: false, seenApps: "Discord, msedge" },
      sourceSignal: true, sourcePeakDb: -12,
      engine: { inputFormat: "48000 Hz · 2 ch · 32 bit", outputFormat: "48000 Hz · 2 ch", bufferedMs: 61.4, targetMs: 60, driftPpm: -3.2, underruns: 0 },
    };
    peMit(peBasis, (cmd) => (cmd === "getStatus" ? { running: true, state: "running", details } : undefined));
    render(<PilotEarsSeite />);
    expect(await screen.findByText(/Discord gefunden auf Kopfhörer \(Bose\)/)).toBeInTheDocument();
    expect(screen.getByText("Apps mit Ton: Discord, msedge")).toBeInTheDocument();
    expect(screen.getByText("Funk kommt an")).toBeInTheDocument();
    expect(screen.getByText("Diagnose: 48000 Hz · 2 ch · 32 bit → 48000 Hz · 2 ch · Zwischenpuffer 61 ms (Ziel 60) · Taktabweichung −3 ppm · Aussetzer 0")).toBeInTheDocument();
    expect(screen.queryByText(/ab Pilot Ears 2.0.3/)).toBeNull();
  });
  it("Pilot Ears 2.0.3 ausgeschaltet: Signal aus dem Endpunkt, Diagnose läuft nicht", async () => {
    const details = { discord: { found: false, deviceNames: "", sessions: 0, ducking: false, seenApps: "" }, sourceSignal: false, sourcePeakDb: -120, engine: null };
    peMit({ ...peBasis, status: { ...peBasis.status, running: false, state: "off" } }, (cmd) => (cmd === "getStatus" ? { running: false, state: "off", details } : undefined));
    render(<PilotEarsSeite />);
    expect(await screen.findByText(/Discord noch nicht gefunden/)).toBeInTheDocument();
    expect(screen.getByText("Gerade Stille. Zum Prüfen in vPilot etwas abspielen.")).toBeInTheDocument();
    expect(screen.getByText("Diagnose: läuft nicht.")).toBeInTheDocument();
    expect(screen.getByText("Aus · Funkton geht unbearbeitet durch")).toBeInTheDocument();
  });
  it("Update (Thomas 11.12.2026): bereites Update mit „Jetzt aktualisieren“, alte Versionen als veraltet", async () => {
    expect(pilotEarsVeraltet("2.0.5")).toBe(true);
    expect(pilotEarsVeraltet("2.0.5+4cd7fd4")).toBe(true);
    expect(pilotEarsVeraltet("1.9.9")).toBe(true);
    expect(pilotEarsVeraltet("2.0.6")).toBe(false);
    expect(pilotEarsVeraltet("2.1.0")).toBe(false);
    expect(pilotEarsVeraltet("10.0.0")).toBe(false);
    expect(pilotEarsVeraltet(null)).toBe(false);
    expect(pilotEarsVeraltet("unbekannt")).toBe(false);

    // 2.0.6 mit bereitem Update: Knopf schickt showWindow mit update:true
    const details = { discord: { found: true, deviceNames: "Headset", sessions: 1, ducking: false, seenApps: "Discord" }, sourceSignal: true, sourcePeakDb: -20, engine: null, update: { version: "2.0.7" } };
    peMit({ ...peBasis, app_version: "2.0.6" }, (cmd) => (cmd === "getStatus" ? { running: true, state: "running", details } : cmd === "showWindow" ? { ok: true, updating: true } : undefined));
    const { unmount } = render(<PilotEarsSeite />);
    expect(await screen.findByText("Update 2.0.7 bereit")).toBeInTheDocument();
    expect(screen.queryByText("Veraltet")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Jetzt aktualisieren" }));
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("pilotears_befehl", { cmd: "showWindow", args: { update: true } }));
    expect(await screen.findByText(/installiert das Update und startet neu/)).toBeInTheDocument();
    unmount();

    // 2.0.6 ohne Update: nichts davon
    peMit({ ...peBasis, app_version: "2.0.6" }, (cmd) => (cmd === "getStatus" ? { running: true, state: "running", details: { ...details, update: null } } : undefined));
    const zwei = render(<PilotEarsSeite />);
    expect(await screen.findByText("Pilot Ears 2.0.6")).toBeInTheDocument();
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("pilotears_befehl", { cmd: "getStatus", args: {} }));
    expect(screen.queryByRole("button", { name: "Jetzt aktualisieren" })).toBeNull();
    expect(screen.queryByText("Veraltet")).toBeNull();
    zwei.unmount();

    // 2.0.5 meldet kein Update: veraltet, derselbe Knopf öffnet sein Fenster mit dem Update-Knopf
    peMit({ ...peBasis, app_version: "2.0.5" }, (cmd) => (cmd === "getStatus" ? { running: true, state: "running", details: { discord: details.discord, sourceSignal: true, sourcePeakDb: -20, engine: null } } : undefined));
    render(<PilotEarsSeite />);
    expect(await screen.findByText("Veraltet")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Jetzt aktualisieren" }));
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("pilotears_befehl", { cmd: "showWindow", args: { update: true } }));
    expect(await screen.findByText(/Update bereit – neu starten/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /Herunterladen/ }));
    expect(ipc.openExternal).toHaveBeenCalledWith("https://github.com/MANFahrer-GF/PilotEars/releases/latest");
  });
  it("kompakte Seite (Thomas 11.12.2026): kein Discord-Gerätefeld, Senden als eigene Karte, aus heißt der Knopf START", async () => {
    const details = { discord: { found: true, deviceNames: "Hörer (Jabra), Lautsprecher (Realtek)", sessions: 2, ducking: false, seenApps: "Discord" }, sourceSignal: false, sourcePeakDb: -120, engine: null };
    peMit({ ...peBasis, status: { ...peBasis.status, running: false, state: "off" } }, (cmd) => (cmd === "getStatus" ? { running: false, state: "off", details } : undefined));
    const { container } = render(<PilotEarsSeite />);
    expect(await screen.findByText(/Discord gefunden auf Hörer \(Jabra\), Lautsprecher \(Realtek\)/)).toBeInTheDocument();
    // Seit Pilot Ears 2.0.5 wird Discord auf jedem Gerät leiser: die Gerätewahl hatte keine Wirkung mehr.
    expect(screen.queryByText("Discord-Ausgabe")).toBeNull();
    expect(screen.getAllByRole("combobox")).toHaveLength(2);   // nur Funkquelle und Ausgabe
    const karten = [...container.querySelectorAll(".vt-pe__unten > section")].map((k) => k.querySelector("h3")?.textContent ?? "");
    expect(karten).toHaveLength(4);
    expect(karten[1]).toMatch(/^Discord leiser beim Funk/);
    expect(karten[2]).toMatch(/^Auch beim Senden/);
    expect(screen.getByRole("button", { name: "START" })).toBeInTheDocument();
    expect(screen.queryByText("AUS")).toBeNull();
  });
  it("Pilot Ears 2.0.4: Discord beim Senden – Schalter, Stärke, Taste zuweisen/abbrechen/entfernen, Anzeige „sendet“", async () => {
    const tt = (k: string, o?: Record<string, unknown>) => `${k}${o ? JSON.stringify(o) : ""}`;
    expect(pttTastenText(tt, { binding: "key:124", kind: "key", code: 124, keyName: "F13", pressed: true })).toBe('vatsim.pilotears.ptt_taste_sendet{"name":"F13"}');
    expect(pttTastenText(tt, { binding: "mouse:5", kind: "mouse", code: 5 })).toBe('vatsim.pilotears.ptt_taste{"name":"vatsim.pilotears.ptt_maus{\\"n\\":4}"}');
    expect(pttTastenText(tt, { binding: "joy:x:3", kind: "joystick", code: 3, device: "Yoke", button: 4 })).toContain('Yoke');
    expect(pttTastenText(tt, { binding: "key:124", capturing: true })).toBe("vatsim.pilotears.ptt_warte");
    expect(pttTastenText(tt, null)).toBe("vatsim.pilotears.ptt_keine");

    let ptt: Record<string, unknown> = { binding: "joy:6f1d2b60-d5a0-11cf-bfc7-444553540000:3", kind: "joystick", code: 3, device: "Honeycomb Alpha", button: 4, pressed: true, capturing: false };
    const details = () => ({ discord: { found: true, deviceNames: "Headset", sessions: 1, ducking: true, seenApps: "Discord" }, sourceSignal: false, sourcePeakDb: -120, engine: null, ptt });
    peMit(peBasis, (cmd, args) => {
      if (cmd === "getStatus") return { running: true, state: "running", details: details() };
      if (cmd === "getConfig") return { inputDeviceId: "q", outputDeviceId: "a", pttDuckEnabled: true, pttDuckAmount: 1, pttBinding: ptt.binding, customPresets: [] };
      if (cmd === "setConfig") {
        if (args?.pttBinding === "capture") ptt = { ...ptt, capturing: true };
        else if (args && "pttBinding" in args) ptt = { ...ptt, binding: args.pttBinding, capturing: false };
        return { inputDeviceId: "q", outputDeviceId: "a", pttDuckEnabled: true, pttDuckAmount: 1, pttBinding: ptt.binding, customPresets: [] };
      }
      return undefined;
    });
    render(<PilotEarsSeite />);
    expect(await screen.findByText("Honeycomb Alpha · Knopf 4 · sendet")).toBeInTheDocument();
    expect(screen.getByText("stumm")).toBeInTheDocument();   // 100 % = Discord stumm (Thomas: „aus“ las sich wie Funktion aus)
    expect(screen.getByRole("switch", { name: "Auch beim Senden" })).toHaveAttribute("aria-checked", "true");
    expect(screen.getByText(/Push to Mute/)).toBeInTheDocument();   // Anleitung für Discord

    fireEvent.click(screen.getByRole("button", { name: "Ändern" }));
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("pilotears_befehl", { cmd: "setConfig", args: { pttBinding: "capture" } }));
    expect(await screen.findByText("Jetzt Taste drücken …", {}, { timeout: 3000 })).toBeInTheDocument();
    // Abbrechen setzt die alte Taste ausdrücklich (beendet das Zuweisen in Pilot Ears)
    fireEvent.click(screen.getByRole("button", { name: "Abbrechen" }));
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("pilotears_befehl", { cmd: "setConfig", args: { pttBinding: "joy:6f1d2b60-d5a0-11cf-bfc7-444553540000:3" } }));
    const weg = await screen.findByRole("button", { name: "Sprechtaste entfernen" }, { timeout: 3000 });
    await waitFor(() => expect(weg).toBeEnabled(), { timeout: 3000 });   // nach dem nächsten Status (1 s)
    fireEvent.click(weg);
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("pilotears_befehl", { cmd: "setConfig", args: { pttBinding: null } }));
  });
  it("Pilot Ears vor 2.0.4 (getConfig ohne pttDuckEnabled): Hinweis statt Bedienelementen, Anleitung bleibt", async () => {
    peMit(peBasis, (cmd) => (cmd === "getStatus" ? { running: true, state: "running", details: { discord: { found: true, deviceNames: "H", sessions: 1, ducking: false, seenApps: "" }, sourceSignal: false, sourcePeakDb: -120, engine: null } } : undefined));
    render(<PilotEarsSeite />);
    expect(await screen.findByText(/ab Pilot Ears 2.0.4/)).toBeInTheDocument();
    expect(screen.queryByRole("switch", { name: "Auch beim Senden" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Taste zuweisen" })).toBeNull();
    expect(screen.getByText(/Push to Mute/)).toBeInTheDocument();
  });
  it("Pilot Ears vor 2.0.3 (getStatus ohne details): Hinweis statt leerer Zeilen", async () => {
    peMit(peBasis, (cmd) => (cmd === "getStatus" ? { running: true, state: "running" } : undefined));
    render(<PilotEarsSeite />);
    expect(await screen.findByText(/gibt es ab Pilot Ears 2.0.3/)).toBeInTheDocument();
    expect(screen.queryByText(/^Diagnose/)).toBeNull();
  });
});

describe("Einstellungen › VATSIM und Pilot Ears", () => {
  it("Laden scheitert: Hinweis statt leerer Fläche", async () => {
    ipc.invoke.mockReset();
    let statusAufrufe = 0;
    ipc.invoke.mockImplementation((b: string) => {
      if (b === "paket_info") return Promise.resolve({ faehigkeiten: ["vatsim-1"] });
      // Erste Abfrage (Verfügbarkeit) gelingt, das eigentliche Laden scheitert.
      if (b === "vatsim_status") return ++statusAufrufe === 1 ? Promise.resolve(status()) : Promise.reject(new Error("weg"));
      return Promise.resolve(null);
    });
    render(<VatsimEinstellungen teil="menue" />);
    expect((await screen.findByRole("alert")).textContent).toMatch(/ließen sich gerade nicht laden/);
  });

  it("nur mit Fähigkeit vatsim-1: Autostart-Schalter rufen den Client", async () => {
    ipc.invoke.mockReset();
    ipc.invoke.mockImplementation((b: string, a?: { cmd?: string }) => {
      if (b === "paket_info") return Promise.resolve({ faehigkeiten: ["vatsim-1"] });
      if (b === "vatsim_status") return Promise.resolve(status());
      if (b === "pilotears_status") return Promise.resolve(peBasis);
      if (a?.cmd === "getConfig") return Promise.resolve({ autoEngageOnVPilot: false, startWithWindows: true });
      return Promise.resolve(null);
    });
    render(<VatsimEinstellungen />);
    fireEvent.click(await screen.findByRole("checkbox", { name: /vPilot mit AeroACARS starten/ }));
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("vatsim_autostart_setzen", { programm: "vpilot", an: true }));
    fireEvent.click(await screen.findByRole("checkbox", { name: /Einschalten, sobald vPilot läuft/ }));
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("pilotears_befehl", { cmd: "setConfig", args: { autoEngageOnVPilot: true } }));
    expect(screen.getByRole("checkbox", { name: /Pilot Ears mit Windows starten/ })).toBeChecked();
  });
  it("Weitere Funk-Programme wie im Fenster: hinzufügen ohne Pfad und .exe, entfernen", async () => {
    ipc.invoke.mockReset();
    ipc.invoke.mockImplementation((b: string, a?: { cmd?: string }) => {
      if (b === "paket_info") return Promise.resolve({ faehigkeiten: ["vatsim-1"] });
      if (b === "vatsim_status") return Promise.resolve(status());
      if (b === "pilotears_status") return Promise.resolve(peBasis);
      if (a?.cmd === "getConfig") return Promise.resolve({ autoEngageOnVPilot: true, extraClientPrograms: ["Alt"] });
      return Promise.resolve(null);
    });
    render(<VatsimEinstellungen />);
    const feld = await screen.findByPlaceholderText("Name der .exe");
    fireEvent.change(feld, { target: { value: "C:\\Tools\\" + "x".repeat(65) + ".exe" } });
    expect(screen.getByRole("button", { name: "Hinzufügen" })).toBeDisabled();   // Name > 64 Zeichen
    fireEvent.change(feld, { target: { value: "C:\\Tools\\MeinClient.exe" } });
    fireEvent.click(screen.getByRole("button", { name: "Hinzufügen" }));
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("pilotears_befehl", { cmd: "setConfig", args: { extraClientPrograms: ["Alt", "MeinClient"] } }));
    fireEvent.click(screen.getByRole("button", { name: "Alt entfernen" }));
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("pilotears_befehl", { cmd: "setConfig", args: { extraClientPrograms: [] } }));
  });
  it("R18 Farbthemen: Farbe ändern macht eine eigene Kopie, Thema speichern, wählen, löschen; geht an AeroACARS", async () => {
    localStorage.clear();
    ipc.invoke.mockReset();
    ipc.invoke.mockImplementation((b: string) => {
      if (b === "paket_info") return Promise.resolve({ faehigkeiten: ["vatsim-1"] });
      if (b === "vatsim_status") return Promise.resolve(status());
      if (b === "pilotears_status") return Promise.resolve(peBasis);
      return Promise.resolve(null);
    });
    render(<VatsimEinstellungen />);
    const auswahl = (await screen.findByRole("combobox", { name: "Farben der Lotsen" })) as HTMLSelectElement;
    fireEvent.change(auswahl, { target: { value: "rot" } });
    expect(auswahl.value).toBe("rot");
    fireEvent.input(screen.getByLabelText("Turm"), { target: { value: "#123456" } });
    expect(auswahl.value).toBe("eigen");
    fireEvent.change(screen.getByRole("textbox", { name: "Name für eigenes Thema" }), { target: { value: "Nacht" } });
    fireEvent.click(screen.getByRole("button", { name: "Als Thema speichern" }));
    expect(auswahl.value).toBe("thema:Nacht");
    expect(screen.getByRole("option", { name: "★ Nacht" })).toBeInTheDocument();
    await waitFor(() =>
      expect(ipc.invoke).toHaveBeenCalledWith("vatsim_geteilt_setzen", expect.objectContaining({ feld: "anzeige", wert: expect.objectContaining({ thema: "Nacht" }) })),
    );
    fireEvent.change(auswahl, { target: { value: "standard" } });
    fireEvent.change(auswahl, { target: { value: "thema:Nacht" } });
    expect((screen.getByLabelText("Turm") as HTMLInputElement).value).toBe("#123456");
    fireEvent.click(screen.getByRole("button", { name: "Thema löschen" }));
    expect(auswahl.value).toBe("standard");
    expect(screen.queryByRole("option", { name: "★ Nacht" })).toBeNull();
    fireEvent.change(screen.getByRole("slider", { name: "Zeilenton" }), { target: { value: "30" } });
    expect(JSON.parse(localStorage.getItem("aeroacars.vatsim.anzeige.v2")!).zeilenton).toBe(30);
  });
  it("ohne Fähigkeit: nichts", async () => {
    ipc.invoke.mockReset();
    ipc.invoke.mockImplementation((b: string) => Promise.resolve(b === "paket_info" ? { faehigkeiten: [] } : status()));
    const { container } = render(<VatsimEinstellungen />);
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("paket_info"));
    expect(container.textContent).toBe("");
  });
});

describe("Advisory/CTAF-Knöpfe (Thomas 11.12.2026)", () => {
  let abrufe: string[] = [];
  afterEach(() => { cleanup(); ctafVergessen(); vi.unstubAllGlobals(); });
  /** live.kant.ovh/api/oeffentlich/ctaf; `null` = Server nicht erreichbar. */
  const server = (plaetze: Record<string, number | null> | null, status = 200) => {
    abrufe = [];
    vi.stubGlobal("fetch", vi.fn((url: string) => {
      abrufe.push(url);
      if (!plaetze) return Promise.reject(new TypeError("Failed to fetch"));
      const body = { plaetze: Object.fromEntries(Object.entries(plaetze).map(([k, v]) => [k, { khz: v, quelle: v ? "vatsim" : null, station: null }])) };
      return Promise.resolve(new Response(JSON.stringify(body), { status }));
    }));
  };
  const leer = () => Promise.resolve();

  it("USA: CTAF online abgefragt (ein Abruf für beide Plätze); Klick setzt COM1 aktiv; die eingestellte leuchtet", async () => {
    server({ KSEZ: 123000, KJFK: 119100 });
    const funk = vi.fn(leer);
    render(<OhneLotsen f={{ ...funkLeer, com1_aktiv_khz: 119100 }} funk={funk} busy={false} abflug="KSEZ" ziel="kjfk" />);
    const sez = await screen.findByText("123.000");
    expect(abrufe).toEqual([`${CTAF_URL}?icao=KSEZ%2CKJFK`]);
    const jfk = screen.getByText("119.100").closest("button")!;
    expect(jfk).toHaveClass("vt-frei__knopf--an");
    expect(screen.getByText("122.800").closest("button")).not.toHaveClass("vt-frei__knopf--an");
    fireEvent.click(sez.closest("button")!);
    expect(funk).toHaveBeenCalledWith({ art: "aktiv", com: 1, khz: 123000 });
    fireEvent.click(screen.getByText("ADVISORY").closest("button")!);
    expect(funk).toHaveBeenCalledWith({ art: "aktiv", com: 1, khz: ADVISORY_KHZ });
  });

  it("CTAF gleich 122.800, keine CTAF oder nicht abrufbar: nur ADVISORY, kein doppelter Knopf (Thomas 12.12.2026)", async () => {
    // Europa: Server sagt „keine CTAF“; außerhalb des Funkbands zählt nicht
    server({ EDDF: null, EGLL: 5 });
    const eu = render(<OhneLotsen f={funkLeer} funk={vi.fn(leer)} busy={false} abflug="EDDF" ziel="EGLL" />);
    await waitFor(() => expect(abrufe).toHaveLength(1));
    await new Promise((r) => setTimeout(r, 0));
    expect(screen.getAllByRole("button").map((k) => k.textContent)).toEqual(["ADVISORY122.800"]);
    eu.unmount();
    ctafVergessen();
    // CTAF des Platzes ist selbst 122.800: ausblenden; ein abweichender Platz bleibt
    server({ KSEZ: 122800, KJFK: 119100 });
    render(<OhneLotsen f={funkLeer} funk={vi.fn(leer)} busy={false} abflug="KSEZ" ziel="KJFK" />);
    await screen.findByText("119.100");
    expect(screen.getAllByRole("button").map((k) => k.textContent)).toEqual(["ADVISORY122.800", "CTAFKJFK119.100"]);
    expect(screen.getAllByText("122.800")).toHaveLength(1);
  });

  it("Server nicht erreichbar oder Fehler: nur ADVISORY, beim nächsten Mal neu gefragt", async () => {
    server(null);
    const { unmount } = render(<OhneLotsen f={funkLeer} funk={vi.fn(leer)} busy={false} abflug="KSEZ" ziel={null} />);
    await waitFor(() => expect(abrufe).toHaveLength(1));
    await new Promise((r) => setTimeout(r, 0));
    expect(screen.getAllByRole("button")).toHaveLength(1);
    unmount();
    server({ KSEZ: 123000 });
    render(<OhneLotsen f={funkLeer} funk={vi.fn(leer)} busy={false} abflug="KSEZ" ziel={null} />);
    expect(await screen.findByText("123.000")).toBeInTheDocument();
  });

  it("gleicher Platz nur einmal; ohne Simulator-Funk (X-Plane) gesperrt mit Hinweis", async () => {
    server({ KSEZ: 123000 });
    render(<OhneLotsen f={{ ...funkLeer, verfuegbar: false }} funk={vi.fn(leer)} busy={false} abflug="KSEZ" ziel="ksez" />);
    await waitFor(() => expect(abrufe).toEqual([`${CTAF_URL}?icao=KSEZ`]));
    await screen.findByText("123.000");
    const knoepfe = screen.getAllByRole("button");
    expect(knoepfe).toHaveLength(2);
    for (const k of knoepfe) expect(k).toBeDisabled();
    expect(knoepfe[0]).toHaveAttribute("title", "Frequenz 122.800 bitte im Simulator von Hand einstellen.");
  });
});

describe("Zusatzprogramme in der Menüleiste", () => {
  const basis = {
    tab: "flug" as const, setTab: () => undefined, collapsed: false, onToggleCollapsed: () => undefined, cpdlcEnabled: false, cpdlcPendingCount: 0,
    onCpdlcOpen: () => undefined, chatAn: false, chatUngelesen: 0, onChatOpen: () => undefined, unreadNews: 0, hasActiveFlight: false,
    phpvmsConnected: true, simConnected: true, simConnecting: false, simLabel: "MSFS 2024",
  };
  function einstellungenMit(st: Partial<VatsimStatus> = {}) {
    ipc.invoke.mockReset();
    ipc.invoke.mockImplementation((b: string) => {
      if (b === "paket_info") return Promise.resolve({ faehigkeiten: ["vatsim-1"] });
      if (b === "vatsim_status") return Promise.resolve(status(st));
      if (b === "pilotears_status") return Promise.resolve(peBasis);
      return Promise.resolve(null);
    });
  }

  it("ohne Eintrag sind beide sichtbar (bisheriges Verhalten), kaputter Eintrag ebenso", () => {
    expect(menueLesen()).toEqual({ vatsim: true, pilotears: true });
    localStorage.setItem(MENUE_KEY, "{kaputt");
    expect(menueLesen()).toEqual({ vatsim: true, pilotears: true });
    localStorage.setItem(MENUE_KEY, JSON.stringify({ pilotears: false }));
    expect(menueLesen()).toEqual({ vatsim: true, pilotears: false });
  });

  it("Reiter einzeln: Pilot Ears aus, VATSIM bleibt; offener Reiter fällt auf Flug", () => {
    render(<Sidebar {...basis} vatsimAn={true} pilotearsAn={false} />);
    expect(screen.getByRole("button", { name: "VATSIM" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Pilot Ears" })).toBeNull();
    expect(erlaubterReiter("pilotears", false, true, false)).toBe("flug");
    expect(erlaubterReiter("vatsim", false, true, false)).toBe("vatsim");
    expect(erlaubterReiter("vatsim", false, false, true)).toBe("flug");
    expect(erlaubterReiter("pilotears", false, false, true)).toBe("pilotears");
  });

  it("Einstellungen: Ausblenden speichert je Gerät, nimmt den Autostart zurück und blendet den Abschnitt aus", async () => {
    einstellungenMit({ vpilot_autostart: true, pilotears_autostart: true });
    render(<VatsimEinstellungen />);
    const vatsim = await screen.findByRole("checkbox", { name: /VATSIM \(vPilot-Plugin\) im Menü zeigen/ });
    expect(vatsim).toBeChecked();
    expect(screen.getByRole("heading", { name: "Pilot Ears" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("checkbox", { name: /Pilot Ears im Menü zeigen/ }));
    expect(JSON.parse(localStorage.getItem(MENUE_KEY) ?? "{}")).toEqual({ vatsim: true, pilotears: false });
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("vatsim_autostart_setzen", { programm: "pilotears", an: false }));
    expect(ipc.invoke).not.toHaveBeenCalledWith("vatsim_autostart_setzen", { programm: "vpilot", an: false });
    await waitFor(() => expect(screen.queryByRole("heading", { name: "Pilot Ears" })).toBeNull());
    expect(screen.getByRole("heading", { name: "VATSIM" })).toBeInTheDocument();
  });

  it("Einblenden startet nichts von selbst", async () => {
    localStorage.setItem(MENUE_KEY, JSON.stringify({ vatsim: false, pilotears: true }));
    einstellungenMit({ vpilot_autostart: false });
    render(<VatsimEinstellungen />);
    const vatsim = await screen.findByRole("checkbox", { name: /VATSIM \(vPilot-Plugin\) im Menü zeigen/ });
    expect(vatsim).not.toBeChecked();
    expect(screen.queryByRole("heading", { name: "VATSIM" })).toBeNull();
    fireEvent.click(vatsim);
    expect(await screen.findByRole("heading", { name: "VATSIM" })).toBeInTheDocument();
    expect(ipc.invoke).not.toHaveBeenCalledWith("vatsim_autostart_setzen", expect.anything());
  });

  it("Assistent-Teile: „menue“ nur die Schalter, „programme“ ohne sie", async () => {
    einstellungenMit();
    const { unmount } = render(<VatsimEinstellungen teil="menue" />);
    expect(await screen.findByTestId("menue-programme")).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "VATSIM" })).toBeNull();
    expect(screen.queryByRole("heading", { name: "Pilot Ears" })).toBeNull();
    unmount();
    render(<VatsimEinstellungen teil="programme" />);
    expect(await screen.findByRole("heading", { name: "VATSIM" })).toBeInTheDocument();
    expect(screen.queryByTestId("menue-programme")).toBeNull();
  });

  it("Anleitung öffnet die Seite zu den Zusatzprogrammen", async () => {
    einstellungenMit();
    render(<VatsimEinstellungen teil="menue" />);
    fireEvent.click(await screen.findByRole("button", { name: /Was machen die Programme/ }));
    expect(ipc.openExternal).toHaveBeenCalledWith(ANLEITUNG_ZUSATZPROGRAMME);
  });
});
