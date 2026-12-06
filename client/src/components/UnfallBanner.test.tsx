// Unfall-Karte — „Absturz ist Absturz" (Thomas 06.12.2026), Anlass Michel
// LOT 566: Absturz kurz nach dem Start, danach Weiterfliegen und Verwerfen
// angeboten, der Flug verschwand. Geprüft an den echten Komponenten: die
// Karte hat genau einen Ausgang, und die anderen Banner bieten nichts an,
// was das Backend verweigert.
import { describe, it, expect, beforeAll, beforeEach, vi } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import i18next from "i18next";
import { initReactI18next } from "react-i18next";
import deCommon from "../../../bundle/texte/de.json";
import type { ActiveFlightInfo } from "../types";

const invokeMock = vi.fn();
vi.mock("../lib/ipc", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
  formatIpcError: (e: unknown) => String(e),
}));

import { UnfallBanner } from "./UnfallBanner";
import { SprungBanner } from "./SprungBanner";

beforeAll(async () => {
  if (!i18next.isInitialized) {
    await i18next.use(initReactI18next).init({
      lng: "de",
      resources: { de: { common: deCommon } },
      defaultNS: "common",
      interpolation: { escapeValue: false },
    });
  }
});

beforeEach(() => {
  cleanup();
  invokeMock.mockReset();
  invokeMock.mockResolvedValue(undefined);
});

const MICHEL = {
  pirep_id: "o0VYx4j8bxG28nm6",
  flight_number: "566",
  callsign: null,
  airline_icao: "LOT",
  dpt_airport: "LHBP",
  arr_airport: "EPWA",
  phase: "climb",
  was_just_resumed: false,
  divert_hint: null,
  abgabe_sperre: "unfall",
  accident_detected: true,
  accident_kind: "sim_crash",
  accident_confidence: "high",
  accident_reasons: ["crash_source=xplane_crash_dataref"],
  accident_at: "2026-12-06T13:41:39Z",
} as unknown as ActiveFlightInfo;

const eingereicht = vi.fn();
const abgeschlossen = vi.fn();

function zeige(patch: Partial<ActiveFlightInfo> = {}) {
  eingereicht.mockReset();
  abgeschlossen.mockReset();
  return render(
    <UnfallBanner activeFlight={{ ...MICHEL, ...patch }} onFiledSuccess={eingereicht} onAbgeschlossen={abgeschlossen} />,
  );
}

describe("Unfall-Karte", () => {
  it("erscheint bei bestätigtem Absturz, mit Uhrzeit, ohne Verwerfen", () => {
    zeige();
    expect(screen.getByTestId("unfall-banner")).toBeTruthy();
    expect(screen.getByText("Absturz erkannt")).toBeTruthy();
    expect(screen.getByText(/13:41 UTC/)).toBeTruthy();
    expect(screen.queryByText(/verwerfen/i)).toBeNull();
    expect(screen.queryByText(/fortsetzen/i)).toBeNull();
  });

  it("fehlt ohne Absturz und bei blossem Verdacht", () => {
    zeige({ accident_detected: false, accident_confidence: "medium" } as Partial<ActiveFlightInfo>);
    expect(screen.queryByTestId("unfall-banner")).toBeNull();
  });

  it("Sim-Absturz: einziger Knopf „Unfall einreichen“, kein Widerspruch (E5)", () => {
    zeige();
    expect(screen.getAllByRole("button").map((b) => b.textContent)).toEqual(["Unfall einreichen"]);
  });

  it("Heuristik-Absturz: Widerspruch „harte Landung“ möglich", () => {
    zeige({ accident_kind: "impact" } as Partial<ActiveFlightInfo>);
    expect(screen.getByText("Es war nur eine harte Landung")).toBeTruthy();
  });

  it("reicht mit Schilderung als Unfall ein und meldet Erfolg", async () => {
    zeige();
    await userEvent.type(screen.getByRole("textbox"), "  Kontrolle im Steigflug verloren  ");
    await userEvent.click(screen.getByText("Unfall einreichen"));
    expect(invokeMock).toHaveBeenCalledWith("flight_end", {
      unfallSchilderung: "Kontrolle im Steigflug verloren",
      accidentDecision: "as_accident",
    });
    expect(eingereicht).toHaveBeenCalledWith(
      expect.objectContaining({ kind: "filed", dpt: "LHBP", arr: "EPWA" }),
    );
  });

  it("leere Schilderung geht als null", async () => {
    zeige();
    await userEvent.click(screen.getByText("Unfall einreichen"));
    expect(invokeMock).toHaveBeenCalledWith("flight_end", {
      unfallSchilderung: null,
      accidentDecision: "as_accident",
    });
  });

  it("Widerspruch schickt as_hard_landing", async () => {
    zeige({ accident_kind: "impact" } as Partial<ActiveFlightInfo>);
    await userEvent.click(screen.getByText("Es war nur eine harte Landung"));
    expect(invokeMock).toHaveBeenCalledWith("flight_end", {
      unfallSchilderung: null,
      accidentDecision: "as_hard_landing",
    });
  });

  it("Widerspruch auf anderem Platz schickt den Divert mit (N6)", async () => {
    zeige({
      accident_kind: "impact",
      divert_hint: { actual_icao: "LHBP", planned_arr_icao: "EPWA" },
    } as unknown as Partial<ActiveFlightInfo>);
    await userEvent.click(screen.getByText("Es war nur eine harte Landung"));
    expect(invokeMock).toHaveBeenCalledWith("flight_end", {
      unfallSchilderung: null,
      accidentDecision: "as_hard_landing",
      divertTo: "LHBP",
      divertReason: "Harte Landung auf anderem Platz (Unfall-Erkennung widersprochen)",
    });
  });

  it("Unfall-Abgabe schickt keinen Divert, auch mit Hinweis (Backend bestimmt den Platz)", async () => {
    zeige({
      accident_kind: "impact",
      divert_hint: { actual_icao: "LHBP", planned_arr_icao: "EPWA" },
    } as unknown as Partial<ActiveFlightInfo>);
    await userEvent.click(screen.getByText("Unfall einreichen"));
    expect(invokeMock).toHaveBeenCalledWith("flight_end", {
      unfallSchilderung: null,
      accidentDecision: "as_accident",
    });
  });

  it("PIREP beim Server entfernt: nur „Flug abschließen“, ruft flight_forget (O2)", async () => {
    zeige({ unfall_pirep_entfernt: true } as Partial<ActiveFlightInfo>);
    expect(screen.getAllByRole("button").map((b) => b.textContent)).toEqual(["Flug abschließen"]);
    expect(screen.queryByRole("textbox")).toBeNull();
    await userEvent.click(screen.getByText("Flug abschließen"));
    expect(invokeMock).toHaveBeenCalledWith("flight_forget");
    expect(abgeschlossen).toHaveBeenCalled();
  });

  it("Fehler pirep_entfernt beim Einreichen schaltet auf „Flug abschließen“ um", async () => {
    invokeMock.mockRejectedValueOnce({ code: "pirep_entfernt", message: "phpVMS führt diesen PIREP nicht mehr" });
    zeige();
    await userEvent.click(screen.getByText("Unfall einreichen"));
    expect(await screen.findByText("Flug abschließen")).toBeTruthy();
    expect(screen.queryByText("Unfall einreichen")).toBeNull();
  });

  it("Abschließen verweigert (noch nicht gemeldet): Fehler sichtbar, Karte bleibt", async () => {
    invokeMock.mockRejectedValueOnce({ code: "unfall_nicht_gemeldet", message: "noch nicht beim Server" });
    zeige({ unfall_pirep_entfernt: true } as Partial<ActiveFlightInfo>);
    await userEvent.click(screen.getByText("Flug abschließen"));
    expect(await screen.findByText("noch nicht beim Server")).toBeTruthy();
    expect(abgeschlossen).not.toHaveBeenCalled();
  });

  it("Fehler des Backends bleibt sichtbar, kein Erfolg", async () => {
    invokeMock.mockRejectedValueOnce({ code: "x", message: "Netz weg" });
    zeige();
    await userEvent.click(screen.getByText("Unfall einreichen"));
    expect(await screen.findByText("Netz weg")).toBeTruthy();
    expect(eingereicht).not.toHaveBeenCalled();
  });
});

describe("Sprung-Banner bei Unfall", () => {
  it("bleibt weg, auch in Arrived (sonst „Bitte entscheide“ mit Verwerfen)", () => {
    render(
      <SprungBanner
        activeFlight={{ ...MICHEL, phase: "arrived", accident_kind: "impact" } as ActiveFlightInfo}
        onFiledSuccess={() => {}}
        onDiscarded={() => {}}
      />,
    );
    expect(screen.queryByTestId("sprung-banner")).toBeNull();
  });

  it("Gegenprobe: ohne Unfall mit unbekanntem Code erscheint er", () => {
    render(
      <SprungBanner
        activeFlight={{
          ...MICHEL,
          phase: "arrived",
          accident_detected: false,
          abgabe_sperre: "neu" as unknown as "sprung",
        } as ActiveFlightInfo}
        onFiledSuccess={() => {}}
        onDiscarded={() => {}}
      />,
    );
    expect(screen.getByTestId("sprung-banner")).toBeTruthy();
  });
});
