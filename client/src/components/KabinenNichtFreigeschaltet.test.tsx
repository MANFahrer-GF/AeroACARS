import { describe, it, expect, vi, beforeAll, beforeEach } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import i18next from "i18next";
import { initReactI18next } from "react-i18next";
import deCommon from "../../../bundle/texte/de.json";

const { invokeMock } = vi.hoisted(() => ({ invokeMock: vi.fn() }));
vi.mock("../lib/ipc", async (orig) => ({
  ...(await orig<typeof import("../lib/ipc")>()),
  invoke: invokeMock,
}));

import { KabinenSettingsPanel } from "./KabinenSettingsPanel";

const einstellungen = { an: true, zweite_sprache: "airline", echter_name: false, chimes: true, kommandos: true, lautstaerke: 0.8, ausgabe: null, kapitaen_geschlecht: "auto", klang: "lautsprecher", aus: [], reaktionen: true };

function mitZustand(zustand: Record<string, unknown>) {
  invokeMock.mockImplementation((cmd: string) => {
    if (cmd === "kabinen_einstellungen_lesen") return Promise.resolve(einstellungen);
    if (cmd === "kabinen_zustand") return Promise.resolve(zustand);
    if (cmd === "kabinen_ausgabegeraete") return Promise.resolve([]);
    if (cmd === "kabinen_speicher") return Promise.resolve({ bytes: 0, ordner: "" });
    return Promise.resolve(null);
  });
}

beforeAll(async () => {
  await i18next.use(initReactI18next).init({
    lng: "de",
    resources: { de: { common: deCommon } },
    ns: ["common"],
    defaultNS: "common",
    interpolation: { escapeValue: false },
  });
});
beforeEach(() => invokeMock.mockReset());

describe("Kabinenansagen ohne Betreiber-Freigabe", () => {
  it("sperrt den Schalter, blendet alles andere aus und nennt den Grund", async () => {
    mitZustand({ beta: false, kontingent_erschoepft: false, flug_aus: false, nicht_freigeschaltet: true });
    render(<KabinenSettingsPanel />);
    const hinweis = await screen.findByTestId("kabine-nicht-freigeschaltet");
    expect(hinweis.textContent).toContain("nicht erworben");
    const schalter = screen.getByRole("checkbox");
    expect(schalter).toBeDisabled();
    expect(schalter).not.toBeChecked();
    expect(screen.getAllByRole("checkbox")).toHaveLength(1);
    expect(screen.queryByRole("combobox")).toBeNull();
  });

  it("Gegenprobe: freigeschaltet bleibt der Schalter bedienbar", async () => {
    mitZustand({ beta: true, kontingent_erschoepft: false, flug_aus: false, nicht_freigeschaltet: false });
    render(<KabinenSettingsPanel />);
    await waitFor(() => expect(screen.getByTestId("kabine-beta-status").textContent).not.toBe(""));
    expect(screen.queryByTestId("kabine-nicht-freigeschaltet")).toBeNull();
    expect(screen.getAllByRole("checkbox")[0]).toBeEnabled();
  });
});
