// Crew Story an der Buchung: Das Fenster gibt es nur mit `modul-api-1`; ein älteres
// Programm öffnet die OFP-Seite, ohne OFP erscheint der Hinweis auf das neue AeroACARS.
import { describe, it, expect, vi, beforeAll, beforeEach } from "vitest";
import { render, screen, fireEvent, waitFor } from "@testing-library/react";
import i18next from "i18next";
import { initReactI18next } from "react-i18next";
import deCommon from "../../../bundle/texte/de.json";
import type { Bid } from "../types";

const bid = (ofp: boolean) =>
  ({
    id: 11, user_id: 1, flight_id: "F11",
    flight: {
      id: "F11", flight_number: "421", route_code: null, route_leg: null, callsign: null, dpt_airport_id: "EDDF", arr_airport_id: "LSZH", alt_airport_id: null,
      flight_time: 75, dpt_time: "10:15", arr_time: "11:30", level: 360, route: null, flight_type: "J", distance: null,
      airline: { id: 1, icao: "GSG", iata: "GS", name: "German Sky Group", logo: null }, dpt_airport: null, arr_airport: null,
      simbrief: ofp ? { id: "sb11", url: null, aircraft_id: 7, subfleet: null } : null,
    },
  }) as unknown as Bid;

const lage = {
  faehigkeiten: [] as string[],
  bids: [bid(true)],
  kabineNichtGebucht: false,
  storyWeg: { status: 422, daten: { fehler: "ungueltig" } } as { status: number; daten: unknown } | null,
  airlines: null as { kennung: string; aktiv: boolean; logo: string | null }[] | null,
};
const { invokeMock, openMock } = vi.hoisted(() => ({ invokeMock: vi.fn(), openMock: vi.fn(() => Promise.resolve()) }));

vi.mock("../lib/ipc", async (orig) => ({
  ...(await orig<typeof import("../lib/ipc")>()),
  invoke: invokeMock,
  openExternal: openMock,
}));

import { BidsList } from "./BidsList";

const TITEL = deCommon.bids.crew_story.titel;

beforeAll(async () => {
  await i18next.use(initReactI18next).init({
    lng: "de",
    resources: { de: { common: deCommon } },
    ns: ["common"],
    defaultNS: "common",
    interpolation: { escapeValue: false },
  });
});

beforeEach(() => {
  lage.kabineNichtGebucht = false;
  lage.airlines = null;
  lage.storyWeg = { status: 422, daten: { fehler: "ungueltig" } };
  openMock.mockClear();
  invokeMock.mockReset();
  invokeMock.mockImplementation((cmd: string, args?: { abfrage?: unknown }) => {
    if (cmd === "phpvms_get_bids") return Promise.resolve(lage.bids);
    if (cmd === "paket_info") return Promise.resolve({ faehigkeiten: lage.faehigkeiten });
    if (cmd === "kabinen_zustand") return Promise.resolve({ nicht_freigeschaltet: lage.kabineNichtGebucht });
    if (cmd === "airlines_liste") return Promise.resolve(lage.airlines);
    // Frage nach dem Weg: ohne Flug.
    if (cmd === "modul_api" && !args?.abfrage) return lage.storyWeg ? Promise.resolve(lage.storyWeg) : Promise.reject({ code: "modul_api_netz" });
    if (cmd === "modul_api") return Promise.resolve({ status: 200, daten: { text: "Story", hash: null, pruefung: null, gesperrt: false, max: 500 } });
    return Promise.resolve(null);
  });
});

function liste(aktiv = false, baseUrl = "https://x") {
  render(<BidsList baseUrl={baseUrl} simState="connected" simSnapshot={null} hasActiveFlight={aktiv} activeBidId={aktiv ? 11 : null} laufendenFlugZeigen={aktiv} />);
}

const faehigkeitGeladen = () =>
  waitFor(() => expect(invokeMock.mock.results.some((r, i) => invokeMock.mock.calls[i]?.[0] === "paket_info" && r.type === "return")).toBe(true));

describe("BidsList — Crew Story", () => {
  it("mit modul-api-1 öffnet der Link das Fenster dieser Buchung", async () => {
    lage.faehigkeiten = ["modul-api-1"];
    lage.bids = [bid(true)];
    liste();
    const link = await screen.findByRole("button", { name: TITEL });
    await faehigkeitGeladen();
    await waitFor(() => {
      fireEvent.click(link);
      expect(screen.getByRole("dialog")).toBeTruthy();
    });
    expect(openMock).not.toHaveBeenCalled();
    expect(((await screen.findByRole("textbox")) as HTMLTextAreaElement).value).toBe("Story");
  });

  it("älteres Programm mit OFP öffnet die OFP-Seite, kein Fenster", async () => {
    lage.faehigkeiten = ["bilder-1"];
    lage.bids = [bid(true)];
    liste();
    fireEvent.click(await screen.findByRole("button", { name: TITEL }));
    await waitFor(() => expect(openMock).toHaveBeenCalledWith("https://x/simbrief/sb11"));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(invokeMock.mock.calls.some((c) => c[0] === "modul_api")).toBe(false);
  });

  it("älteres Programm ohne OFP zeigt den Hinweis", async () => {
    lage.faehigkeiten = ["bilder-1"];
    lage.bids = [bid(false)];
    liste();
    fireEvent.click(await screen.findByRole("button", { name: TITEL }));
    await screen.findByText(deCommon.bids.crew_story.neues_aeroacars);
    expect(openMock).not.toHaveBeenCalled();
  });

  it("laufender Flug: Link in der Ansichts-Karte öffnet nur zum Lesen", async () => {
    lage.faehigkeiten = ["modul-api-1"];
    lage.bids = [bid(true)];
    liste(true);
    const karte = await screen.findByTestId("bids-laufend");
    await faehigkeitGeladen();
    const link = [...karte.querySelectorAll("button")].find((b) => b.textContent === TITEL)!;
    await waitFor(() => {
      fireEvent.click(link);
      expect(screen.getByRole("dialog")).toBeTruthy();
    });
    expect(((await screen.findByRole("textbox")) as HTMLTextAreaElement).readOnly).toBe(true);
  });

  it("Airline ohne Kabinen-Buchung (Partner): kein Crew-Story-Link, weder an der Buchung noch am laufenden Flug", async () => {
    lage.faehigkeiten = ["modul-api-1"];
    lage.bids = [bid(true)];
    lage.kabineNichtGebucht = true;
    liste(true);
    await screen.findByTestId("bids-laufend");
    await waitFor(() => expect(invokeMock.mock.calls.some((c) => c[0] === "kabinen_zustand")).toBe(true));
    await waitFor(() => expect(screen.queryByRole("button", { name: TITEL })).toBeNull());
    // Gegenprobe: dieselben Karten zeigen die übrigen Links weiter.
    expect(screen.getAllByRole("button", { name: deCommon.bids.open_flight_page }).length).toBeGreaterThan(0);
  });

  const wegGefragt = () => invokeMock.mock.calls.filter((c) => c[0] === "modul_api" && !(c[1] as { abfrage?: unknown })?.abfrage).length;
  const partner = () => {
    lage.faehigkeiten = ["modul-api-1", "airlines-1"];
    lage.bids = [bid(true)];
    lage.airlines = [{ kennung: "gsg", aktiv: false, logo: null }, { kennung: "chg", aktiv: true, logo: null }];
  };

  it("Partner-Airline, deren Webseite die Story kann: Link öffnet das Fenster", async () => {
    partner();
    liste(false, "https://partner-neu");
    await waitFor(() => expect(wegGefragt()).toBe(1));
    fireEvent.click(await screen.findByRole("button", { name: TITEL }));
    expect(((await screen.findByRole("textbox")) as HTMLTextAreaElement).value).toBe("Story");
  });

  it.each([
    ["älteres Begleitmodul oder Ansagen aus (404)", { status: 404, daten: null }],
    ["Webseite nicht erreichbar", null],
    ["Fehlerseite (500)", { status: 500, daten: null }],
  ])("Partner-Airline, %s: kein Link", async (_n, weg) => {
    partner();
    lage.storyWeg = weg;
    liste(true, "https://partner-alt");
    await screen.findByTestId("bids-laufend");
    await waitFor(() => expect(wegGefragt()).toBe(1));
    await waitFor(() => expect(screen.queryByRole("button", { name: TITEL })).toBeNull());
    expect(screen.getAllByRole("button", { name: deCommon.bids.open_flight_page }).length).toBeGreaterThan(0);
  });

  it("GSG: Link ohne Rückfrage an die Webseite", async () => {
    partner();
    lage.airlines = [{ kennung: "gsg", aktiv: true, logo: null }];
    lage.storyWeg = { status: 404, daten: null };
    liste();
    await waitFor(() => expect(invokeMock.mock.calls.some((c) => c[0] === "airlines_liste")).toBe(true));
    expect(await screen.findByRole("button", { name: TITEL })).toBeTruthy();
    expect(wegGefragt()).toBe(0);
  });

  it("OFP-Link öffnet die phpVMS-Kernroute /simbrief/{id}", async () => {
    lage.faehigkeiten = ["modul-api-1"];
    lage.bids = [bid(true)];
    liste();
    fireEvent.click(await screen.findByRole("button", { name: deCommon.bids.open_ofp }));
    await waitFor(() => expect(openMock).toHaveBeenCalledWith("https://x/simbrief/sb11"));
  });
});

describe("BidsList — Airline-Logo", () => {
  const mitLogo = (logo: string | null) => {
    const b = bid(true) as unknown as { flight: { airline: { logo: string | null; icao: string } } };
    b.flight.airline = { ...b.flight.airline, logo, icao: "ACH" };
    return b as unknown as Bid;
  };

  it("lädt das phpVMS-Logo nicht, folgt das Profil-Logo, danach das Kürzel", async () => {
    lage.faehigkeiten = ["airlines-1"];
    lage.airlines = [{ kennung: "ach", aktiv: true, logo: "data:image/png;base64,AAAA" }];
    lage.bids = [mitLogo("https://www.air-child.aero/logo.png")];
    liste();
    const bild = (await screen.findByAltText("German Sky Group")) as HTMLImageElement;
    expect(bild.getAttribute("src")).toBe("https://www.air-child.aero/logo.png");
    await waitFor(() => expect(invokeMock.mock.calls.some((c) => c[0] === "airlines_liste")).toBe(true));
    fireEvent.error(bild);
    await waitFor(() =>
      expect(screen.getByAltText("German Sky Group").getAttribute("src")).toBe("data:image/png;base64,AAAA"),
    );
    fireEvent.error(screen.getByAltText("German Sky Group"));
    await waitFor(() => expect(screen.queryByAltText("German Sky Group")).toBeNull());
    expect(screen.getByText("ACH")).toBeTruthy();
  });

  it("Fehler beim Logo von Flug A gilt nicht für Flug B (Wechsel des Hauptflugs)", async () => {
    lage.faehigkeiten = ["airlines-1"];
    lage.airlines = [{ kennung: "ach", aktiv: true, logo: "data:image/png;base64,AAAA" }];
    const a = mitLogo("https://kaputt.example/a.png");
    const b = mitLogo("https://german-sky-group.eu/b.png");
    (b as unknown as { id: number; flight: { id: string; flight_number: string } }).id = 12;
    (b as unknown as { flight: { id: string } }).flight.id = "F12";
    lage.bids = [a, b];
    liste();
    await waitFor(() => expect(invokeMock.mock.calls.some((c) => c[0] === "airlines_liste")).toBe(true));
    const haupt = () => document.querySelector(".bid-card__logo img") as HTMLImageElement;
    await waitFor(() => expect(haupt().getAttribute("src")).toBe("https://kaputt.example/a.png"));
    fireEvent.error(haupt());
    await waitFor(() => expect(haupt().getAttribute("src")).toBe("data:image/png;base64,AAAA"));
    // Flug B zum Hauptflug machen: sein eigenes Logo, nicht der Ersatz.
    fireEvent.click(document.querySelector(".bid-more") as HTMLElement);
    await waitFor(() => expect(haupt().getAttribute("src")).toBe("https://german-sky-group.eu/b.png"));
  });

  it("GSG-Profil: kein GSG-Logo als Ersatz für eine fremde Airline, sondern das Kürzel", async () => {
    lage.faehigkeiten = ["airlines-1"];
    lage.airlines = [{ kennung: "gsg", aktiv: true, logo: "data:image/png;base64,GGGG" }];
    lage.bids = [mitLogo("https://fremd.example/x.png")];
    liste();
    await waitFor(() => expect(invokeMock.mock.calls.some((c) => c[0] === "airlines_liste")).toBe(true));
    fireEvent.error(await screen.findByAltText("German Sky Group"));
    await waitFor(() => expect(screen.queryByAltText("German Sky Group")).toBeNull());
    expect(screen.getByText("ACH")).toBeTruthy();
  });

  it("lädt das phpVMS-Logo, bleibt es stehen (GSG unverändert)", async () => {
    lage.faehigkeiten = ["airlines-1"];
    lage.airlines = [{ kennung: "gsg", aktiv: true, logo: "data:image/png;base64,BBBB" }];
    lage.bids = [mitLogo("https://german-sky-group.eu/logo.png")];
    liste();
    await waitFor(() => expect(invokeMock.mock.calls.some((c) => c[0] === "airlines_liste")).toBe(true));
    expect(screen.getByAltText("German Sky Group").getAttribute("src")).toBe("https://german-sky-group.eu/logo.png");
  });

  it("ohne phpVMS-Logo gleich das Profil-Logo", async () => {
    lage.faehigkeiten = ["airlines-1"];
    lage.airlines = [{ kennung: "ach", aktiv: true, logo: "data:image/png;base64,CCCC" }];
    lage.bids = [mitLogo(null)];
    liste();
    await waitFor(() =>
      expect(screen.getByAltText("German Sky Group").getAttribute("src")).toBe("data:image/png;base64,CCCC"),
    );
  });
});
