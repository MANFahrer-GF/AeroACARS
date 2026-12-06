// Absturz ist Absturz (06.12.2026): Das Landungsdetail des Clients zeigt die
// Unfallzeit genau wie die Webapp (webapp/src/__tests__/unfallAnzeige.test.tsx):
// „Zeit: 10:05 UTC“, Art „Harter Aufschlag“; ohne Zeit keine Zeile.
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { cleanup, render } from "@testing-library/react";
import i18next from "i18next";
import { initReactI18next } from "react-i18next";
import deCommon from "../../../bundle/texte/de.json";
import { AccidentBanner } from "./LandungsBewertung";
import type { LandingRecord } from "../lib/landungsDatensatz";

beforeAll(async () => {
  if (!i18next.isInitialized) {
    await i18next.use(initReactI18next).init({
      lng: "de",
      resources: { de: { common: deCommon } },
      defaultNS: "common",
      interpolation: { escapeValue: false },
    });
  }
  await i18next.changeLanguage("de");
});
beforeEach(() => cleanup());

const UNFALL = {
  accident: true,
  accident_kind: "impact",
  accident_confidence: "high",
  accident_reasons: [],
  accident_at: new Date(Date.UTC(2026, 11, 6, 10, 5, 30)).toISOString(),
} as unknown as LandingRecord;

describe("Unfallzeit im Landungsdetail des Clients", () => {
  it("zeigt Art und Zeit in UTC wie die Webapp", () => {
    const { getByTestId, container } = render(<AccidentBanner record={UNFALL} />);
    expect(container.textContent).toContain("Harter Aufschlag");
    expect(getByTestId("accident-zeit").textContent).toBe("Zeit: 10:05 UTC");
  });

  it("ohne Unfallzeit keine Zeile", () => {
    const { queryByTestId } = render(<AccidentBanner record={{ ...UNFALL, accident_at: null }} />);
    expect(queryByTestId("accident-zeit")).toBeNull();
  });
});
