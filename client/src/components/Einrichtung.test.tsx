import { describe, it, expect, vi, beforeAll, beforeEach } from "vitest";
import { render, screen, fireEvent, waitFor } from "@testing-library/react";
import i18next from "i18next";
import { initReactI18next } from "react-i18next";
import deCommon from "../../../bundle/texte/de.json";

const { invokeMock } = vi.hoisted(() => ({ invokeMock: vi.fn() }));

vi.mock("../lib/ipc", async (orig) => ({
  ...(await orig<typeof import("../lib/ipc")>()),
  invoke: invokeMock,
}));
// Die eingebetteten Einstellungs-Bausteine haben eigene Tests.
vi.mock("./KabinenSettingsPanel", () => ({ KabinenSettingsPanel: () => <div>Kabinen-Baustein</div> }));
vi.mock("./vatsim/VatsimEinstellungen", () => ({ VatsimEinstellungen: () => <div>VATSIM-Baustein</div> }));
vi.mock("./HoppieSettingsPanel", () => ({ HoppieSettingsPanel: () => <div>Hoppie-Baustein</div> }));
vi.mock("./DiscordRpcPanel", () => ({ DiscordRpcPanel: () => <div>Discord-Baustein</div> }));

import { Einrichtung, EINRICHTUNG_KEY, einrichtungNachStart, neuinstallationLaut } from "./Einrichtung";
import { AirlineWechsel } from "./AirlineWechsel";
import type { LoginResult } from "../types";

const sitzung = {
  profile: { id: 1, pilot_id: 7, ident: "CHG0007", name: "Elisa Test", email: null, airline_id: 1, curr_airport: null, home_airport: null, airline: { id: 1, icao: "CHG", name: "Chartergroup VA" }, rank: null },
  base_url: "",
} as unknown as LoginResult;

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
  localStorage.clear();
  invokeMock.mockReset();
  invokeMock.mockImplementation((cmd: string) => {
    if (cmd === "paket_info") return Promise.resolve({ faehigkeiten: ["airlines-1"] });
    if (cmd === "airlines_liste")
      return Promise.resolve([
        { kennung: "gsg", name: "German Sky Group", logo: null, farbe: null, angemeldet: false, aktiv: true },
        { kennung: "chg", name: "Chartergroup VA", logo: null, farbe: "#0f3d3a", angemeldet: false, aktiv: false },
      ]);
    return Promise.resolve(null);
  });
});

const weiter = () => fireEvent.click(screen.getByRole("button", { name: "Weiter" }));

describe("Einrichtungs-Assistent", () => {
  it("führt von der Sprache über die Anmeldung bis zum Abschluss und hakt die Einrichtung ab", async () => {
    const fertig = vi.fn();
    const angemeldet = vi.fn();
    const { rerender } = render(<Einrichtung sitzung={null} onAngemeldet={angemeldet} onFertig={fertig} />);
    expect(screen.getByRole("heading", { name: "Willkommen bei AeroACARS" })).toBeTruthy();
    expect(screen.getByRole("radio", { name: "Deutsch" }).getAttribute("aria-checked")).toBe("true");
    weiter();

    // Anmeldung: Airline-Kacheln aus der Liste, Weiter erst mit Sitzung.
    await screen.findByRole("radio", { name: /Chartergroup VA/ });
    expect((screen.getByRole("button", { name: "Weiter" }) as HTMLButtonElement).disabled).toBe(true);
    rerender(<Einrichtung sitzung={sitzung} onAngemeldet={angemeldet} onFertig={fertig} />);
    expect(screen.getByText("Angemeldet als Elisa Test bei Chartergroup VA.")).toBeTruthy();
    weiter();

    expect(screen.getByRole("heading", { name: "Welchen Simulator nutzt du?" })).toBeTruthy();
    weiter();
    expect(screen.getByRole("heading", { name: "Kabinenansagen" })).toBeTruthy();
    weiter();

    // Flugplanung: SimBrief-Name landet dort, wo ihn die Einstellungen lesen.
    fireEvent.change(screen.getByLabelText("SimBrief-Benutzername"), { target: { value: " elisa " } });
    expect(screen.getByText("VATSIM-Baustein")).toBeTruthy();
    expect(screen.getByText("Hoppie-Baustein")).toBeTruthy();
    weiter();
    expect(localStorage.getItem("simbrief_username")).toBe("elisa");
    expect(invokeMock).toHaveBeenCalledWith("set_simbrief_settings", { username: "elisa", userId: null });

    expect(screen.getByText("Discord-Baustein")).toBeTruthy();
    // Fehlerberichte: Pflichtfrage statt Banner, Weiter erst mit Antwort.
    expect((screen.getByRole("button", { name: "Weiter" }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(screen.getByRole("radio", { name: "Nein, danke" }));
    expect(invokeMock).toHaveBeenCalledWith("error_reporting_set_consent", { enabled: false });
    await waitFor(() => expect(localStorage.getItem("aeroacars.errorReporting.enabled")).toBe("false"));
    weiter();
    expect(screen.getByRole("heading", { name: "Alles bereit" })).toBeTruthy();
    expect(screen.getByText("werden nicht gesendet")).toBeTruthy();
    expect(screen.getByText("elisa")).toBeTruthy();
    expect(screen.getByText("Chartergroup VA")).toBeTruthy();
    expect(screen.getByText("CHG0007 Elisa Test")).toBeTruthy();

    expect(localStorage.getItem(EINRICHTUNG_KEY)).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Los geht’s" }));
    expect(localStorage.getItem(EINRICHTUNG_KEY)).toBe("1");
    expect(fertig).toHaveBeenCalledTimes(1);
  });

  it("prüft den SimBrief-Namen per Knopf und zeigt Treffer und Fehler", async () => {
    let antwort: unknown = { ok: true, origin: "EDDF", destination: "LEPA", callsign: "CHG123" };
    invokeMock.mockImplementation((cmd: string) =>
      Promise.resolve(cmd === "verify_simbrief_identifier" ? antwort : null),
    );
    render(<Einrichtung sitzung={sitzung} startSchritt="planung" onAngemeldet={vi.fn()} onFertig={vi.fn()} />);
    const knopf = screen.getByRole("button", { name: "Verbindung prüfen" }) as HTMLButtonElement;
    expect(knopf.disabled).toBe(true);
    fireEvent.change(screen.getByLabelText("SimBrief-Benutzername"), { target: { value: " elisa " } });
    fireEvent.click(knopf);
    expect(await screen.findByText(/OFP gefunden: EDDF → LEPA \(CHG123\)/)).toBeTruthy();
    expect(invokeMock).toHaveBeenCalledWith("verify_simbrief_identifier", { username: "elisa", userId: null });

    antwort = { ok: false, error_code: "user_not_found" };
    fireEvent.change(screen.getByLabelText("SimBrief-Benutzername"), { target: { value: "falsch" } });
    expect(screen.queryByText(/OFP gefunden/)).toBeNull();
    fireEvent.click(knopf);
    expect(await screen.findByText(/Username\/User-ID nicht gefunden/)).toBeTruthy();
  });

  it("übernimmt eine schon getroffene Wahl zu den Fehlerberichten", () => {
    localStorage.setItem("aeroacars.errorReporting.enabled", "true");
    render(<Einrichtung sitzung={sitzung} startSchritt="extras" onAngemeldet={vi.fn()} onFertig={vi.fn()} />);
    expect(screen.getByRole("radio", { name: "Ja, anonym senden" }).getAttribute("aria-checked")).toBe("true");
    expect((screen.getByRole("button", { name: "Weiter" }) as HTMLButtonElement).disabled).toBe(false);
  });

  it("meldet eine Anmeldung im Assistenten an die App weiter", async () => {
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "paket_info") return Promise.resolve({ faehigkeiten: ["airlines-1"] });
      if (cmd === "airlines_liste")
        return Promise.resolve([{ kennung: "gsg", name: "German Sky Group", logo: null, farbe: null, angemeldet: false, aktiv: true }]);
      if (cmd === "phpvms_login") return Promise.resolve(sitzung);
      return Promise.resolve(null);
    });
    const angemeldet = vi.fn();
    render(<Einrichtung sitzung={null} startSchritt="anmeldung" onAngemeldet={angemeldet} onFertig={() => {}} />);
    await screen.findByRole("radio", { name: /German Sky Group/ });
    const feld = document.querySelector('input[type="password"]') as HTMLInputElement;
    fireEvent.change(feld, { target: { value: "testschluessel" } });
    fireEvent.submit(feld.closest("form")!);
    await waitFor(() => expect(angemeldet).toHaveBeenCalledWith(sitzung));
    // „Zurück“ führt zur Sprache, auch wenn der Assistent bei der Anmeldung begann.
    fireEvent.click(screen.getByRole("button", { name: "Zurück" }));
    expect(screen.getByRole("heading", { name: "Willkommen bei AeroACARS" })).toBeTruthy();
  });

  it("zeigt sich beim Start nur ohne je gespeicherte Sitzung (stille Übernahme E2)", () => {
    // Vorhandene Sitzung: kein Assistent, und er bleibt auch nach Abmelden aus.
    expect(einrichtungNachStart("sitzung")).toBeNull();
    expect(einrichtungNachStart("keine")).toBeNull();
    localStorage.clear();
    // Abgewiesenes gespeichertes Konto ist keine Neuinstallation.
    expect(einrichtungNachStart("fehler")).toBeNull();
    expect(einrichtungNachStart("keine")).toBeNull();
    localStorage.clear();
    // Neuinstallation: Assistent ab der Sprache, bis er abgeschlossen ist.
    expect(einrichtungNachStart("keine")).toBe("sprache");
    expect(einrichtungNachStart("keine")).toBe("sprache");
  });

  it("zeigt sich einem abgemeldeten Bestandspiloten nach dem Update nicht (Prüfung B4)", async () => {
    // Update von einer Fassung ohne Assistent: kein eigener Merker, keine
    // Sitzung (abgemeldet) — der Kern kennt aber Spuren im Datenordner.
    expect(einrichtungNachStart("keine", false)).toBeNull();
    expect(localStorage.getItem(EINRICHTUNG_KEY)).toBe("1");
    localStorage.clear();
    // Echte Neuinstallation laut Kern: Assistent.
    expect(einrichtungNachStart("keine", true)).toBe("sprache");
    // Meldung des Kerns lesen; ältere Kerne melden nichts.
    expect(await neuinstallationLaut(() => Promise.resolve({ neuinstallation: false }))).toBe(false);
    expect(await neuinstallationLaut(() => Promise.resolve({ neuinstallation: true }))).toBe(true);
    expect(await neuinstallationLaut(() => Promise.resolve({}))).toBeNull();
    expect(await neuinstallationLaut(() => Promise.reject(new Error("alt")))).toBeNull();
  });
});

describe("Airline hinzufügen (Prüfung B3)", () => {
  const gsgSitzung = {
    ...sitzung,
    profile: { ...sitzung.profile, name: "Thomas GSG", airline: { id: 1, icao: "GSG", name: "German Sky Group" } },
  } as unknown as LoginResult;

  it("wechselt das Profil erst mit der gelungenen Anmeldung und lässt sich abbrechen", async () => {
    const hinzufuegen = vi.fn();
    const nachWechsel = vi.fn();
    render(<AirlineWechsel flugLaeuft={false} nachWechsel={nachWechsel} hinzufuegen={hinzufuegen} />);
    fireEvent.click(await screen.findByRole("button", { name: /Chartergroup VA/ }));
    // Ohne gespeicherten Schlüssel: nur der Assistent, kein Wechsel.
    expect(hinzufuegen).toHaveBeenCalledWith("chg");
    expect(invokeMock).not.toHaveBeenCalledWith("profil_wechseln", expect.anything());

    // Assistent mit bestehender GSG-Sitzung: Anmeldung bei Chartergroup, vorgewählt.
    const fertig = vi.fn();
    const angemeldet = vi.fn();
    render(
      <Einrichtung sitzung={gsgSitzung} startSchritt="anmeldung" neueAirline="chg" abbrechbar onAngemeldet={angemeldet} onFertig={fertig} />,
    );
    const chg = await screen.findByRole("radio", { name: /Chartergroup VA/ });
    await waitFor(() => expect(chg.getAttribute("aria-checked")).toBe("true"));
    expect((screen.getByRole("button", { name: "Weiter" }) as HTMLButtonElement).disabled).toBe(true);
    // Abbrechen: zurück, ohne dass irgendetwas gewechselt wurde.
    fireEvent.click(screen.getByRole("button", { name: "Abbrechen" }));
    expect(fertig).toHaveBeenCalledTimes(1);
    expect(angemeldet).not.toHaveBeenCalled();
    expect(invokeMock).not.toHaveBeenCalledWith("profil_wechseln", expect.anything());
  });

  it("meldet sich bei der neuen Airline an und gibt erst dann Weiter frei", async () => {
    const chgSitzung = sitzung;
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "paket_info") return Promise.resolve({ faehigkeiten: ["airlines-1"] });
      if (cmd === "airlines_liste")
        return Promise.resolve([
          { kennung: "gsg", name: "German Sky Group", logo: null, farbe: null, angemeldet: true, aktiv: true },
          { kennung: "chg", name: "Chartergroup VA", logo: null, farbe: null, angemeldet: false, aktiv: false },
        ]);
      if (cmd === "phpvms_login") return Promise.resolve(chgSitzung);
      return Promise.resolve(null);
    });
    const angemeldet = vi.fn();
    render(<Einrichtung sitzung={gsgSitzung} startSchritt="anmeldung" neueAirline="chg" abbrechbar onAngemeldet={angemeldet} onFertig={() => {}} />);
    const chg = await screen.findByRole("radio", { name: /Chartergroup VA/ });
    await waitFor(() => expect(chg.getAttribute("aria-checked")).toBe("true"));
    const feld = document.querySelector('input[type="password"]') as HTMLInputElement;
    fireEvent.change(feld, { target: { value: "testschluessel" } });
    fireEvent.submit(feld.closest("form")!);
    await waitFor(() => expect(angemeldet).toHaveBeenCalledWith(chgSitzung));
    expect(invokeMock).toHaveBeenCalledWith("phpvms_login", expect.objectContaining({ airline: "chg" }));
    expect((screen.getByRole("button", { name: "Weiter" }) as HTMLButtonElement).disabled).toBe(false);
  });

  it("wechselt mit gespeichertem Schlüssel ohne neue Eingabe", async () => {
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "paket_info") return Promise.resolve({ faehigkeiten: ["airlines-1"] });
      if (cmd === "airlines_liste")
        return Promise.resolve([
          { kennung: "gsg", name: "German Sky Group", logo: null, farbe: null, angemeldet: true, aktiv: false },
          { kennung: "chg", name: "Chartergroup VA", logo: null, farbe: null, angemeldet: true, aktiv: true },
        ]);
      if (cmd === "phpvms_load_session") return Promise.resolve(gsgSitzung);
      return Promise.resolve(null);
    });
    const angemeldet = vi.fn();
    render(<Einrichtung sitzung={sitzung} startSchritt="anmeldung" neueAirline="gsg" abbrechbar onAngemeldet={angemeldet} onFertig={() => {}} />);
    fireEvent.click(await screen.findByRole("button", { name: "Mit gespeichertem Schlüssel anmelden" }));
    await waitFor(() => expect(angemeldet).toHaveBeenCalledWith(gsgSitzung));
    expect(invokeMock).toHaveBeenCalledWith("profil_wechseln", { airline: "gsg" });
  });
});
