// VATSIM-Seite und Pilot Ears (vPilot-Brücke): Hilfsfunktionen, Startzustände,
// Verbinden als Pilot/Shared Cockpit/Observer, Funkleiste, Lotsenliste,
// Prüfzeile, Pilot-Ears-Seite und Einstellungen.
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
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
  fetchVatsimData: () => Promise.resolve(netz.daten),
  loadVatSpy: () => Promise.resolve({ airports: new Map([["EDDF", [8.5706, 50.0333]]]), prefixToBoundary: new Map() }),
}));
import {
  VatsimPanel, anMichGerichtet, eingriffUebernommen, frequenzAusEingabe, frequenzGueltig, frequenzText,
  squawkAusEingabe, type VatsimFunk, type VatsimStatus,
  zielErreicht,
} from "./VatsimPanel";
import { FARBENBLIND, farbVariablen, ANZEIGE_STANDARD } from "../lib/vatsimEinstellungen";
import { Sidebar, erlaubterReiter } from "./Sidebar";
import { vatsimVerfuegbar } from "../lib/vatsimVerfuegbar";
import { eigenerPilot, nurHoeren, sharedMit, verkehrInDerNaehe } from "../lib/vatsimNetz";
import { rufzeichenOk } from "./vatsim/VerbindenMaske";
import {
  PilotEarsSeite, pilotEarsZustand, profilAnhaengen, schwelleDb, schwelleLinear, type PilotEarsStatus,
} from "./PilotEarsSeite";
import { VatsimEinstellungen } from "./vatsim/VatsimEinstellungen";

afterEach(() => {
  vi.restoreAllMocks();
  localStorage.clear();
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
  });
  it("Verkehr um die Sim-Position, auch ohne eigenen Feed-Eintrag (F14, F16)", () => {
    const p = (callsign: string, lat: number) => ({ callsign, latitude: lat, longitude: 8, altitude: 0, groundspeed: 0, heading: 0, flight_plan: null });
    expect(verkehrInDerNaehe([p("NAH", 50.1)], "DLH4AB", 20, 30, { lat: 50, lon: 8 }).map((v) => v.callsign)).toEqual(["NAH"]);
    expect(verkehrInDerNaehe([p("NAH", 50.1)], "DLH4AB", 20)).toEqual([]);
    expect(verkehrInDerNaehe([p("WEIT", 51)], "DLH4AB", 20, 30, { lat: 50, lon: 8 })).toEqual([]);
  });
  it("Farbschema: Standard ohne Variablen, Vorlage und eigene Farben gesetzt, Unsinn verworfen", () => {
    expect(farbVariablen(ANZEIGE_STANDARD)).toEqual({});
    expect(farbVariablen({ ...ANZEIGE_STANDARD, vorlage: "farbenblind" })["--vatsim-farbe-twr"]).toBe("#D55E00");
    const eigen = farbVariablen({ ...ANZEIGE_STANDARD, vorlage: "eigen", eigen: { ...FARBENBLIND, twr: "#123456", ctr: "rot" } });
    expect(eigen["--vatsim-farbe-twr"]).toBe("#123456");
    expect(eigen["--vatsim-farbe-ctr"]).toBeUndefined();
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
    vorschlag: { rufzeichen: "DLH4AB", typ: "A320", selcal: null, flugzeug: null, simbrief_rufzeichen: "DLH4AB", flugnummer: "DLH5364", zuletzt: null },
    sitzung: 1, auto_wetter: true, flughaefen: ["EDDF", "LOWS"], abflug: "EDDF", ziel: "LOWS", abgehoben: false, funk: funkLeer,
    vpilot_autostart: false, pilotears_autostart: true, ...teil,
  };
}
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
  it("Tastenfeld über die COM1-Kachel: 23725 auf Standby", async () => {
    antwortet(() => verbunden());
    render(<VatsimPanel />);
    fireEvent.click(await screen.findByRole("button", { name: "COM1 einstellen" }));
    const dialog = screen.getByRole("dialog", { name: "COM1 einstellen" });
    for (const z of ["2", "3", "7", "2", "5"]) fireEvent.click(within(dialog).getByRole("button", { name: z }));
    expect(within(dialog).getByText("123.725")).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole("button", { name: "Auf Standby" }));
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("vatsim_funk", { eingriff: { art: "standby", com: 1, khz: 123725 } }));
    expect(screen.queryByRole("dialog")).toBeNull();
  });
  it("Lotse antippen öffnet das Menü, STBY 1 setzt die Frequenz", async () => {
    antwortet(() => verbunden());
    render(<VatsimPanel />);
    fireEvent.click(await screen.findByRole("button", { name: /^EDDF_TWR/ }));
    fireEvent.click(within(screen.getByRole("dialog", { name: "EDDF_TWR" })).getByRole("button", { name: "STBY 1" }));
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("vatsim_funk", { eingriff: { art: "standby", com: 1, khz: 119900 } }));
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
    expect(await screen.findByText("Max Muster")).toBeInTheDocument();
    expect(screen.getByText("C1")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Anheften" }));
    expect(screen.getByRole("button", { name: "Lösen" })).toBeInTheDocument();
    expect(JSON.parse(localStorage.getItem("aeroacars.vatsim.angeheftet.v1")!)).toEqual(["EDDF_TWR"]);
    expect(screen.getByText("Angeheftet")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Nachricht" }));
    expect(screen.getByRole("tab", { name: "EDDF_TWR" })).toHaveAttribute("aria-selected", "true");
  });
  it("Prüfzeile: Rufzeichen wie SimBrief, Zielabweichung im VATSIM-Flugplan", async () => {
    antwortet(() => verbunden());
    render(<VatsimPanel />);
    expect(await screen.findByText(/Rufzeichen DLH4AB = SimBrief/)).toBeInTheDocument();
    expect(await screen.findByText(/VATSIM-Flugplan: Ziel LOWW, geplant LOWS/)).toBeInTheDocument();
  });
  it("Trennen, obwohl vPilot schon getrennt hat: kein Fehler, Ziel erreicht (F8)", async () => {
    antwortet(() => verbunden());
    const normal = ipc.invoke.getMockImplementation()!;
    ipc.invoke.mockImplementation((b: string, a?: unknown) =>
      b === "vatsim_trennen" ? Promise.reject({ code: "not_connected", message: "x" }) : normal(b, a),
    );
    render(<VatsimPanel />);
    fireEvent.click(await screen.findByRole("button", { name: "Trennen" }));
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
    expect(within(zeile).getByText("124.725")).toBeInTheDocument();
  });
  it("neuer Lotse nach dem Verbindungsschwall wird markiert, bis man ihn antippt", async () => {
    let t0 = 1_000_000;
    vi.spyOn(Date, "now").mockImplementation(() => t0);
    let lotsen: VatsimStatus["lotsen"] = { EDDF_TWR: { callsign: "EDDF_TWR", frequenz_khz: 119900, lat: 0, lon: 0 } };
    antwortet(() => verbunden({ lotsen }));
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
  it("im Schwall direkt nach dem Verbinden: keine NEU-Marke (F4)", async () => {
    const t0 = 2_000_000;
    vi.spyOn(Date, "now").mockImplementation(() => t0);
    let lotsen: VatsimStatus["lotsen"] = {};
    antwortet(() => verbunden({ lotsen }));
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
  it("Profil antippen wendet es an, Testton fragt Pilot Ears", async () => {
    peAntwortet(peBasis);
    render(<PilotEarsSeite />);
    fireEvent.click(await screen.findByRole("radio", { name: /Mein Headset/ }));
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("pilotears_befehl", { cmd: "applyPreset", args: { name: "Mein Headset", custom: true } }));
    fireEvent.click(await screen.findByRole("button", { name: "Testton abspielen" }));
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("pilotears_befehl", { cmd: "playTestTone", args: {} }));
  });
});

describe("Einstellungen › VATSIM und Pilot Ears", () => {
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
  it("ohne Fähigkeit: nichts", async () => {
    ipc.invoke.mockReset();
    ipc.invoke.mockImplementation((b: string) => Promise.resolve(b === "paket_info" ? { faehigkeiten: [] } : status()));
    const { container } = render(<VatsimEinstellungen />);
    await waitFor(() => expect(ipc.invoke).toHaveBeenCalledWith("paket_info"));
    expect(container.textContent).toBe("");
  });
});
