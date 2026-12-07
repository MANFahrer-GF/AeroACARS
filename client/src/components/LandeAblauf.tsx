// Landeepisode (06.12.2026), Konzept Kap. 4a, D1/D2: „Ablauf der Landung“ —
// eine Zeile je Bodenkontakt; gewertet sind die haerteste Sinkrate und das
// hoechste G, beide markiert. Erscheint nur,
// wenn es mehr als einen Kontakt gab; normale Landungen sehen aus wie bisher.
import { useTranslation } from "react-i18next";
import type { LandingRecord } from "../lib/landungsDatensatz";
import { bahnPositionM, hopserSpannen, landeablauf, type Landeablauf } from "../lib/landeKontakte";
import { fmtNumber, scoreG } from "../lib/landungsFormat";

type AblaufRecord = Pick<LandingRecord, "kontakte" | "haertester_kontakt_index" | "td_distance_from_threshold_m"> &
  Partial<Pick<LandingRecord, "sub_scores" | "sim_kind" | "score_algorithm_version" | "bounce_count">>;
type T = (k: string, o?: Record<string, unknown>) => string;

/** Grenze eines gezaehlten Hopsers (`bounce_agl_threshold_ft`, grenzwerte/landung.json). */
export const HOPSER_AB_FT = 5;

/**
 * Kontakte mit denselben Begriffen wie Marke, Begruendung und Tabelle
 * (07.12.2026, Pruefer): Jeder weitere Kontakt folgt auf den Hopser davor
 * („Hopser danach“ der Vorzeile). Ab 5 ft ist es ein Hopser (zaehlt in
 * `bounce_count`, Marke „BOUNCE × n“), darunter ein leichter Hopser (Marke
 * „LEICHTER HOPSER“), ohne Hoehe ein weiterer Kontakt (bestaetigter
 * Kontakt). Passt die Zahl der Hopser nicht zu `bounce_count`, steht nur
 * „N Bodenkontakte“ — nie eine Zahl, die der Marke widerspricht.
 */
function kontakteText(t: T, a: Landeablauf, bounceCount: number | null | undefined): string {
  const anzahl = a.kontakte.length;
  const davor = a.kontakte.slice(0, -1).map((k) => k.hopser_danach_ft ?? 0);
  const hopser = davor.filter((h) => h >= HOPSER_AB_FT).length;
  const leicht = davor.filter((h) => h > 0 && h < HOPSER_AB_FT).length;
  const weitere = davor.length - hopser - leicht;
  if (bounceCount == null || bounceCount !== hopser) return t("landing.ablauf.kontakte_nur", { count: anzahl });
  const teile = [
    t("landing.ablauf.teil_aufsetzen"),
    ...(hopser > 0 ? [t("landing.ablauf.teil_hopser", { count: hopser })] : []),
    ...(leicht > 0 ? [t("landing.ablauf.teil_leicht", { count: leicht })] : []),
    ...(weitere > 0 ? [t("landing.ablauf.teil_weiter", { count: weitere })] : []),
  ];
  const liste = t("landing.ablauf.liste_und", { vorne: teile.slice(0, -1).join(", "), letzte: teile[teile.length - 1] });
  return t("landing.ablauf.kontakte_aufteilung", { anzahl, liste });
}

/**
 * D1: gewertet werden die haerteste Sinkrate und das hoechste G der Episode.
 * Das G der Kontakte ist der Messwert des Simulators (wie die G-Kachel). Bei
 * X-Plane rechnet die Bewertung ihn vor den Punkten auf die MSFS-Messkette um;
 * dann steht die Rechnung dazu, damit Kopf und Teilnote nicht scheinbar
 * widersprechen. Dieselbe Bedingung wie der X-Plane-Satz der G-Kachel.
 */
function kopfText(t: T, a: Landeablauf, record: AblaufRecord): string {
  const vs = a.kontakte[a.haertester]!;
  const g = a.kontakte[a.hoechstesG]!;
  const text = t("landing.ablauf.kopf", {
    kontakte: kontakteText(t, a, record.bounce_count),
    nr: a.haertester + 1,
    vs: fmtNumber(vs.vs_fpm, 0, "fpm"),
    nr_g: a.hoechstesG + 1,
    g: fmtNumber(g.scored_g, 2, "G"),
  });
  const u = gUmgerechnet(record, g.scored_g);
  return u == null ? text : `${text} ${t("landing.ablauf.g_umgerechnet", u)}`;
}

/**
 * Faktor von `g_auf_referenzkette` (landing-scoring, lib_landeanalyse.rs):
 * MSFS-Neigung / X-Plane-Neigung = 0,000844 / 0,001942. Er gilt nur fuer den
 * Anteil ueber 1 G — deshalb steht die Rechnung da, kein „x-mal so viel“.
 */
export const XPLANE_G_FAKTOR = 0.000844 / 0.001942;
/**
 * Hopserhoehe fuer die Tabelle auf eine Stelle. Unter der Grenze wird
 * abgerundet, damit ein leichter Hopser von 4.97 ft nicht als „5.0 ft“ neben
 * „unter 5 ft“ im Kopf steht.
 */
export function hopserHoeheAnzeige(ft: number): number {
  return ft < HOPSER_AB_FT ? Math.floor(ft * 10) / 10 : ft;
}

/**
 * X-Plane (06.12.2026, Thomas: „4,8 G gemessen, oben 2,65 G — wie kommen wir
 * darauf?“): gemessen, gewertet und die nachrechenbare Umrechnung
 * 1 G + (gemessen − 1 G) × Faktor = gewertet. Gewertet ist die Zahl der
 * G-Teilnote selbst; passt die Rechnung nicht zu ihr (Altbestand), `null`.
 * Ebenso `null`, wenn nichts umgerechnet wurde (MSFS, vor Version 19).
 */
function gUmgerechnet(
  record: AblaufRecord,
  gemessen: number | null | undefined,
): { g: string; g_roh: string; ueber: string; faktor: string } | null {
  const xplane = (record.score_algorithm_version ?? 0) >= 19 && /x-?plane/i.test(record.sim_kind ?? "");
  if (!xplane || gemessen == null) return null;
  const teilnote = record.sub_scores?.find((s) => s.key === "g_force" && !s.skipped)?.value;
  const gNote = teilnote != null ? Number.parseFloat(teilnote) : Number.NaN;
  if (!Number.isFinite(gNote) || Math.abs(gNote - gemessen) < 0.005) return null;
  if (Math.abs(1 + (gemessen - 1) * XPLANE_G_FAKTOR - gNote) > 0.011) return null;
  return {
    g: fmtNumber(gNote, 2, "G"),
    g_roh: fmtNumber(gemessen, 2, "G"),
    ueber: fmtNumber(gemessen - 1, 2, "G"),
    faktor: fmtNumber(XPLANE_G_FAKTOR, 4),
  };
}

/**
 * Zusatzzeilen der Score-Aufschluesselung, damit sie zum „Ablauf der Landung“
 * und zur G-Kachel passen (07.12.2026): G-Kraft nennt bei X-Plane das
 * gemessene G (bei einem Kontakt der bewertete Messwert wie die Kachel,
 * `scoreG`) und die Umrechnung; Hopser nennt bei Mehrfachkontakt die
 * Bodenkontakte in derselben Zaehlung wie die Teilnote.
 */
export function teilnotenZusatz(
  key: string,
  record: AblaufRecord & Partial<Pick<LandingRecord, "landing_scored_g_force" | "landing_peak_g_force">>,
  t: T,
): string[] {
  const ablauf = landeablauf(record);
  if (key === "g_force") {
    const gemessen = ablauf
      ? ablauf.kontakte[ablauf.hoechstesG]!.scored_g
      : scoreG({ landing_scored_g_force: record.landing_scored_g_force ?? null, landing_peak_g_force: record.landing_peak_g_force ?? null });
    const u = gUmgerechnet(record, gemessen);
    return u == null ? [] : [t("landing.ablauf.g_gemessen", u)];
  }
  if (key === "bounces" && ablauf != null) {
    return [kontakteText(t, ablauf, record.bounce_count)];
  }
  return [];
}

/**
 * D1: eine Zeile unter den Hinweisen im Kopf, nur bei Mehrfachkontakt. Vorne
 * die Klasse aus der Sinkraten-Teilnote (dasselbe Wort wie in der
 * Score-Aufschluesselung), dann Kontakte und gewertete Werte.
 */
export function LandeAblaufKopf({ record }: { record: AblaufRecord }) {
  const { t } = useTranslation();
  const ablauf = landeablauf(record);
  if (ablauf == null) return null;
  const rat = record.sub_scores?.find((s) => s.key === "landing_rate" && !s.skipped)?.rationale_key;
  const klasse = rat ? t(`landing.rat.${rat.replace(/^landing\.rat\./, "")}`) : null;
  return (
    <p className="lande-ablauf-kopf">
      {klasse != null && <strong className="lande-ablauf-kopf__klasse">{klasse} · </strong>}
      {kopfText(t, ablauf, record)}
    </p>
  );
}

export function LandeAblauf({ record }: { record: AblaufRecord }) {
  const { t } = useTranslation();
  const ablauf = landeablauf(record);
  if (ablauf == null) return null;
  const { kontakte, haertester, hoechstesG } = ablauf;
  return (
    <section className="landing-section lande-ablauf" aria-label={t("landing.ablauf.titel")}>
      <h4>{t("landing.ablauf.titel")}</h4>
      <p className="lande-ablauf__kopf">
        {kopfText(t, ablauf, record)}
      </p>
      <table className="lande-ablauf__tabelle">
        <thead>
          <tr>
            <th>{t("landing.ablauf.nr")}</th>
            <th>{t("landing.ablauf.zeit")}</th>
            <th>{t("landing.ablauf.sinkrate")}</th>
            <th>{t("landing.ablauf.g")}</th>
            <th>{t("landing.ablauf.bahn")}</th>
            <th>{t("landing.ablauf.hopser")}</th>
          </tr>
        </thead>
        <tbody>
          {kontakte.map((k, i) => (
            <tr key={i} className={i === haertester ? "lande-ablauf__haertester" : undefined}>
              <td>
                {i + 1}
                {i === haertester ? ` · ${t("landing.ablauf.gewertet")}` : ""}
              </td>
              <td>{fmtNumber(k.t_ms / 1000, 1, "s")}</td>
              <td>{fmtNumber(k.vs_fpm, 0, "fpm")}</td>
              <td className={i === hoechstesG ? "lande-ablauf__gewertet" : undefined}>{fmtNumber(k.scored_g, 2, "G")}</td>
              <td>
                {bahnPositionM(record, k) != null
                  ? fmtNumber(bahnPositionM(record, k), 0, "m")
                  : k.strecke_m != null
                    ? t("landing.ablauf.bahn_ab_kontakt1", { m: fmtNumber(k.strecke_m, 0, "m") })
                    : "—"}
              </td>
              <td>
                {k.hopser_danach_ft != null && k.hopser_danach_ms != null
                  ? t("landing.ablauf.hopser_wert", {
                      ft: fmtNumber(hopserHoeheAnzeige(k.hopser_danach_ft), 1, "ft"),
                      s: fmtNumber(k.hopser_danach_ms / 1000, 1, "s"),
                    })
                  : "—"}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  );
}

/**
 * D3: Kontakte als nummerierte Marken in einer Zeitkurve (t_ms ab Kontakt 1).
 * Nur Kontakte im sichtbaren Zeitbereich; der gewertete ist hervorgehoben.
 */
export function KontaktMarken({
  ablauf,
  x,
  t0,
  t1,
  oben,
  hoehe,
}: {
  ablauf: Landeablauf | null | undefined;
  x: (tMs: number) => number;
  t0: number;
  t1: number;
  oben: number;
  hoehe: number;
}) {
  if (ablauf == null) return null;
  return (
    <g className="kontakt-marken" pointerEvents="none">
      {hopserSpannen(ablauf).map(([von, bis], i) => {
        const a = Math.max(von, t0);
        const b = Math.min(bis, t1);
        return b > a ? (
          <rect key={`h${i}`} className="hopser-flaeche" x={x(a)} y={oben} width={x(b) - x(a)} height={hoehe} fill="rgba(245,158,11,0.14)" />
        ) : null;
      })}
      {ablauf.kontakte.map((k, i) => {
        if (k.t_ms < t0 || k.t_ms > t1) return null;
        const kx = x(k.t_ms);
        const gewertet = i === ablauf.haertester;
        const farbe = gewertet ? "#f59e0b" : "#94a3b8";
        return (
          <g key={i} className={gewertet ? "kontakt-marke kontakt-marke--gewertet" : "kontakt-marke"}>
            <line x1={kx} y1={oben + 12} x2={kx} y2={oben + hoehe} stroke={farbe} strokeWidth="1" strokeDasharray="2 3" />
            <circle cx={kx} cy={oben + 10} r="8" fill="#0e1420" stroke={farbe} strokeWidth="1.5" />
            <text x={kx} y={oben + 14} textAnchor="middle" fontSize="10" fontWeight="700" fill={farbe}>
              {i + 1}
            </text>
          </g>
        );
      })}
    </g>
  );
}
