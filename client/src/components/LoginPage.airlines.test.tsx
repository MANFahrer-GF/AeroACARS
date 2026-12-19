import { describe, it, expect, vi, beforeAll, beforeEach } from "vitest";
import { render, screen, fireEvent, waitFor, cleanup } from "@testing-library/react";
import i18next from "i18next";
import { initReactI18next } from "react-i18next";
import deCommon from "../../../bundle/texte/de.json";

const lage = {
  faehigkeiten: ["airlines-1"] as string[],
  airlines: [
    { kennung: "gsg", name: "German Sky Group", logo: null, farbe: null, angemeldet: true, aktiv: true },
    { kennung: "chg", name: "Chartergroup VA", logo: null, farbe: "#0f3d3a", angemeldet: false, aktiv: false },
  ],
  wechselFehler: null as null | { code: string; message: string },
};
/** Chartergroup mit gespeichertem Schlüssel: Wechsel ohne Anmeldung. */
const mitSchluessel = () =>
  lage.airlines.map((a) => (a.kennung === "chg" ? { ...a, angemeldet: true } : a));
const { invokeMock } = vi.hoisted(() => ({ invokeMock: vi.fn() }));

vi.mock("../lib/ipc", async (orig) => ({
  ...(await orig<typeof import("../lib/ipc")>()),
  invoke: invokeMock,
}));

import { LoginPage } from "./LoginPage";
import { AirlineWechsel } from "./AirlineWechsel";

beforeAll(async () => {
  await i18next.use(initReactI18next).init({
    lng: "de",
    resources: { de: { common: deCommon } },
    ns: ["common"],
    defaultNS: "common",
    interpolation: { escapeValue: false },
  });
});

const ausgangsListe = lage.airlines;

beforeEach(() => {
  lage.faehigkeiten = ["airlines-1"];
  lage.airlines = ausgangsListe;
  lage.wechselFehler = null;
  invokeMock.mockReset();
  invokeMock.mockImplementation((cmd: string) => {
    if (cmd === "paket_info") return Promise.resolve({ faehigkeiten: lage.faehigkeiten });
    if (cmd === "airlines_liste") return Promise.resolve(lage.airlines);
    if (cmd === "phpvms_login") return Promise.resolve({ profile: {}, base_url: "" });
    if (cmd === "profil_wechseln") return lage.wechselFehler ? Promise.reject(lage.wechselFehler) : Promise.resolve();
    return Promise.reject(new Error(`unerwartet: ${cmd}`));
  });
});

const loginAufrufe = () => invokeMock.mock.calls.filter(([c]) => c === "phpvms_login");

describe("Anmeldung mit Airline-Liste", () => {
  it("zeigt die Airlines als Kacheln ohne Webadresse und meldet bei der gewählten an", async () => {
    const ok = vi.fn();
    const { container } = render(<LoginPage onSuccess={ok} />);
    const chg = await screen.findByRole("radio", { name: /Chartergroup VA/ });
    // Vorauswahl: das geltende Profil
    expect(screen.getByRole("radio", { name: /German Sky Group/ }).getAttribute("aria-checked")).toBe("true");
    // Keine Domain irgendwo auf der Seite
    expect(container.textContent).not.toMatch(/german-sky-group\.eu|dynns|https?:\/\//);
    expect(container.querySelector('input[type="url"]')).toBeNull();
    // Gespeicherter Schlüssel wird angezeigt
    expect(screen.getByText(deCommon.login.airline_gespeichert)).toBeTruthy();

    fireEvent.click(chg);
    expect(screen.getByRole("heading").textContent).toBe("Bei Chartergroup VA anmelden");
    fireEvent.change(container.querySelector('input[type="password"]')!, { target: { value: "schluessel-1234" } });
    fireEvent.click(screen.getByRole("button", { name: deCommon.login.submit }));
    await waitFor(() => expect(ok).toHaveBeenCalled());
    expect(loginAufrufe()).toEqual([["phpvms_login", { url: "", apiKey: "schluessel-1234", airline: "chg" }]]);
  });

  it("zeigt bis zu vier Airlines als Kacheln, ab fünf Suche und Liste", async () => {
    render(<LoginPage initialError={null} onSuccess={vi.fn()} />);
    await screen.findByRole("radio", { name: /Chartergroup VA/ });
    expect(screen.queryByRole("searchbox")).toBeNull();
    cleanup();

    lage.airlines = [
      ...ausgangsListe,
      ...["Alpha Air", "Bravo Wings", "Charlie Jet"].map((name, i) => ({
        kennung: `x${i}`, name, logo: null, farbe: null, angemeldet: false, aktiv: false,
      })),
    ];
    const { container } = render(<LoginPage initialError={null} onSuccess={vi.fn()} />);
    const suche = await screen.findByRole("searchbox", { name: "Airline suchen" });
    expect(container.querySelector(".login__airlines--liste")).not.toBeNull();
    expect(screen.getAllByRole("radio")).toHaveLength(5);

    fireEvent.change(suche, { target: { value: "bra" } });
    // Gefunden + die gewählte (GSG, aktiv) bleibt sichtbar.
    expect(screen.getAllByRole("radio").map((r) => r.textContent)).toEqual([
      expect.stringContaining("German Sky Group"),
      expect.stringContaining("Bravo Wings"),
    ]);
    fireEvent.click(screen.getByRole("radio", { name: /Bravo Wings/ }));
    fireEvent.change(suche, { target: { value: "zzz" } });
    expect(screen.getAllByRole("radio")).toHaveLength(1);
    expect(screen.getByRole("radio", { name: /Bravo Wings/ }).getAttribute("aria-checked")).toBe("true");

    lage.airlines = ausgangsListe;
  });

  it("sperrt Anmelden, solange keine Airline gewählt ist", async () => {
    lage.airlines = lage.airlines.map((a) => ({ ...a, aktiv: false }));
    const { container } = render(<LoginPage onSuccess={vi.fn()} />);
    await screen.findByRole("radio", { name: /Chartergroup VA/ });
    expect(screen.getByRole("heading").textContent).toBe(deCommon.login.title_wahl);
    const feld = container.querySelector('input[type="password"]') as HTMLInputElement;
    expect(feld.disabled).toBe(true);
    lage.airlines = lage.airlines.map((a) => ({ ...a, aktiv: a.kennung === "gsg" }));
  });

  it("älterer Kern ohne airlines-1: Anmeldung wie bisher, ohne Airline-Feld", async () => {
    lage.faehigkeiten = [];
    const { container } = render(<LoginPage onSuccess={vi.fn()} />);
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("paket_info"));
    expect(invokeMock).not.toHaveBeenCalledWith("airlines_liste");
    expect(screen.queryByRole("radio")).toBeNull();
    expect(screen.getByRole("heading").textContent).toBe(deCommon.login.title);
    fireEvent.change(container.querySelector('input[type="password"]')!, { target: { value: "schluessel-1234" } });
    fireEvent.click(screen.getByRole("button", { name: deCommon.login.submit }));
    await waitFor(() => expect(loginAufrufe()).toHaveLength(1));
    expect(loginAufrufe()[0][1]).toEqual({ url: "", apiKey: "schluessel-1234" });
  });
});

const waehle = async (kennung: string) => {
  const liste = (await screen.findByRole("combobox", { name: deCommon.settings.airline.andere })) as HTMLSelectElement;
  fireEvent.change(liste, { target: { value: kennung } });
  return liste;
};

describe("Airline wechseln", () => {
  it("zeigt die aktive Airline oben, die anderen nur in der Klappliste", async () => {
    lage.airlines = mitSchluessel();
    render(<AirlineWechsel flugLaeuft={false} nachWechsel={vi.fn()} hinzufuegen={vi.fn()} />);
    const liste = (await screen.findByRole("combobox", { name: deCommon.settings.airline.andere })) as HTMLSelectElement;
    // Die aktive steht nicht in der Liste, sondern als Kasten darüber.
    expect(Array.from(liste.options).map((o) => o.textContent)).not.toContain("German Sky Group");
    expect(document.querySelector('[aria-current="true"]')!.textContent).toContain("German Sky Group");
    // Keine Knopfzeile je Airline mehr.
    expect(screen.queryByRole("button", { name: /Chartergroup VA/ })).toBeNull();
  });

  it("bleibt bei vielen Airlines eine einzige Liste", async () => {
    lage.airlines = [
      ...mitSchluessel(),
      ...Array.from({ length: 10 }, (_, i) => ({ kennung: `va${i}`, name: `Airline ${i}`, angemeldet: false, aktiv: false })),
    ];
    render(<AirlineWechsel flugLaeuft={false} nachWechsel={vi.fn()} hinzufuegen={vi.fn()} />);
    const liste = (await screen.findByRole("combobox", { name: deCommon.settings.airline.andere })) as HTMLSelectElement;
    expect(liste.options.length).toBe(12); // „Airline wählen …“ + Chartergroup + 10
    expect(screen.getAllByRole("button")).toHaveLength(1);
  });

  it("wechselt zur anderen Airline und lädt danach die Sitzung", async () => {
    lage.airlines = mitSchluessel();
    const nach = vi.fn();
    render(<AirlineWechsel flugLaeuft={false} nachWechsel={nach} hinzufuegen={vi.fn()} />);
    const knopf = (await screen.findByRole("button", { name: deCommon.settings.airline.wechseln })) as HTMLButtonElement;
    expect(knopf.disabled).toBe(true); // erst wählen
    await waehle("chg");
    expect(knopf.disabled).toBe(false);
    fireEvent.click(knopf);
    await waitFor(() => expect(nach).toHaveBeenCalled());
    expect(invokeMock).toHaveBeenCalledWith("profil_wechseln", { airline: "chg" });
  });

  it("während eines Flugs gesperrt", async () => {
    const nach = vi.fn();
    render(<AirlineWechsel flugLaeuft nachWechsel={nach} hinzufuegen={vi.fn()} />);
    const liste = (await screen.findByRole("combobox", { name: deCommon.settings.airline.andere })) as HTMLSelectElement;
    expect(liste.disabled).toBe(true);
    expect((screen.getByRole("button") as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByText(deCommon.settings.airline.gesperrt)).toBeTruthy();
    expect(invokeMock).not.toHaveBeenCalledWith("profil_wechseln", expect.anything());
  });

  it("lehnt der Kern ab, bleibt die Sitzung und der Grund wird gezeigt", async () => {
    lage.wechselFehler = { code: "flight_active", message: "x" };
    lage.airlines = mitSchluessel();
    const nach = vi.fn();
    render(<AirlineWechsel flugLaeuft={false} nachWechsel={nach} hinzufuegen={vi.fn()} />);
    await waehle("chg");
    fireEvent.click(screen.getByRole("button", { name: deCommon.settings.airline.wechseln }));
    expect((await screen.findByRole("alert")).textContent).toBe(deCommon.login.error.flight_active);
    expect(nach).not.toHaveBeenCalled();
  });

  it("nur eine Airline oder älterer Kern: nichts anzeigen", async () => {
    lage.faehigkeiten = [];
    const { container } = render(<AirlineWechsel flugLaeuft={false} nachWechsel={vi.fn()} hinzufuegen={vi.fn()} />);
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("paket_info"));
    expect(container.innerHTML).toBe("");
  });
});
