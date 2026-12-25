import { describe, it, expect, vi, beforeAll, beforeEach } from "vitest";
import { render, screen, fireEvent, waitFor } from "@testing-library/react";
import i18next from "i18next";
import { initReactI18next } from "react-i18next";
import deCommon from "../../../bundle/texte/de.json";

const { invokeMock, ipcLage, kabine } = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  ipcLage: { tauri: false },
  kabine: {
    zustand: null as null | { nicht_freigeschaltet?: boolean; beta?: boolean | null },
    gelesen: 0,
    einst: { an: false, zweite_sprache: "airline", echter_name: true } as Record<string, unknown>,
    gesetzt: [] as Record<string, unknown>[],
  },
}));

vi.mock("../lib/ipc", async (orig) => ({
  ...(await orig<typeof import("../lib/ipc")>()),
  invoke: invokeMock,
  get isTauri() {
    return ipcLage.tauri;
  },
}));
vi.mock("../lib/kabinenansagen", async (orig) => ({
  ...(await orig<typeof import("../lib/kabinenansagen")>()),
  zustandLesen: () => {
    kabine.gelesen++;
    return Promise.resolve(kabine.zustand);
  },
  einstellungenLesen: () => Promise.resolve(kabine.einst),
  einstellungenSetzen: (e: Record<string, unknown>) => {
    kabine.gesetzt.push(e);
    return Promise.resolve(e);
  },
  stoppen: () => undefined,
}));
vi.mock("./RemoteServerPanel", () => ({
  RemoteServerPanel: ({ kompakt }: { kompakt?: boolean }) => <div>{kompakt ? "LAN-Baustein kompakt" : "LAN-Baustein"}</div>,
}));
// Die eingebetteten Einstellungs-Bausteine haben eigene Tests.
vi.mock("./vatsim/VatsimEinstellungen", () => ({ VatsimEinstellungen: () => <div>VATSIM-Baustein</div> }));
vi.mock("./HoppieSettingsPanel", () => ({ HoppieSettingsPanel: () => <div>Hoppie-Baustein</div> }));
vi.mock("./DiscordRpcPanel", () => ({ DiscordRpcPanel: () => <div>Discord-Baustein</div> }));

import { Einrichtung, EINRICHTUNG_KEY, einrichtungAbhaken, einrichtungNachStart, neuinstallationLaut, type EinstellungsSchalter } from "./Einrichtung";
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

/** Schalter wie aus der App, jeder Aufruf wird mitgeschrieben. */
function schalterMit(): EinstellungsSchalter & { aufrufe: string[] } {
  const aufrufe: string[] = [];
  const merk = (name: string) => (next: boolean) => aufrufe.push(`${name}=${next}`);
  return {
    aufrufe,
    autoFile: true,
    onAutoFileChange: merk("autoFile"),
    autoStart: true,
    onAutoStartChange: merk("autoStart"),
    approachAdvisoriesEnabled: true,
    onApproachAdvisoriesEnabledChange: merk("anflug"),
    chatAn: true,
    onChatAnChange: merk("chat"),
    minimizeToTray: false,
    onMinimizeToTrayChange: merk("tray"),
    onKabineAnChange: merk("kabine"),
  };
}

beforeEach(() => {
  ipcLage.tauri = false;
  kabine.zustand = null;
  kabine.gelesen = 0;
  kabine.einst = { an: false, zweite_sprache: "airline", echter_name: true };
  kabine.gesetzt = [];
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
  it("führt Punkt für Punkt von der Sprache bis zum Abschluss und hakt die Einrichtung ab", async () => {
    const fertig = vi.fn();
    const angemeldet = vi.fn();
    const basis = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation((cmd: string, args?: unknown) =>
      cmd === "verify_simbrief_identifier"
        ? Promise.resolve({ ok: true, origin: "EDDF", destination: "LEPA", callsign: "CHG123" })
        : basis(cmd, args),
    );
    const { rerender } = render(<Einrichtung sitzung={null} onAngemeldet={angemeldet} onFertig={fertig} />);
    expect(screen.getByRole("heading", { name: "Willkommen bei AeroACARS" })).toBeTruthy();
    expect(screen.getByRole("radio", { name: "Deutsch" }).getAttribute("aria-checked")).toBe("true");
    // Jede Sprache mit eingebauter Flagge (kein Emoji, das Windows nur als Buchstaben zeigt).
    for (const name of ["English", "Deutsch", "Italiano"]) {
      expect(screen.getByRole("radio", { name }).querySelector("svg.einrichtung__flagge")).toBeTruthy();
    }
    weiter();

    // Anmeldung: Airline-Kacheln aus der Liste, Weiter erst mit Sitzung.
    await screen.findByRole("radio", { name: /Chartergroup VA/ });
    expect((screen.getByRole("button", { name: "Weiter" }) as HTMLButtonElement).disabled).toBe(true);
    rerender(<Einrichtung sitzung={sitzung} onAngemeldet={angemeldet} onFertig={fertig} />);
    expect(screen.getByText("Angemeldet als Elisa Test bei Chartergroup VA.")).toBeTruthy();
    weiter();

    expect(screen.getByRole("heading", { name: "Welchen Simulator nutzt du?" })).toBeTruthy();
    weiter();
    expect(screen.getByRole("heading", { name: "Flugaufzeichnung und PIREP" })).toBeTruthy();
    weiter();

    // SimBrief: Pflicht, „Prüfen und weiter“ geht erst nach gelungener Prüfung weiter.
    expect(screen.getByRole("heading", { name: "Dein SimBrief-Konto" })).toBeTruthy();
    fireEvent.change(screen.getByLabelText("SimBrief-Benutzername"), { target: { value: " elisa " } });
    fireEvent.click(screen.getByRole("button", { name: "Prüfen und weiter" }));
    expect(await screen.findByRole("heading", { name: "Hoppie ACARS" })).toBeTruthy();
    expect(localStorage.getItem("simbrief_username")).toBe("elisa");
    expect(invokeMock).toHaveBeenCalledWith("set_simbrief_settings", { username: "elisa", userId: null });
    expect(screen.getByText("Hoppie-Baustein")).toBeTruthy();
    weiter();

    expect(screen.getByRole("heading", { name: "Pilotenchat und Fenster" })).toBeTruthy();
    weiter();
    // Fehlerberichte: eigene Pflichtfrage statt Banner, Weiter erst mit Antwort.
    expect(screen.getByRole("heading", { name: "Anonyme Fehlerberichte" })).toBeTruthy();
    expect((screen.getByRole("button", { name: "Weiter" }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(screen.getByRole("radio", { name: "Nein, danke" }));
    expect(invokeMock).toHaveBeenCalledWith("error_reporting_set_consent", { enabled: false });
    await waitFor(() => expect(localStorage.getItem("aeroacars.errorReporting.enabled")).toBe("false"));
    weiter();
    expect(screen.getByText("Discord-Baustein")).toBeTruthy();
    weiter();
    expect(screen.getByRole("heading", { name: "Das Bordbuch" })).toBeTruthy();
    expect(screen.getByText(/Dort wählst du, was abgehakt wird/)).toBeTruthy();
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

  it("lässt ohne geprüften SimBrief-Namen nicht weiter", async () => {
    let antwort: unknown = { ok: false, error_code: "user_not_found" };
    invokeMock.mockImplementation((cmd: string) =>
      Promise.resolve(cmd === "verify_simbrief_identifier" ? antwort : null),
    );
    render(<Einrichtung sitzung={sitzung} startSchritt="simbrief" onAngemeldet={vi.fn()} onFertig={vi.fn()} />);
    const knopf = () => screen.getByRole("button", { name: "Prüfen und weiter" }) as HTMLButtonElement;
    expect(knopf().disabled).toBe(true);

    fireEvent.change(screen.getByLabelText("SimBrief-Benutzername"), { target: { value: "falsch" } });
    fireEvent.click(knopf());
    expect(await screen.findByText(/SimBrief kennt diesen Namen nicht/)).toBeTruthy();
    expect(screen.getByRole("heading", { name: "Dein SimBrief-Konto" })).toBeTruthy();
    expect(invokeMock).toHaveBeenCalledWith("verify_simbrief_identifier", { username: "falsch", userId: null });

    antwort = { ok: false, error_code: "network" };
    fireEvent.click(knopf());
    expect(await screen.findByText(/Netzwerk-Fehler/)).toBeTruthy();
    expect(screen.getByRole("heading", { name: "Dein SimBrief-Konto" })).toBeTruthy();

    antwort = { ok: true, origin: "EDDF", destination: "LEPA", callsign: "CHG123" };
    fireEvent.change(screen.getByLabelText("SimBrief-Benutzername"), { target: { value: "elisa" } });
    fireEvent.keyDown(screen.getByLabelText("SimBrief-Benutzername"), { key: "Enter" });
    expect(await screen.findByRole("heading", { name: "Hoppie ACARS" })).toBeTruthy();

    // Zurück: der geprüfte Name bleibt geprüft, Weiter geht direkt.
    fireEvent.click(screen.getByRole("button", { name: "Zurück" }));
    expect(screen.getByText(/OFP gefunden: EDDF → LEPA \(CHG123\)/)).toBeTruthy();
    expect(screen.getByRole("button", { name: "Weiter" })).toBeTruthy();
  });

  it("setzt Flugaufzeichnung, Absenden, Anflugwarnungen, Chat und Tray über dieselben Schalter wie die Einstellungen", () => {
    const s = schalterMit();
    const { rerender } = render(<Einrichtung sitzung={sitzung} startSchritt="flug" schalter={s} onAngemeldet={vi.fn()} onFertig={vi.fn()} />);
    fireEvent.click(screen.getByRole("checkbox", { name: /Auto-Start aufzeichnen/ }));
    fireEvent.click(screen.getByRole("checkbox", { name: /PIREP automatisch absenden/ }));
    fireEvent.click(screen.getByRole("checkbox", { name: /Anflug-Warnungen anzeigen/ }));
    rerender(<Einrichtung sitzung={sitzung} startSchritt="komfort" schalter={s} onAngemeldet={vi.fn()} onFertig={vi.fn()} key="k" />);
    fireEvent.click(screen.getByRole("checkbox", { name: /Pilotenchat verwenden/ }));
    fireEvent.click(screen.getByRole("checkbox", { name: /System-Tray minimieren/ }));
    expect(s.aufrufe).toEqual(["autoStart=false", "autoFile=false", "anflug=false", "chat=false", "tray=true"]);
  });

  const schritte = () =>
    Array.from(screen.getByRole("list", { name: "Fortschritt der Einrichtung" }).querySelectorAll("li")).map((li) => li.textContent?.replace(/^\d+/, ""));

  it("fragt Kabinenansagen nur, wenn sie für die Airline freigeschaltet sind, und nur kurz", async () => {
    ipcLage.tauri = true;
    // Nicht freigeschaltet, oder Zustand unbekannt (Netz-/Serverfehler: beta null): kein Schritt.
    for (const zustand of [{ nicht_freigeschaltet: true, beta: null }, { nicht_freigeschaltet: false, beta: null }]) {
      kabine.zustand = zustand;
      kabine.gelesen = 0;
      const { unmount } = render(<Einrichtung sitzung={sitzung} startSchritt="flug" onAngemeldet={vi.fn()} onFertig={vi.fn()} />);
      await waitFor(() => expect(kabine.gelesen).toBe(1));
      await new Promise((r) => setTimeout(r, 0));
      expect(schritte()).toContain("LAN-Fernbedienung");
      expect(schritte()).not.toContain("Kabinenansagen");
      unmount();
    }

    kabine.zustand = { nicht_freigeschaltet: false, beta: true };
    const an = vi.fn();
    const s = { ...schalterMit(), onKabineAnChange: an };
    render(<Einrichtung sitzung={sitzung} startSchritt="kabine" schalter={s} onAngemeldet={vi.fn()} onFertig={vi.fn()} />);
    await waitFor(() => expect(schritte()).toContain("Kabinenansagen"));
    fireEvent.click(await screen.findByRole("checkbox", { name: /Kabinenansagen einschalten/ }));
    await waitFor(() => expect(an).toHaveBeenCalledWith(true));
    expect(kabine.gesetzt.at(-1)).toMatchObject({ an: true });
    // An: nur Sprachen und eigener Name, der Rest steht in den Einstellungen.
    expect(await screen.findByRole("checkbox", { name: /Meinen Namen als Kapitän nennen/ })).toBeTruthy();
    expect(screen.getByLabelText("Sprachen")).toBeTruthy();
    expect(screen.getByText(/Einstellungen → Cockpit/)).toBeTruthy();
  });

  it("erklärt das HUD nur für den gewählten Simulator, je Simulator eine Seite", async () => {
    ipcLage.tauri = true;
    let auswahl = { automatisch: false, kind: "msfs2024" };
    invokeMock.mockImplementation((cmd: string) => Promise.resolve(cmd === "sim_get_auswahl" ? auswahl : null));
    const { unmount } = render(<Einrichtung sitzung={sitzung} startSchritt="hud_msfs" onAngemeldet={vi.fn()} onFertig={vi.fn()} />);
    await waitFor(() => expect(schritte()).toContain("HUD in MSFS"));
    expect(schritte()).not.toContain("HUD in X-Plane");
    expect(screen.getByText(/Toolbar-Fenster/)).toBeTruthy();
    expect(screen.getByText(/Flow-Pro-Widget/)).toBeTruthy();
    unmount();

    auswahl = { automatisch: false, kind: "xplane12" };
    const { unmount: weg2 } = render(<Einrichtung sitzung={sitzung} startSchritt="hud_xplane" onAngemeldet={vi.fn()} onFertig={vi.fn()} />);
    await waitFor(() => expect(schritte()).toContain("HUD in X-Plane"));
    expect(schritte()).not.toContain("HUD in MSFS");
    expect(screen.getByText(/Plugin installieren/)).toBeTruthy();
    weg2();

    auswahl = { automatisch: true, kind: "msfs2024" };
    render(<Einrichtung sitzung={sitzung} startSchritt="flug" onAngemeldet={vi.fn()} onFertig={vi.fn()} />);
    await waitFor(() => expect(schritte()).toEqual(expect.arrayContaining(["HUD in MSFS", "HUD in X-Plane"])));
  });

  it("fragt nach PMDG nur bei MSFS und installierter PMDG und schaltet dort frei", async () => {
    ipcLage.tauri = true;
    let kind = "msfs2024";
    let stand = {
      unterstuetzt: true,
      zustimmung: null as boolean | null,
      varianten: [
        { id: "s|739", paket: "739", name: "737-900", auch: "900ER", familie: "ng3", simulator: "s", lage: "nie_geladen", schreibungen: 0, eingetragen_am: null, daten_gesehen: false, fehler: false },
      ],
    };
    invokeMock.mockImplementation((cmd: string, args?: { an?: boolean }) => {
      if (cmd === "pmdg_freischaltung_setzen") stand = { ...stand, zustimmung: args!.an! };
      if (cmd.startsWith("pmdg_freischaltung")) return Promise.resolve(stand);
      return Promise.resolve(cmd === "sim_get_auswahl" ? { automatisch: false, kind } : null);
    });
    const { unmount } = render(<Einrichtung sitzung={sitzung} startSchritt="pmdg" onAngemeldet={vi.fn()} onFertig={vi.fn()} />);
    await waitFor(() => expect(schritte()).toContain("PMDG-Flugzeuge"));
    expect(screen.getByRole("heading", { name: "Fliegst du PMDG?" })).toBeTruthy();
    fireEvent.click(await screen.findByRole("checkbox", { name: /PMDG-Cockpit-Daten/ }));
    expect(await screen.findByText("Vorgemerkt: einmal in MSFS laden")).toBeTruthy();
    unmount();

    kind = "xplane12";
    const { unmount: weg2 } = render(<Einrichtung sitzung={sitzung} startSchritt="flug" onAngemeldet={vi.fn()} onFertig={vi.fn()} />);
    await waitFor(() => expect(schritte()).toContain("HUD in X-Plane"));
    expect(schritte()).not.toContain("PMDG-Flugzeuge");
    weg2();

    kind = "msfs2024";
    stand = { ...stand, varianten: [] };
    render(<Einrichtung sitzung={sitzung} startSchritt="flug" onAngemeldet={vi.fn()} onFertig={vi.fn()} />);
    await waitFor(() => expect(schritte()).toContain("HUD in MSFS"));
    expect(schritte()).not.toContain("PMDG-Flugzeuge");
  });

  it("zeigt die LAN-Fernbedienung im Assistenten in der kompakten Form", () => {
    ipcLage.tauri = true;
    render(<Einrichtung sitzung={sitzung} startSchritt="lan" onAngemeldet={vi.fn()} onFertig={vi.fn()} />);
    expect(screen.getByRole("heading", { name: "AeroACARS vom Tablet aus bedienen" })).toBeTruthy();
    expect(screen.getByText("LAN-Baustein kompakt")).toBeTruthy();
  });

  it("übernimmt eine schon getroffene Wahl zu den Fehlerberichten", () => {
    localStorage.setItem("aeroacars.errorReporting.enabled", "true");
    render(<Einrichtung sitzung={sitzung} startSchritt="fehlerberichte" onAngemeldet={vi.fn()} onFertig={vi.fn()} />);
    expect(screen.getByRole("radio", { name: "Ja, anonym senden" }).getAttribute("aria-checked")).toBe("true");
    expect((screen.getByRole("button", { name: "Weiter" }) as HTMLButtonElement).disabled).toBe(false);
  });

  it("Fehlerberichte: scheitert das Speichern, bleibt die Frage offen", async () => {
    invokeMock.mockImplementation((cmd: string) =>
      cmd === "error_reporting_set_consent" ? Promise.reject(new Error("weg")) : Promise.resolve(null),
    );
    render(<Einrichtung sitzung={sitzung} startSchritt="fehlerberichte" onAngemeldet={vi.fn()} onFertig={vi.fn()} />);
    fireEvent.click(screen.getByRole("radio", { name: "Ja, anonym senden" }));
    expect((await screen.findByRole("alert")).textContent).toMatch(/nicht speichern/);
    expect((screen.getByRole("button", { name: "Weiter" }) as HTMLButtonElement).disabled).toBe(true);
    expect(localStorage.getItem("aeroacars.errorReporting.enabled")).toBeNull();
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
    localStorage.setItem("aeroacars.errorReporting.enabled", "false");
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

  it("Bestandspilot ohne Antwort zu Fehlerberichten: nur diese Frage, mit Antwort nichts", () => {
    localStorage.removeItem("aeroacars.errorReporting.enabled");
    expect(einrichtungNachStart("sitzung")).toBe("fehlerberichte");
    localStorage.setItem("aeroacars.errorReporting.enabled", "true");
    expect(einrichtungNachStart("sitzung")).toBeNull();
  });

  it("Erstinstallation mittendrin beendet: beim nächsten Start wieder von vorn, ohne Abbrechen", async () => {
    // Assistent wird angezeigt → begonnen; Anmeldung gelingt, App wird beendet.
    render(<Einrichtung sitzung={sitzung} startSchritt="simbrief" onAngemeldet={vi.fn()} onFertig={vi.fn()} />);
    expect(einrichtungNachStart("sitzung")).toBe("sprache");
    // Auch wenn das Laden der Sitzung beim Neustart scheitert oder sie fehlt.
    expect(einrichtungNachStart("fehler")).toBe("sprache");
    expect(einrichtungNachStart("keine", false)).toBe("sprache");
    expect(screen.queryByRole("button", { name: "Abbrechen" })).toBeNull();
    // Abgeschlossen: kein Neustart mehr.
    einrichtungAbhaken();
    localStorage.setItem("aeroacars.errorReporting.enabled", "false");
    expect(einrichtungNachStart("sitzung")).toBeNull();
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
    const liste = await screen.findByRole("combobox", { name: deCommon.settings.airline.andere });
    fireEvent.change(liste, { target: { value: "chg" } });
    // Noch nicht angemeldet: Knopf heißt „Anmelden“ und erklärt, was passiert.
    expect(screen.getByText(deCommon.settings.airline.neu_hinweis)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: deCommon.settings.airline.hinzufuegen }));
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
