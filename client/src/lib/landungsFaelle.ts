// Score-Version 19 (QS 05.10.2026): Gleichheitstest Client ↔ Webapp.
//
// GESPIEGELT in die Webapp (scripts/anzeige-sync.mjs, DATEIEN). Zwei echte
// Landungen mit dem, was die Bewertung einfriert, und der ERWARTETEN
// Anzeige (Deutsch). Beide Seiten rendern ihre Oberfläche mit diesen Daten
// und prüfen gegen dieselbe Erwartung — weil die Datei byte-gleich ist,
// können die Erwartungen nicht auseinanderlaufen:
//   client/src/lib/landungsFaelle.test.tsx       (LandingDetail)
//   webapp/src/__tests__/landungsFaelle.test.tsx (LandingAnalysis)
//
// QAF434: Teilnoten und Deckel aus der v19-Neubewertung des Flugs.
// GSG1709: Gate-Messwerte und übrige Teilnoten aus dem Flug; Stabilität mit
// dem v19-Gate neu (σ 84 fpm / 0,9° → 100 Punkte, kein Deckel), Gesamtnote
// 99 — festgehalten in landing-scoring (`gsg1709_v19_gesamtnote`).

export interface LandungsFall {
  name: string;
  landing_score: number;
  landing_score_label: string;
  landing_score_grade: string;
  landing_score_deckel: string | null;
  score_algorithm_version: number;
  bounce_count: number;
  sub_scores: Array<{
    key: string;
    label_key: string;
    points: number;
    score: number;
    band: "good" | "ok" | "bad";
    value?: string;
    rationale_key?: string;
    tip_key?: string;
    skipped: boolean;
    warning?: string;
    gate?: Array<{
      key: string;
      stufe: "gut" | "mittel" | "schlecht";
      wert?: number;
      gut_unter?: number;
    }>;
  }>;
  /** Was beide Oberflächen zeigen müssen (de). */
  erwartet: {
    /** Wort zur Gesamtnote (Groß-/Kleinschreibung je Seite verschieden). */
    wort: string;
    /** Deckel-Satz unter der Note, `null` = keiner. */
    deckel: string | null;
    /** Hinweis-Marken in dieser Reihenfolge. */
    marken: string[];
    /** Kopf der Anflug-Karte. */
    pille: string;
    /** „Warum nicht stabil"-Liste der Anflug-Karte. */
    gruende: string[];
  };
}

export const LANDUNGS_FAELLE: readonly LandungsFall[] = [
  {
    name: "QAF434",
    landing_score: 80,
    landing_score_label: "acceptable",
    landing_score_grade: "B",
    landing_score_deckel: "anflug_partial_gesamt",
    score_algorithm_version: 19,
    bounce_count: 0,
    sub_scores: [
      {
        key: "landing_rate",
        label_key: "landing.sub.landing_rate",
        points: 100,
        score: 100,
        band: "good",
        value: "-178 fpm",
        rationale_key: "landing.rat.firm_positive_touchdown",
        tip_key: "landing.tip.firm_positive_touchdown",
        skipped: false,
      },
      {
        key: "g_force",
        label_key: "landing.sub.g_force",
        points: 100,
        score: 100,
        band: "good",
        value: "1.12 G",
        rationale_key: "landing.rat.smooth_g",
        tip_key: "landing.tip.smooth_g",
        skipped: false,
      },
      {
        key: "bounces",
        label_key: "landing.sub.bounces",
        points: 100,
        score: 100,
        band: "good",
        value: "0",
        rationale_key: "landing.rat.clean_set",
        tip_key: "landing.tip.clean_set",
        skipped: false,
      },
      {
        key: "stability",
        label_key: "landing.sub.stability",
        points: 80,
        score: 80,
        band: "good",
        value: "σ 183 fpm / 1.5°",
        rationale_key: "landing.rat.partly_stable",
        tip_key: "landing.tip.partly_stable",
        skipped: false,
        warning: "anflug_partial",
        gate: [
          {
            key: "gleitpfad",
            stufe: "mittel",
            wert: 1.69,
            gut_unter: 1.0,
          },
          {
            key: "fahrt",
            stufe: "gut",
            wert: 0.97,
            gut_unter: 5.0,
          },
          {
            key: "querneigung",
            stufe: "gut",
            wert: 1.51,
            gut_unter: 3.0,
          },
          {
            key: "ruck",
            stufe: "gut",
            wert: 21.42,
            gut_unter: 100.0,
          },
          {
            key: "sinken",
            stufe: "gut",
          },
          {
            key: "konfiguration",
            stufe: "gut",
          },
        ],
      },
      {
        key: "rollout",
        label_key: "landing.sub.runway_discipline",
        points: 100,
        score: 100,
        band: "good",
        value: "3.2 m Versatz · äußeres Rad 9.3 m von der Mitte · Rand +13.1 m",
        rationale_key: "landing.rat.centered",
        tip_key: "landing.tip.centered",
        skipped: false,
      },
      {
        key: "alignment",
        label_key: "landing.sub.alignment",
        points: 100,
        score: 100,
        band: "good",
        value: "4 m · 1.8° (−2.1° XW)",
        rationale_key: "landing.rat.aligned_on_centerline",
        tip_key: "landing.tip.aligned_on_centerline",
        skipped: false,
      },
      {
        key: "touchdown_point",
        label_key: "landing.sub.touchdown_point",
        points: 85,
        score: 85,
        band: "good",
        value: "638 m · Ziel 400 m · Δ +238 m",
        rationale_key: "landing.rat.in_tdz",
        tip_key: "landing.tip.in_tdz",
        skipped: false,
      },
    ],
    erwartet: {
      wort: "gut",
      deckel:
        "Gedeckelt auf höchstens 80 Punkte: Anflug nur teilweise stabil (Stable Gate nicht erreicht). Ein guter Touchdown gleicht das nicht aus.",
      marken: ["ANFLUG TEILWEISE STABIL"],
      pille: "⚠ PARTIAL",
      gruende: ["Gleitpfad: im Schnitt 1,69 Dots daneben (gut unter 1)"],
    },
  },
  {
    name: "GSG1709",
    landing_score: 99,
    landing_score_label: "smooth",
    landing_score_grade: "A+",
    landing_score_deckel: null,
    score_algorithm_version: 19,
    bounce_count: 0,
    sub_scores: [
      {
        key: "landing_rate",
        label_key: "landing.sub.landing_rate",
        points: 100,
        score: 100,
        band: "good",
        value: "-127 fpm",
        rationale_key: "landing.rat.firm_positive_touchdown",
        tip_key: "landing.tip.firm_positive_touchdown",
        skipped: false,
      },
      {
        key: "g_force",
        label_key: "landing.sub.g_force",
        points: 100,
        score: 100,
        band: "good",
        value: "1.11 G",
        rationale_key: "landing.rat.smooth_g",
        tip_key: "landing.tip.smooth_g",
        skipped: false,
      },
      {
        key: "bounces",
        label_key: "landing.sub.bounces",
        points: 100,
        score: 100,
        band: "good",
        value: "0",
        rationale_key: "landing.rat.clean_set",
        tip_key: "landing.tip.clean_set",
        skipped: false,
      },
      {
        key: "stability",
        label_key: "landing.sub.stability",
        points: 100,
        score: 100,
        band: "good",
        value: "σ 84 fpm / 0.9°",
        rationale_key: "landing.rat.very_stable",
        tip_key: "landing.tip.very_stable",
        skipped: false,
        gate: [
          {
            key: "gleitpfad",
            stufe: "gut",
            wert: 0.24,
            gut_unter: 1,
          },
          {
            key: "fahrt",
            stufe: "gut",
            wert: 3.39,
            gut_unter: 5,
          },
          {
            key: "querneigung",
            stufe: "gut",
            wert: 0.87,
            gut_unter: 3,
          },
          {
            key: "ruck",
            stufe: "gut",
            wert: 23.62,
            gut_unter: 100,
          },
          {
            key: "sinken",
            stufe: "gut",
          },
          {
            key: "konfiguration",
            stufe: "gut",
          },
        ],
      },
      {
        key: "rollout",
        label_key: "landing.sub.runway_discipline",
        points: 100,
        score: 100,
        band: "good",
        value: "6.9 m Versatz · äußeres Rad 8.5 m von der Mitte · Rand +21.6 m",
        rationale_key: "landing.rat.centered",
        tip_key: "landing.tip.centered",
        skipped: false,
      },
      {
        key: "alignment",
        label_key: "landing.sub.alignment",
        points: 100,
        score: 100,
        band: "good",
        value: "1 m · 4.5° (−3.6° XW)",
        rationale_key: "landing.rat.aligned_on_centerline",
        tip_key: "landing.tip.aligned_on_centerline",
        skipped: false,
      },
      {
        key: "touchdown_point",
        label_key: "landing.sub.touchdown_point",
        points: 85,
        score: 85,
        band: "good",
        value: "579 m · Ziel 400 m · Δ +179 m",
        rationale_key: "landing.rat.in_tdz",
        tip_key: "landing.tip.in_tdz",
        skipped: false,
      },
    ],
    erwartet: {
      wort: "hervorragend",
      deckel: null,
      marken: [],
      pille: "✓ STABLE GATE",
      gruende: [],
    },
  },
];

/**
 * Landeepisode (06.12.2026, Konzept Kap. 4a): Mehrfachkontakt. Note und
 * Teilnoten von QAF434 (G-Teilnote wie KgJV, X-Plane), damit nur der Ablauf
 * neu ist. Beide Seiten pruefen gegen dieselbe Erwartung: Kopf, Tabelle, alle
 * Marken, die Sinkrate der Touchdown-Kachel und die Score-Basis-Kachel —
 * also auch die je Seite gepflegten Teile (SinkrateForensik, Marken, Mapper).
 */
const MEHRFACH_BASIS = LANDUNGS_FAELLE[0]!;
/** Hopser-Teilnote wie Rust sub_bounces (1 = 70/one_bounce, 2 = 40/two_bounces). */
const HOPSER_TEILNOTE = {
  1: { points: 70, score: 70, band: "ok", value: "1", rationale_key: "landing.rat.one_bounce", tip_key: "landing.tip.one_bounce" },
  2: { points: 40, score: 40, band: "bad", value: "2", rationale_key: "landing.rat.two_bounces", tip_key: "landing.tip.two_bounces" },
} as const;
function mehrfachSubs(g: string, hopser: 1 | 2): LandungsFall["sub_scores"] {
  return MEHRFACH_BASIS.sub_scores.map((s) =>
    s.key === "g_force" ? { ...s, value: g } : s.key === "bounces" ? { ...s, ...HOPSER_TEILNOTE[hopser] } : s,
  );
}
/** G-Teilnote wie bei KgJV (X-Plane): 4,80 G gemessen, 2,65 G auf der MSFS-Messkette. */
const MEHRFACH_SUBS = mehrfachSubs("2.65 G", 2);

export interface MehrfachFall {
  name: string;
  basis: LandungsFall;
  sub_scores: LandungsFall["sub_scores"];
  /** Simulator wie im Payload (`simulator`), Client `sim_kind`. */
  simulator: string;
  bounce_count: number;
  haertester_kontakt_index: number;
  td_distance_from_threshold_m: number;
  /** Forensik-Felder (Kontakt 1 und Fenster), damit die Score-Basis-Kachel erscheint. */
  vs_at_edge_fpm: number;
  forensic_sample_count: number;
  vs_at_edge_quelle: string;
  kontakte: Array<{ t_ms: number; strecke_m: number; vs_fpm: number; scored_g: number; hopser_danach_ft: number | null; hopser_danach_ms: number | null }>;
  erwartet: { kopf: string; zeilen: string[]; marken: string[]; sinkrate: string; score_basis: string; zusatz: string[]; hopser: string };
}

export const MEHRFACH_FAELLE: readonly MehrfachFall[] = [
  {
    // Echte Rust-Ausgabe fuer KgJVojQZoD13W948 (LOT 566, EPWA): Kontakt 1 ist der haerteste.
    name: "KgJV",
    basis: MEHRFACH_BASIS,
    sub_scores: MEHRFACH_SUBS,
    simulator: "xplane",
    bounce_count: 2,
    haertester_kontakt_index: 0,
    td_distance_from_threshold_m: 699,
    vs_at_edge_fpm: -1261.9,
    forensic_sample_count: 50,
    vs_at_edge_quelle: "vs_at_impact",
    kontakte: [
      { t_ms: 0, strecke_m: 0, vs_fpm: -1261.9, scored_g: 4.8, hopser_danach_ft: 5.7, hopser_danach_ms: 1936 },
      { t_ms: 2248, strecke_m: 137.8, vs_fpm: -347.8, scored_g: 1.59, hopser_danach_ft: 8.14, hopser_danach_ms: 4907 },
      { t_ms: 10859, strecke_m: 670.9, vs_fpm: -473.5, scored_g: 1.95, hopser_danach_ft: null, hopser_danach_ms: null },
    ],
    erwartet: {
      kopf: "Fest, positiv aufgesetzt · 3 Bodenkontakte: Aufsetzen und 2 Hopser. Gewertet werden die härteste Sinkrate (-1262 fpm, Kontakt 1) und das höchste G (4.80 G, Kontakt 1). Für die Punkte zählen 2.65 G statt der gemessenen 4.80 G: X-Plane misst die Last direkt, MSFS gedämpft (über 1 G nur knapp halb so stark), und die Punkteskala ist auf MSFS geeicht. Damit beide gleich bewertet werden, wird bei X-Plane nur der Anteil über 1 G umgerechnet: 1 G + 3.80 G × 0.4346 = 2.65 G.",
      zeilen: ["1 · gewertet | 0.0 s | -1262 fpm | 4.80 G | 699 m | 5.7 ft für 1.9 s", "2 | 2.2 s | -348 fpm | 1.59 G | 837 m | 8.1 ft für 4.9 s", "3 | 10.9 s | -474 fpm | 1.95 G | 1370 m | —"],
      marken: ["BOUNCE × 2 (höchster 8 ft)", "ANFLUG TEILWEISE STABIL"],
      sinkrate: "-1262 fpm",
      score_basis: "Bewertete SinkrateScore-Basis-1262 fpmQuelle:vs_at_impacthärtester Kontakt (Nr. 1)Basis für den Sinkraten-Sub-Score (Engineering-Standard nach FAR 25.473).",
      zusatz: ["Gemessen 4.80 G in X-Plane. Die Punkteskala ist auf den gedämpften MSFS-Wert geeicht, deshalb wird für die Punkte der Anteil über 1 G umgerechnet: 1 G + 3.80 G × 0.4346 = 2.65 G.", "3 Bodenkontakte: Aufsetzen und 2 Hopser"],
      hopser: "2 · 40 PTS",
    },
  },
  {
    // Harter Wiederkontakt nach einem Hopser (wie DAH 3181): Kontakt 2 ist der haerteste.
    name: "Kontakt 2 gewertet",
    basis: MEHRFACH_BASIS,
    sub_scores: mehrfachSubs("1.39 G", 1),
    simulator: "xplane",
    bounce_count: 1,
    haertester_kontakt_index: 1,
    td_distance_from_threshold_m: 420,
    vs_at_edge_fpm: -87,
    forensic_sample_count: 50,
    vs_at_edge_quelle: "vs_at_impact",
    kontakte: [
      { t_ms: 0, strecke_m: 0, vs_fpm: -87, scored_g: 1.3, hopser_danach_ft: 8.0, hopser_danach_ms: 2000 },
      { t_ms: 2248, strecke_m: 140, vs_fpm: -669, scored_g: 1.9, hopser_danach_ft: 2.5, hopser_danach_ms: 1200 },
      { t_ms: 4500, strecke_m: 290, vs_fpm: -120, scored_g: 1.1, hopser_danach_ft: null, hopser_danach_ms: null },
    ],
    erwartet: {
      kopf: "Fest, positiv aufgesetzt · 3 Bodenkontakte: Aufsetzen, 1 Hopser und 1 leichter Hopser unter 5 ft. Gewertet werden die härteste Sinkrate (-669 fpm, Kontakt 2) und das höchste G (1.90 G, Kontakt 2). Für die Punkte zählen 1.39 G statt der gemessenen 1.90 G: X-Plane misst die Last direkt, MSFS gedämpft (über 1 G nur knapp halb so stark), und die Punkteskala ist auf MSFS geeicht. Damit beide gleich bewertet werden, wird bei X-Plane nur der Anteil über 1 G umgerechnet: 1 G + 0.90 G × 0.4346 = 1.39 G.",
      zeilen: ["1 | 0.0 s | -87 fpm | 1.30 G | 420 m | 8.0 ft für 2.0 s", "2 · gewertet | 2.2 s | -669 fpm | 1.90 G | 560 m | 2.5 ft für 1.2 s", "3 | 4.5 s | -120 fpm | 1.10 G | 710 m | —"],
      marken: ["BOUNCE × 1 (höchster 8 ft)", "Mehrfachkontakt", "ANFLUG TEILWEISE STABIL"],
      sinkrate: "-669 fpm",
      score_basis: "Bewertete SinkrateScore-Basis-669 fpmQuelle:vs_at_impacthärtester Kontakt (Nr. 2)Basis für den Sinkraten-Sub-Score (Engineering-Standard nach FAR 25.473).",
      zusatz: ["Gemessen 1.90 G in X-Plane. Die Punkteskala ist auf den gedämpften MSFS-Wert geeicht, deshalb wird für die Punkte der Anteil über 1 G umgerechnet: 1 G + 0.90 G × 0.4346 = 1.39 G.", "3 Bodenkontakte: Aufsetzen, 1 Hopser und 1 leichter Hopser unter 5 ft"],
      hopser: "1 · 70 PTS",
    },
  },
];

/**
 * Berichtigung (06.12.2026, KgJV, Touchdown 2606): Vorher wie auf live (ein
 * Kontakt, Kontakt 2 gewertet: -348 fpm, 75/B, alte Teilnoten und Deckel).
 * Die Berichtigung bringt die VOLLEN Werte der Datei
 * recorder/berichtigungen/2606-KgJVojQZoD13W948.json (aeroacars-live).
 * Beide Seiten legen sie mit `mitBerichtigung` darueber (Webapp aus
 * `payload.berichtigung`, Client aus `/api/landing-berichtigungen`) und
 * muessen danach dieselbe Seite zeigen, dazu denselben Vermerk.
 */
/** Echte Teilnoten von live (mit `messwert`/`value_key` der Fassung 27). */
const KGJV_ALT_SUBS = [
  {
    "band": "good",
    "key": "landing_rate",
    "label_key": "landing.sub.landing_rate",
    "points": 80,
    "rationale_key": "landing.rat.above_target",
    "score": 80,
    "skipped": false,
    "tip_key": "landing.tip.above_target",
    "value": "-348 fpm"
  },
  {
    "band": "good",
    "key": "g_force",
    "label_key": "landing.sub.g_force",
    "messwert": 1.2573821544647217,
    "points": 80,
    "rationale_key": "landing.rat.comfortable_g",
    "score": 80,
    "skipped": false,
    "tip_key": "landing.tip.comfortable_g",
    "value": "1.26 G"
  },
  {
    "band": "ok",
    "key": "bounces",
    "label_key": "landing.sub.bounces",
    "points": 70,
    "rationale_key": "landing.rat.one_bounce",
    "score": 70,
    "skipped": false,
    "tip_key": "landing.tip.one_bounce",
    "value": "1"
  },
  {
    "band": "good",
    "gate": [
      {
        "gut_unter": 1.0,
        "key": "gleitpfad",
        "stufe": "schlecht",
        "wert": 3.5799999237060547
      },
      {
        "gut_unter": 5.0,
        "key": "fahrt",
        "stufe": "gut",
        "wert": 2.7238502502441406
      },
      {
        "gut_unter": 3.0,
        "key": "querneigung",
        "stufe": "gut",
        "wert": 1.2361851930618286
      },
      {
        "gut_unter": 100.0,
        "key": "ruck",
        "stufe": "gut",
        "wert": 44.532264709472656
      },
      {
        "key": "sinken",
        "stufe": "gut"
      },
      {
        "key": "konfiguration",
        "stufe": "gut"
      }
    ],
    "key": "stability",
    "label_key": "landing.sub.stability",
    "points": 80,
    "rationale_key": "landing.rat.partly_stable",
    "score": 80,
    "skipped": false,
    "tip_key": "landing.tip.partly_stable",
    "value": "σ 235 fpm / 1.2°",
    "warning": "anflug_partial"
  },
  {
    "band": "good",
    "key": "rollout",
    "label_key": "landing.sub.runway_discipline",
    "points": 100,
    "rationale_key": "landing.rat.centered",
    "score": 100,
    "skipped": false,
    "tip_key": "landing.tip.centered",
    "value": "11.8 m Versatz · äußeres Rad 14.9 m von der Mitte · Rand +15.1 m",
    "value_key": "landing.wert.bahn_versatz",
    "value_params": {
      "aussen": "14.9",
      "rand": "+15.1",
      "versatz": "11.8"
    }
  },
  {
    "band": "good",
    "key": "alignment",
    "label_key": "landing.sub.alignment",
    "messwert": 0.04132537916302681,
    "points": 100,
    "rationale_key": "landing.rat.aligned_on_centerline",
    "score": 100,
    "skipped": false,
    "tip_key": "landing.tip.aligned_on_centerline",
    "value": "1 m · 0.8° (−1.3° XW)"
  },
  {
    "band": "good",
    "key": "touchdown_point",
    "label_key": "landing.sub.touchdown_point",
    "points": 100,
    "rationale_key": "landing.rat.on_aim",
    "score": 100,
    "skipped": false,
    "tip_key": "landing.tip.on_aim",
    "value": "274 m · Ziel 400 m · Δ -126 m",
    "value_key": "landing.wert.td_ziel",
    "value_params": {
      "delta": "-126",
      "td": "274",
      "ziel": "400"
    }
  },
  {
    "band": "good",
    "key": "abfangen",
    "label_key": "landing.sub.abfangen",
    "messwert": 4.300000190734863,
    "points": 100,
    "rationale_key": "landing.rat.flare_normal",
    "score": 100,
    "skipped": false,
    "tip_key": "landing.tip.flare_normal",
    "value": "4.3 s ab 50 ft",
    "value_key": "landing.abfangen.teil_wert",
    "value_params": {
      "s": "4.3"
    }
  }
] as unknown as LandungsFall["sub_scores"];
export const BERICHTIGUNGS_FALL = {
  name: "KgJV berichtigt",
  vorher: {
    ...MEHRFACH_FAELLE[0]!,
    basis: { ...MEHRFACH_BASIS, landing_score: 75, landing_score_label: "acceptable", landing_score_grade: "B", landing_score_deckel: "teil_mittel_bounces_abzug+anflug_partial_abzug" },
    sub_scores: KGJV_ALT_SUBS,
    bounce_count: 1,
    haertester_kontakt_index: 0,
    td_distance_from_threshold_m: 273.764036867571,
    vs_at_edge_fpm: -347.84649658203125,
    kontakte: [],
  },
  berichtigung: {
  "am": "2026-12-06",
  "grund": "Mehrfachkontakt nachgerechnet: gewertet ist der härteste Kontakt (Kontakt 1, -1262 fpm, 4.80 G) statt Kontakt 2.",
  "vorher": {
    "landing_rate_fpm": -347.8,
    "score_numeric": 75
  },
  "werte": {
    "score_numeric": 0,
    "grade_letter": "F",
    "score_label": "severe",
    "score_deckel": "ueberlast_abzug+anflug_partial_abzug",
    "sub_scores": [
      {
        "key": "landing_rate",
        "score": 0,
        "points": 0,
        "band": "bad",
        "label_key": "landing.sub.landing_rate",
        "value": "-1262 fpm",
        "rationale_key": "landing.rat.severe_inspection",
        "tip_key": "landing.tip.severe_inspection",
        "skipped": false
      },
      {
        "key": "g_force",
        "score": 0,
        "points": 0,
        "band": "bad",
        "label_key": "landing.sub.g_force",
        "value": "2.65 G",
        "rationale_key": "landing.rat.severe_g",
        "tip_key": "landing.tip.severe_g",
        "skipped": false,
        "messwert": 2.6527615
      },
      {
        "key": "bounces",
        "score": 40,
        "points": 40,
        "band": "bad",
        "label_key": "landing.sub.bounces",
        "value": "2",
        "rationale_key": "landing.rat.two_bounces",
        "tip_key": "landing.tip.two_bounces",
        "skipped": false
      },
      {
        "key": "stability",
        "score": 80,
        "points": 80,
        "band": "good",
        "label_key": "landing.sub.stability",
        "value": "σ 235 fpm / 1.2°",
        "rationale_key": "landing.rat.partly_stable",
        "tip_key": "landing.tip.partly_stable",
        "skipped": false,
        "warning": "anflug_partial",
        "gate": [
          {
            "key": "gleitpfad",
            "stufe": "schlecht",
            "wert": 3.58,
            "gut_unter": 1.0
          },
          {
            "key": "fahrt",
            "stufe": "gut",
            "wert": 2.7238503,
            "gut_unter": 5.0
          },
          {
            "key": "querneigung",
            "stufe": "gut",
            "wert": 1.2361852,
            "gut_unter": 3.0
          },
          {
            "key": "ruck",
            "stufe": "gut",
            "wert": 44.532265,
            "gut_unter": 100.0
          },
          {
            "key": "sinken",
            "stufe": "gut"
          },
          {
            "key": "konfiguration",
            "stufe": "gut"
          }
        ]
      },
      {
        "key": "rollout",
        "score": 100,
        "points": 100,
        "band": "good",
        "label_key": "landing.sub.runway_discipline",
        "value": "11.8 m Versatz · äußeres Rad 14.9 m von der Mitte · Rand +15.1 m",
        "rationale_key": "landing.rat.centered",
        "tip_key": "landing.tip.centered",
        "skipped": false,
        "value_key": "landing.wert.bahn_versatz",
        "value_params": {
          "aussen": "14.9",
          "rand": "+15.1",
          "versatz": "11.8"
        }
      },
      {
        "key": "alignment",
        "score": 100,
        "points": 100,
        "band": "good",
        "label_key": "landing.sub.alignment",
        "value": "1 m · 0.8° (−1.3° XW)",
        "rationale_key": "landing.rat.aligned_on_centerline",
        "tip_key": "landing.tip.aligned_on_centerline",
        "skipped": false,
        "messwert": 0.04132538
      },
      {
        "key": "touchdown_point",
        "score": 100,
        "points": 100,
        "band": "good",
        "label_key": "landing.sub.touchdown_point",
        "value": "274 m · Ziel 400 m · Δ -126 m",
        "rationale_key": "landing.rat.on_aim",
        "tip_key": "landing.tip.on_aim",
        "skipped": false,
        "value_key": "landing.wert.td_ziel",
        "value_params": {
          "delta": "-126",
          "td": "274",
          "ziel": "400"
        }
      },
      {
        "key": "abfangen",
        "score": 100,
        "points": 100,
        "band": "good",
        "label_key": "landing.sub.abfangen",
        "value": "4.3 s ab 50 ft",
        "rationale_key": "landing.rat.flare_normal",
        "tip_key": "landing.tip.flare_normal",
        "skipped": false,
        "messwert": 4.3,
        "value_key": "landing.abfangen.teil_wert",
        "value_params": {
          "s": "4.3"
        }
      }
    ],
    "landing_rate_fpm": -1261.9,
    "vs_at_edge_fpm": -1261.865966796875,
    "landing_scored_g_force": 4.802917957305908,
    "bounce_count": 2,
    "forensic_bounce_count": 2,
    "scored_bounce_count": 2,
    "vs_at_edge_quelle": "hoehenkurve",
    "kontakte": [
      {
        "hopser_danach_ft": 5.696839809417725,
        "hopser_danach_ms": 1936,
        "scored_g": 4.802917957305908,
        "strecke_m": 0.0,
        "t_ms": 0,
        "vs_fpm": -1261.865966796875
      },
      {
        "hopser_danach_ft": 8.143902778625488,
        "hopser_danach_ms": 4907,
        "scored_g": 1.592222809791565,
        "strecke_m": 137.8,
        "t_ms": 2248,
        "vs_fpm": -347.84649658203125
      },
      {
        "hopser_danach_ft": null,
        "hopser_danach_ms": null,
        "scored_g": 1.9463590383529663,
        "strecke_m": 670.9,
        "t_ms": 10859,
        "vs_fpm": -473.5389404296875
      }
    ],
    "haertester_kontakt_index": 0,
    "td_distance_from_threshold_m": 273.764036867571
  }
},
  erwartet: {
    "kopf": "Schwere Landung — strukturelle Prüfung · 3 Bodenkontakte: Aufsetzen und 2 Hopser. Gewertet werden die härteste Sinkrate (-1262 fpm, Kontakt 1) und das höchste G (4.80 G, Kontakt 1). Für die Punkte zählen 2.65 G statt der gemessenen 4.80 G: X-Plane misst die Last direkt, MSFS gedämpft (über 1 G nur knapp halb so stark), und die Punkteskala ist auf MSFS geeicht. Damit beide gleich bewertet werden, wird bei X-Plane nur der Anteil über 1 G umgerechnet: 1 G + 3.80 G × 0.4346 = 2.65 G.",
    "zeilen": [
      "1 · gewertet | 0.0 s | -1262 fpm | 4.80 G | 274 m | 5.7 ft für 1.9 s",
      "2 | 2.2 s | -348 fpm | 1.59 G | 412 m | 8.1 ft für 4.9 s",
      "3 | 10.9 s | -474 fpm | 1.95 G | 945 m | —"
    ],
    "marken": [
      "SCHWERE LANDUNG",
      "BOUNCE × 2 (höchster 8 ft)",
      "ANFLUG TEILWEISE STABIL"
    ],
    "sinkrate": "-1262 fpm",
    "score_basis": "Bewertete SinkrateScore-Basis-1262 fpmQuelle:Höhenverlaufhärtester Kontakt (Nr. 1)Ausgleichsgerade über die letzte Drittelsekunde des Höhenverlaufs (bei wenigen Bildern bis 0,7 s) — Basis für den Sinkraten-Sub-Score (Engineering-Standard nach FAR 25.473).",
    "zusatz": ["Gemessen 4.80 G in X-Plane. Die Punkteskala ist auf den gedämpften MSFS-Wert geeicht, deshalb wird für die Punkte der Anteil über 1 G umgerechnet: 1 G + 3.80 G × 0.4346 = 2.65 G.", "3 Bodenkontakte: Aufsetzen und 2 Hopser"],
    "hopser": "2 · 40 PTS"
  },
  /** Wort und Note im Kopf (bei Fassung 27 liest die Webapp das Wort sonst aus dem Modul). */
  note: "UNGENÜGEND · 0/100",
  deckel: "50 Punkte Abzug: Überlast ab 2,6 g. 5 Punkte Abzug: Anflug nur teilweise stabil (Stable Gate nicht erreicht).",
  vermerk: "Berichtigt am 06.12.2026: Mehrfachkontakt nachgerechnet: gewertet ist der härteste Kontakt (Kontakt 1, -1262 fpm, 4.80 G) statt Kontakt 2. Vorher: -348 fpm · 75/100.",
} as const;
