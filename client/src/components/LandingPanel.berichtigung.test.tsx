// Berichtigung (06.12.2026, KgJV): der Client holt die Berichtigungen seiner
// Fluege von live und legt sie mit derselben Funktion wie die Webapp ueber
// Liste und Detail; ohne Netz gilt die zuletzt geholte Antwort.
import { describe, it, expect, beforeAll, afterEach, vi } from "vitest";
import { render, screen, cleanup, act, fireEvent } from "@testing-library/react";
import i18next from "i18next";
import { initReactI18next } from "react-i18next";
import deCommon from "../../../bundle/texte/de.json";
import type { LandingRecord } from "./LandingPanel";

const invokeMock = vi.fn();
vi.mock("../lib/ipc", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
  istSimTablet: () => false,
}));

import { BERICHTIGUNGEN_SPEICHER, berichtigungenSpeicher, LandingPanel } from "./LandingPanel";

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

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
  localStorage.clear();
});

function record(over: Partial<LandingRecord>): LandingRecord {
  return {
    pirep_id: "id",
    touchdown_at: "2026-08-03T19:53:43.561494400Z",
    recorded_at: "2026-08-03T19:53:43.561494400Z",
    flight_number: "0000",
    airline_icao: "GS",
    dpt_airport: "EDDH",
    arr_airport: "LOWS",
    touchdown_airport: null,
    touchdown_airport_source: null,
    touchdown_distance_to_destination_nm: null,
    touchdown_nearest_distance_nm: null,
    aircraft_registration: null,
    aircraft_icao: "A320",
    aircraft_title: null,
    sim_kind: null,
    score_numeric: 94,
    score_label: "acceptable",
    grade_letter: "A",
    landing_rate_fpm: -150,
    landing_peak_vs_fpm: null,
    landing_g_force: null,
    landing_peak_g_force: null,
    landing_pitch_deg: null,
    landing_bank_deg: null,
    landing_speed_kt: null,
    landing_heading_deg: null,
    landing_weight_kg: null,
    touchdown_sideslip_deg: null,
    bounce_count: 0,
    headwind_kt: null,
    crosswind_kt: null,
    approach_vs_stddev_fpm: null,
    approach_bank_stddev_deg: null,
    rollout_distance_m: null,
    planned_block_fuel_kg: null,
    planned_burn_kg: null,
    planned_tow_kg: null,
    planned_ldw_kg: null,
    planned_zfw_kg: null,
    actual_trip_burn_kg: null,
    fuel_efficiency_kg_diff: null,
    fuel_efficiency_pct: null,
    takeoff_weight_kg: null,
    takeoff_fuel_kg: null,
    landing_fuel_kg: null,
    block_fuel_kg: null,
    runway_match: null,
    touchdown_profile: [],
    approach_samples: [],
    ...over,
  } as LandingRecord;
}

const KGJV = record({ pirep_id: "KgJV", flight_number: "566", airline_icao: "LO", score_numeric: 75, grade_letter: "B", landing_rate_fpm: -348, bounce_count: 1 });
const ANTWORT = {
  berichtigungen: [{
    pirep_id: "KgJV",
    berichtigung: {
      am: "2026-12-06", grund: "Mehrfachkontakt nachgerechnet.",
      vorher: { landing_rate_fpm: -347.8, score_numeric: 75 },
      werte: { score_numeric: 0, grade_letter: "F", score_label: "severe", landing_rate_fpm: -1261.9, bounce_count: 2 },
    },
  }],
};

// `landing_berichtigungen` (H2): Piloten-ID + Antwort (null = nicht geholt).
function server(live: () => Promise<unknown>, pilotId: number | null = 7) {
  invokeMock.mockImplementation((cmd: string, args?: { pirepId?: string }) => {
    if (cmd === "landing_list") return Promise.resolve([KGJV]);
    if (cmd === "landing_get_current") return Promise.resolve(null);
    if (cmd === "landing_list_stand") return Promise.resolve("1");
    if (cmd === "landing_get") return Promise.resolve(args?.pirepId === "KgJV" ? KGJV : null);
    if (cmd === "landing_berichtigungen")
      return live().then((antwort) => ({ pilot_id: pilotId, antwort }), () => ({ pilot_id: pilotId, antwort: null }));
    return Promise.resolve(null);
  });
}
async function warten() {
  for (let i = 0; i < 6; i++) await act(async () => { await Promise.resolve(); });
}
const vermerk = () => document.querySelector("[data-testid=berichtigung-vermerk]")?.textContent ?? null;

describe("LandingPanel — Berichtigung von live", () => {
  it("Gegenprobe ohne Berichtigung: Liste zeigt 75 und -348", async () => {
    server(() => Promise.resolve({ berichtigungen: [] }));
    render(<LandingPanel />);
    await warten();
    expect(screen.getByText(/LO566/)).toBeInTheDocument();
    expect(document.body.textContent).toContain("-348");
    expect(document.body.textContent).not.toContain("-1.262");
    expect(document.body.textContent).toContain("75/100");
  });

  it("Liste und Detail zeigen die berichtigten Werte und den Vermerk; die Antwort wird gemerkt", async () => {
    server(() => Promise.resolve(ANTWORT));
    render(<LandingPanel />);
    await warten();
    expect(document.body.textContent).toContain("-1.262");
    expect(document.body.textContent).toContain("0/100F");
    expect(document.body.textContent).not.toContain("-348");
    expect(JSON.parse(localStorage.getItem(berichtigungenSpeicher(7))!)).toEqual(ANTWORT);
    fireEvent.click(screen.getByText(/LO566/));
    await warten();
    expect(vermerk()).toBe("Berichtigt am 06.12.2026: Mehrfachkontakt nachgerechnet. Vorher: -348 fpm · 75/100.");
    expect(document.querySelector(".landing-headline")?.textContent).toContain("0/100");
  });

  it("ohne Netz: die gemerkte Berichtigung desselben Piloten gilt weiter", async () => {
    localStorage.setItem(berichtigungenSpeicher(7), JSON.stringify(ANTWORT));
    server(() => Promise.reject(new Error("offline")));
    render(<LandingPanel />);
    await warten();
    expect(document.body.textContent).toContain("-1.262");
    expect(JSON.parse(localStorage.getItem(berichtigungenSpeicher(7))!)).toEqual(ANTWORT);
  });

  it("H2: ein anderer Pilot am selben Rechner sieht den Merker des vorigen nicht", async () => {
    localStorage.clear();
    localStorage.setItem(berichtigungenSpeicher(7), JSON.stringify(ANTWORT));
    localStorage.setItem(BERICHTIGUNGEN_SPEICHER, JSON.stringify(ANTWORT)); // alter, kontoloser Merker
    server(() => Promise.reject(new Error("offline")), 8);
    render(<LandingPanel />);
    await warten();
    expect(document.body.textContent).toContain("-348");
    expect(document.body.textContent).not.toContain("-1.262");
    expect(localStorage.getItem(BERICHTIGUNGEN_SPEICHER)).toBeNull();
  });

  it("H2: ohne angemeldeten Piloten wird nichts gezeigt und nichts gemerkt", async () => {
    localStorage.clear();
    localStorage.setItem(berichtigungenSpeicher(7), JSON.stringify(ANTWORT));
    server(() => Promise.resolve(ANTWORT), null);
    render(<LandingPanel />);
    await warten();
    expect(document.body.textContent).not.toContain("-1.262");
  });
});
