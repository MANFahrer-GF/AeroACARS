// Landeepisode (06.12.2026), Konzept Kap. 4a D1/D2/D6/D7: Ablauf der Landung
// erscheint nur bei mehr als einem Kontakt, markiert den gewerteten, und der
// Hinweis „Mehrfachkontakt“ kommt nur, wenn der gewertete nicht der erste war.
import { describe, expect, it, vi } from "vitest";
import { cleanup, render } from "@testing-library/react";
import type { LandingRecord } from "../lib/landungsDatensatz";
import { MOCK_LANDING_OPTIONS } from "../dev/mockLandingRecords";
import { bahnPositionM, haertesteSinkrate, hoechsterHopserFt, hopserSpannen, kontakteAufDerBahn, kurvenEndeMs, landeablauf } from "../lib/landeKontakte";
import { scoreBasisVs } from "./SinkrateForensik";
import { KontaktMarken, LandeAblaufKopf } from "./LandeAblauf";
import { landungsMarkenV19 } from "../lib/landungsUrteil";

vi.mock("./InfoBadge", () => ({ InfoBadge: () => null }));
const { TouchdownAbschnitt } = await import("./TouchdownAbschnitt");
const { QuickFlags } = await import("./LandungsBewertung");

// KgJV (LOT 566 EPWA): Kontaktliste aus kgjv_analyse_ab_erstem_kontakt (Rust,
// Ausgabe „KGJV_KONTAKTE“, gerundet).
const KGJV: Partial<LandingRecord> = {
  kontakte: [
    { t_ms: 0, strecke_m: 0, vs_fpm: -1261.9, scored_g: 4.8, hopser_danach_ft: 5.7, hopser_danach_ms: 1936 },
    { t_ms: 2248, strecke_m: 137.8, vs_fpm: -347.8, scored_g: 1.59, hopser_danach_ft: 8.14, hopser_danach_ms: 4907 },
    { t_ms: 10859, strecke_m: 670.9, vs_fpm: -473.5, scored_g: 1.95, hopser_danach_ft: null, hopser_danach_ms: null },
  ],
  haertester_kontakt_index: 0,
  td_distance_from_threshold_m: 135,
};
const basis = () => MOCK_LANDING_OPTIONS[0]!.build() as unknown as LandingRecord;

describe("Ablauf der Landung", () => {
  it("KgJV: drei Zeilen, Kontakt 1 gewertet, Kopf nennt die Werte", () => {
    const { container } = render(<TouchdownAbschnitt record={{ ...basis(), ...KGJV }} />);
    const zeilen = container.querySelectorAll(".lande-ablauf tbody tr");
    expect(zeilen).toHaveLength(3);
    expect(zeilen[0]!.className).toContain("lande-ablauf__haertester");
    expect(zeilen[1]!.className).not.toContain("lande-ablauf__haertester");
    const kopf = container.querySelector(".lande-ablauf__kopf")!.textContent!;
    expect(kopf).toContain("3 Bodenkontakte");
    expect(kopf).toContain("(-1262 fpm, Kontakt 1)");
    expect(kopf).toContain("(4.80 G, Kontakt 1)");
    expect(zeilen[0]!.textContent).toContain("gewertet");
    expect(zeilen[2]!.textContent).toContain("—");
  });
  it("normale Landung und Altbestand: kein Abschnitt", () => {
    for (const extra of [{}, { kontakte: null }, { kontakte: [KGJV.kontakte![0]!], haertester_kontakt_index: 0 }]) {
      const { container } = render(<TouchdownAbschnitt record={{ ...basis(), ...extra }} />);
      expect(container.querySelector(".lande-ablauf")).toBeNull();
    }
  });
  it("höchstes G kann ein anderer Kontakt sein als die härteste Sinkrate", () => {
    const k = KGJV.kontakte!.map((x, i) => (i === 2 ? { ...x, scored_g: 5.1 } : x));
    const a = landeablauf({ kontakte: k, haertester_kontakt_index: 0 })!;
    expect(a.haertester).toBe(0);
    expect(a.hoechstesG).toBe(2);
    const kopf = render(<LandeAblaufKopf record={{ kontakte: k, haertester_kontakt_index: 0 }} />).container.textContent!;
    expect(kopf).toContain("(-1262 fpm, Kontakt 1)");
    expect(kopf).toContain("(5.10 G, Kontakt 3)");
  });
  it("X-Plane: Kopf nennt gemessenes G und das G der Teilnote; MSFS nie, auch bei abweichender Teilnote", () => {
    const sub = (value: string) => [{ key: "g_force", label_key: "landing.sub.g_force", points: 0, score: 0, band: "bad", value, skipped: false }];
    const rec = (value: string, sim_kind: string, score_algorithm_version = 28) =>
      ({ ...KGJV, sub_scores: sub(value), sim_kind, score_algorithm_version }) as never;
    const kopf = (r: never) => {
      const text = render(<LandeAblaufKopf record={r} />).container.textContent!;
      cleanup();
      return text;
    };
    const xp = kopf(rec("2.65 G", "xplane"));
    expect(xp).toContain("(4.80 G, Kontakt 1)");
    expect(xp).toContain("Für die Punkte zählt davon 2.65 G");
    expect(kopf(rec("4.80 G", "xplane"))).not.toContain("Für die Punkte");
    // MSFS rechnet nicht um: eine abweichende Teilnote (Rundung, Altstand) erklärt nie „X-Plane“.
    expect(kopf(rec("1.60 G", "msfs"))).not.toContain("Für die Punkte");
    // Vor Score-Version 19 gab es die Umrechnung nicht.
    expect(kopf(rec("2.65 G", "xplane", 18))).not.toContain("Für die Punkte");
  });
  it("ungültiger Index fällt auf den ersten Kontakt zurück", () => {
    expect(landeablauf({ ...KGJV, haertester_kontakt_index: 9 })!.haertester).toBe(0);
    expect(landeablauf({ ...KGJV, haertester_kontakt_index: 2 })!.haertester).toBe(2);
  });
});

describe("Hinweis Mehrfachkontakt (D6)", () => {
  const hinweise = (extra: Partial<LandingRecord>) =>
    [...render(<QuickFlags record={{ ...basis(), ...extra }} />).container.querySelectorAll(".landing-flag")].map(
      (e) => e.textContent,
    );
  it("nur wenn der gewertete Kontakt nicht der erste war", () => {
    expect(hinweise({ ...KGJV, haertester_kontakt_index: 1 })).toContain("Mehrfachkontakt");
    expect(hinweise(KGJV)).not.toContain("Mehrfachkontakt");
    expect(hinweise({})).not.toContain("Mehrfachkontakt");
  });
});

describe("Landeepisode D1–D6 im Detail", () => {
  it("D2: Bahnspalte = Aufsetzdistanz + Weg; ohne Aufsetzdistanz relativ zu Kontakt 1", () => {
    const k = KGJV.kontakte!;
    expect(bahnPositionM(KGJV, k[1]!)).toBeCloseTo(272.8);
    expect(bahnPositionM({ td_distance_from_threshold_m: null }, k[1]!)).toBeNull();
    const mit = render(<TouchdownAbschnitt record={{ ...basis(), ...KGJV }} />).container;
    expect(mit.querySelectorAll(".lande-ablauf tbody tr")[1]!.textContent).toContain("273 m");
    const ohne = render(<TouchdownAbschnitt record={{ ...basis(), ...KGJV, td_distance_from_threshold_m: null }} />).container;
    expect(ohne.querySelectorAll(".lande-ablauf tbody tr")[1]!.textContent).toContain("138 m nach Kontakt 1");
  });
  it("D1: Kopfzeile nur bei Mehrfachkontakt, mit der Klasse der Sinkraten-Teilnote", () => {
    expect(render(<LandeAblaufKopf record={KGJV} />).container.textContent).toContain("3 Bodenkontakte");
    const mitKlasse = render(
      <LandeAblaufKopf
        record={{ ...KGJV, sub_scores: [{ key: "landing_rate", score: 0, rationale_key: "landing.rat.severe_inspection" } as never] }}
      />,
    ).container.textContent!;
    expect(mitKlasse.startsWith("Schwere Landung — strukturelle Prüfung · 3 Bodenkontakte")).toBe(true);
    expect(render(<LandeAblaufKopf record={{ kontakte: null }} />).container.textContent).toBe("");
  });
  it("D5: Score-Basis ist der haerteste Kontakt, ohne Liste wie bisher die Kante", () => {
    const wieder = { ...KGJV, haertester_kontakt_index: 1, vs_at_edge_fpm: -87, landing_peak_vs_fpm: null, landing_rate_fpm: null };
    expect(haertesteSinkrate(wieder)).toBe(-347.8);
    expect(scoreBasisVs(wieder)).toBe(-347.8);
    expect(scoreBasisVs({ vs_at_edge_fpm: -150, landing_peak_vs_fpm: null, landing_rate_fpm: null })).toBe(-150);
  });
  it("D6: Hopser-Marke nennt den hoechsten Hopser nur mit Kontaktliste", () => {
    const t = (k: string, o?: Record<string, unknown>) => (o ? `${k}:${JSON.stringify(o)}` : k);
    const basisMarken = { subs: [], deckel: null, urteil: null, bounceCount: 2 } as never;
    expect(hoechsterHopserFt(landeablauf(KGJV))).toBe(8.14);
    const mit = landungsMarkenV19({ ...(basisMarken as object), hoechsterHopserFt: 6.1 } as never, t as never);
    expect(mit.map((m) => m.label)).toContain('landing.flag.bounce_episode:{"n":2,"ft":6}');
    const ohne = landungsMarkenV19(basisMarken, t as never);
    expect(ohne.map((m) => m.label)).toContain("landing.flag.bounce × 2");
  });
  it("D3: Kurve reicht bis 3 s nach dem letzten Kontakt, alle Kontakte und Hopser sichtbar", () => {
    const a = landeablauf(KGJV);
    expect(kurvenEndeMs(a)).toBe(13859);
    expect(kurvenEndeMs(null)).toBe(10000);
    expect(hopserSpannen(a)).toEqual([
      [312, 2248],
      [5952, 10859],
    ]);
    const { container } = render(
      <svg>
        <KontaktMarken ablauf={a} x={(t) => t / 10} t0={-4000} t1={kurvenEndeMs(a)} oben={0} hoehe={100} />
      </svg>,
    );
    const marken = container.querySelectorAll(".kontakt-marke");
    expect(marken).toHaveLength(3);
    expect(marken[0]!.getAttribute("class")).toContain("kontakt-marke--gewertet");
    expect(container.querySelectorAll(".hopser-flaeche")).toHaveLength(2);
  });
  it("D4: Bahnmarken nur mit Mehrfachkontakt und Aufsetzdistanz", () => {
    expect(kontakteAufDerBahn(KGJV)).toEqual([
      { nr: 1, m: 135, gewertet: true },
      { nr: 2, m: 272.8, gewertet: false },
      { nr: 3, m: 805.9, gewertet: false },
    ]);
    expect(kontakteAufDerBahn({ ...KGJV, td_distance_from_threshold_m: null })).toBeNull();
    expect(kontakteAufDerBahn({ kontakte: null, td_distance_from_threshold_m: 135 })).toBeNull();
  });
});
