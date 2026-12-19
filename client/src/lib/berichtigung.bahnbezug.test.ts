// Berichtigung mit Bahnbezug (19.12.2026, BTX 581 EETN 08): Spur-Nullpunkt
// und Schwellenfelder gehen mit, sonst liegt die Spur der Bahnansicht 239 m
// neben der Aufsetzmarke.
import { describe, expect, it } from "vitest";
import { berichtigungAus, mitBerichtigung } from "./berichtigung";
import { MOCK_LANDING_OPTIONS } from "../dev/mockLandingRecords";
import { mapLandingRecordToV2Props } from "../dev/runwayDiagramV2Mapper";
import type { LandingRecord } from "../components/LandingPanel";

const BTX581 = {
  am: "2026-12-19",
  grund: "Versetzte Schwelle doppelt abgezogen.",
  vorher: { landing_rate_fpm: -183, score_numeric: 63 },
  werte: {
    score_numeric: 99,
    td_distance_from_threshold_m: 185.17,
    spur_nullpunkt_versatz_m: 0,
    pre_displaced_threshold: false,
    td_in_tdz: true,
    aim_delta_m: -214.83,
    aim_class: "short",
  },
};

describe("Berichtigung mit Bahnbezug", () => {
  it("übernimmt Spur-Nullpunkt und Schwellenfelder", () => {
    const b = berichtigungAus(BTX581)!;
    expect(b.werte).toEqual(BTX581.werte);
  });

  it("Bahnansicht: Spur-Nullpunkt kommt aus der Berichtigung", () => {
    const vorher = {
      ...(MOCK_LANDING_OPTIONS[0]!.build() as unknown as LandingRecord),
      td_distance_from_threshold_m: -53.8,
      spur_nullpunkt_versatz_m: 238.96,
      pre_displaced_threshold: true,
    } as LandingRecord;
    const r = mitBerichtigung(vorher, berichtigungAus(BTX581));
    expect(r.spur_nullpunkt_versatz_m).toBe(0);
    expect(r.pre_displaced_threshold).toBe(false);
    const props = mapLandingRecordToV2Props(r);
    expect(props?.spur_nullpunkt_versatz_m).toBe(0);
    expect(props?.td_distance_from_threshold_m).toBeCloseTo(185.17, 2);
  });
});
