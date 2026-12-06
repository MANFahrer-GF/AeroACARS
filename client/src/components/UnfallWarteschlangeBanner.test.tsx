// Hängender Unfall-Eintrag — Nachprüfung B1 (Fable-Hinweis): Die Meldung eines
// eingereihten Unfall-PIREP ist noch nicht beim Live-Server. Der Pilot sieht
// das als Karte, nicht nur im Log; sie geht weg, sobald die Meldung zugestellt ist.
import { describe, it, expect, beforeAll, beforeEach, afterEach, vi } from "vitest";
import { act, cleanup, render, screen } from "@testing-library/react";
import i18next from "i18next";
import { initReactI18next } from "react-i18next";
import deCommon from "../../../bundle/texte/de.json";
import enCommon from "../../../bundle/texte/en.json";
import itCommon from "../../../bundle/texte/it.json";

const invokeMock = vi.fn();
vi.mock("../lib/ipc", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
  formatIpcError: (e: unknown) => String(e),
}));

import { UnfallWarteschlangeBanner, UNFALL_WARTESCHLANGE_TAKT_MS } from "./UnfallWarteschlangeBanner";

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
  vi.useFakeTimers();
});
afterEach(() => vi.useRealTimers());

const MICHEL = {
  pirep_id: "o0VYx4j8bxG28nm6",
  airline_icao: "LOT",
  flight_number: "566",
  dpt_airport: "LHBP",
  arr_airport: "EPWA",
  queued_at: "2026-12-06T10:00:00Z",
};

async function rendern() {
  render(<UnfallWarteschlangeBanner />);
  await act(async () => {
    await Promise.resolve();
  });
}

describe("UnfallWarteschlangeBanner", () => {
  it("zeigt einen hängenden Unfall-Eintrag mit Flug, Strecke, Ausweg und PIREP-ID", async () => {
    invokeMock.mockResolvedValue([MICHEL]);
    await rendern();
    expect(invokeMock).toHaveBeenCalledWith("unfall_warteschlange_offen");
    const karte = screen.getByTestId("unfall-warteschlange-banner");
    expect(karte.textContent).toContain("Absturz noch nicht an den Server gemeldet");
    expect(karte.textContent).toContain("LOT566");
    expect(karte.textContent).toContain("LHBP–EPWA");
    expect(karte.textContent).toContain("ab- und wieder anmelden");
    expect(karte.textContent).toContain("o0VYx4j8bxG28nm6");
  });

  it("zeigt nichts, wenn keine Meldung offen ist", async () => {
    invokeMock.mockResolvedValue([]);
    await rendern();
    expect(screen.queryByTestId("unfall-warteschlange-banner")).toBeNull();
  });

  it("verschwindet, sobald die Meldung zugestellt ist", async () => {
    invokeMock.mockResolvedValueOnce([MICHEL]).mockResolvedValue([]);
    await rendern();
    expect(screen.getByTestId("unfall-warteschlange-banner")).toBeTruthy();
    await act(async () => {
      vi.advanceTimersByTime(UNFALL_WARTESCHLANGE_TAKT_MS);
      await Promise.resolve();
    });
    expect(screen.queryByTestId("unfall-warteschlange-banner")).toBeNull();
  });

  it("eine gescheiterte Abfrage blendet die Karte nicht fälschlich aus", async () => {
    invokeMock.mockResolvedValueOnce([MICHEL]).mockRejectedValue(new Error("weg"));
    await rendern();
    await act(async () => {
      vi.advanceTimersByTime(UNFALL_WARTESCHLANGE_TAKT_MS);
      await Promise.resolve();
    });
    expect(screen.getByTestId("unfall-warteschlange-banner")).toBeTruthy();
  });

  it("die Texte gibt es in allen drei Sprachen", () => {
    for (const texte of [deCommon, enCommon, itCommon]) {
      const u = (texte as Record<string, Record<string, string>>).unfall;
      for (const k of ["warteschlange_titel", "warteschlange_text", "warteschlange_tipp"]) {
        expect(u[k], k).toBeTruthy();
      }
      expect(u.warteschlange_text).toContain("{{flug}}");
      expect(u.warteschlange_tipp).toContain("{{pirep}}");
    }
  });
});
