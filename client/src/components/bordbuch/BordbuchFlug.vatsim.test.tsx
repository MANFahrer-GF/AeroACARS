// Bordbuch: VATSIM-Rufzeichen und Online-Zeit je Flug (vPilot-Brücke).
import { describe, it, expect, beforeAll } from "vitest";
import { render, screen } from "@testing-library/react";
import i18next from "i18next";
import { initReactI18next } from "react-i18next";
import deCommon from "../../../../bundle/texte/de.json";
import { dauerText, type Eintrag } from "../../lib/bordbuch";
import { BordbuchFlug } from "./BordbuchFlug";

beforeAll(async () => {
  if (!i18next.isInitialized) {
    await i18next.use(initReactI18next).init({
      lng: "de", resources: { de: { common: deCommon } }, defaultNS: "common", interpolation: { escapeValue: false },
    });
  }
});

const eintrag = (teil: Partial<Eintrag> = {}): Eintrag => ({
  schema: 1, pirep_id: "p1", erstellt_at: "2026-12-08T17:00:00Z", updated_at: "2026-12-08T19:00:00Z",
  client_version: "3.2.7", flug: { callsign: "DLH 4AB", dep: "EDDF", arr: "LOWW", muster: "A320", titel: null },
  klasse: "airliner", klasse_quelle: "profil", regelwerk: "ifr", nacht_start: false, nacht_landung: false,
  zeitquelle: "sim", eingeschaltet: [], aus_grund: null, punkte: [],
  rollen_max_abflug_kt: 0, rollen_max_ankunft_kt: 0, rolltempo_grenze_kt: 30, profil: [], ...teil,
});
const vatsim = { rufzeichen: "DLH4AB", online_s: 3900, erstmals: "2026-12-08T17:05:00Z", zuletzt: "2026-12-08T18:10:00Z" };

describe("VATSIM im Bordbuch", () => {
  it("Dauer lesbar", () => {
    expect(dauerText(3900)).toBe("1 h 05 min");
    expect(dauerText(720)).toBe("12 min");
    expect(dauerText(30)).toBe("0 min");
  });
  it("Zeile erscheint mit VATSIM, ohne nicht", () => {
    const { rerender } = render(<BordbuchFlug eintrag={eintrag({ vatsim })} />);
    expect(screen.getByText("VATSIM: DLH4AB, 1 h 05 min online")).toBeInTheDocument();
    rerender(<BordbuchFlug eintrag={eintrag()} />);
    expect(screen.queryByText(/VATSIM:/)).toBeNull();
  });
  it("auch wenn das Bordbuch für den Flug aus ist (GA/VFR)", () => {
    render(<BordbuchFlug eintrag={eintrag({ vatsim, aus_grund: "ga" })} />);
    expect(screen.getByText("VATSIM: DLH4AB, 1 h 05 min online")).toBeInTheDocument();
  });
});
