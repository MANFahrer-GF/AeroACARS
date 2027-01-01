// Update-Band (01.01.2027, Thomas: „einfach zu viele Klicks“): sofort da, ein
// Klick installiert.
import { describe, it, expect, beforeAll, vi } from "vitest";
import { render, screen, fireEvent } from "@testing-library/react";
import i18next from "i18next";
import { initReactI18next } from "react-i18next";
import deCommon from "../../../bundle/texte/de.json";
import { UpdateBanner, updateBandSichtbar } from "./UpdateBanner";
import type { UseUpdateCheckerResult } from "../hooks/useUpdateChecker";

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

const checker = (ueber: Partial<UseUpdateCheckerResult> = {}): UseUpdateCheckerResult => ({
  update: { version: "3.3.16", body: "" } as UseUpdateCheckerResult["update"],
  stage: "fresh",
  installing: false,
  progress: null,
  snoozeBanner: vi.fn(),
  bannerSnoozed: false,
  installAndRelaunch: vi.fn(async () => undefined),
  pflichtUpdate: false,
  installationGescheitert: false,
  ...ueber,
});

describe("UpdateBanner", () => {
  it("frisch gefundenes Update: Band steht sofort, ein Klick installiert", () => {
    const c = checker();
    render(<UpdateBanner checker={c} activePhase={null} flugUngeklaert={false} onAenderungen={vi.fn()} />);
    fireEvent.click(screen.getByText("Jetzt aktualisieren"));
    expect(c.installAndRelaunch).toHaveBeenCalledTimes(1);
  });

  it("„Alle Änderungen“ öffnet den Text der neuen Version, installiert nichts", () => {
    const c = checker();
    const auf = vi.fn();
    render(<UpdateBanner checker={c} activePhase={null} flugUngeklaert={false} onAenderungen={auf} />);
    fireEvent.click(screen.getByText("Alle Änderungen"));
    expect(auf).toHaveBeenCalledWith("3.3.16");
    expect(c.installAndRelaunch).not.toHaveBeenCalled();
  });

  it("im Flug, nach „Später“ und ohne Update: kein Band", () => {
    expect(updateBandSichtbar(checker(), "cruise", false)).toBe(false);
    expect(updateBandSichtbar(checker({ bannerSnoozed: true }), null, false)).toBe(false);
    expect(updateBandSichtbar(checker({ update: null }), null, false)).toBe(false);
    expect(updateBandSichtbar(checker(), "boarding", false)).toBe(true);
    // Neustart mitten im Flug, Wiederaufnahme noch offen.
    expect(updateBandSichtbar(checker(), null, true)).toBe(false);
    const r = render(<UpdateBanner checker={checker()} activePhase="cruise" flugUngeklaert={false} onAenderungen={vi.fn()} />);
    expect(r.container.textContent).toBe("");
  });
});
