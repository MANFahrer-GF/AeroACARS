// Rangabzeichen im Logbuch: Es liegt auf der Webseite der Airline. Bei
// Partnern laedt es nicht (die Client-CSP erlaubt nur GSG-Bilder) – dann kein
// kaputtes Bild, der Rang steht weiter als Text da (19.12.2026, Air Child).
import { describe, it, expect, beforeAll, vi } from "vitest";
import { render, screen, fireEvent, waitFor } from "@testing-library/react";
import i18next from "i18next";
import { initReactI18next } from "react-i18next";
import deCommon from "../../../bundle/texte/de.json";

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

vi.mock("../lib/ipc", () => ({
  invoke: (cmd: string) => {
    if (cmd === "logbook_stats") return Promise.resolve({ total_flights: 1, rank: "Senior First Officer", rank_image: "https://www.air-child.aero/rang.png" });
    if (cmd === "logbook_pireps") return Promise.resolve({ total: 0, items: [] });
    if (cmd === "pirep_pruefstatus" || cmd === "bordbuch_liste" || cmd === "uploads_ausstehend") return Promise.resolve([]);
    if (cmd === "bordbuch_einstellungen_holen") return Promise.resolve({ regeln: {} });
    return Promise.resolve(null);
  },
  listen: () => Promise.resolve(() => {}),
}));

vi.mock("maplibre-gl", () => ({ default: {} }));

import { LogbookView } from "./LogbookView";

describe("LogbookView – Rangabzeichen", () => {
  it("lädt das Bild nicht, verschwindet es; der Rang bleibt als Text", async () => {
    const { container } = render(<LogbookView />);
    await screen.findByText("Senior First Officer");
    const bild = await waitFor(() => {
      const b = container.querySelector(".aa-lb-rankcard img");
      expect(b).not.toBeNull();
      return b as HTMLImageElement;
    });
    expect(bild.getAttribute("src")).toBe("https://www.air-child.aero/rang.png");
    fireEvent.error(bild);
    await waitFor(() => expect(container.querySelector(".aa-lb-rankcard img")).toBeNull());
    expect(screen.getByText("Senior First Officer")).toBeTruthy();
  });
});
