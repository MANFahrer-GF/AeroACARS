// Unfall-Fehler in der Sprache des Piloten (Thomas 06.12.: „Live und AeroACARS
// sprechen eine Sprache“). Das Backend schickt den Schlüssel in
// `details.schluessel`; `uebersetzterFehler` macht daraus den Text — für jede
// Anzeige an einer Stelle.
import { describe, it, expect, beforeAll } from "vitest";
import i18next from "i18next";
import de from "../../../bundle/texte/de.json";
import en from "../../../bundle/texte/en.json";
import it_ from "../../../bundle/texte/it.json";
import { uebersetzterFehler } from "./ipc";

const UNFALL_ANDERER_FLUG = {
  code: "unfall_offen",
  message: "Auf diesem Rechner liegt noch Flug 566 mit einem Absturz. …",
  details: { schluessel: "unfall.fehler.anderer_flug", werte: { nr: "566" } },
};

beforeAll(async () => {
  await i18next.init({
    lng: "en",
    resources: { de: { common: de }, en: { common: en }, it: { common: it_ } },
    defaultNS: "common",
    interpolation: { escapeValue: false },
  });
});

describe("uebersetzterFehler", () => {
  it("übersetzt einen Unfall-Fehler mit Werten in die Sprache des Piloten", async () => {
    await i18next.changeLanguage("en");
    const e = uebersetzterFehler(UNFALL_ANDERER_FLUG) as { code: string; message: string };
    expect(e.code).toBe("unfall_offen");
    expect(e.message).toBe(
      "Flight 566 with an accident is still stored on this computer. Please take over that flight first and file the accident.",
    );
    await i18next.changeLanguage("it");
    expect((uebersetzterFehler(UNFALL_ANDERER_FLUG) as { message: string }).message).toContain("volo 566");
    await i18next.changeLanguage("de");
    expect((uebersetzterFehler(UNFALL_ANDERER_FLUG) as { message: string }).message).toContain("Flug 566");
  });

  it("lässt Fehler ohne Schlüssel oder mit unbekanntem Schlüssel unverändert", () => {
    const ohne = { code: "phpvms_error", message: "Server weg" };
    expect(uebersetzterFehler(ohne)).toBe(ohne);
    const unbekannt = { code: "x", message: "roh", details: { schluessel: "gibt.es.nicht" } };
    expect(uebersetzterFehler(unbekannt)).toBe(unbekannt);
    expect(uebersetzterFehler("text")).toBe("text");
  });
});
