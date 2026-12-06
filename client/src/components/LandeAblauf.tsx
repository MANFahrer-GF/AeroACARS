// Landeepisode (06.12.2026), Konzept Kap. 4a, D1/D2: „Ablauf der Landung“ —
// eine Zeile je Bodenkontakt; gewertet sind die haerteste Sinkrate und das
// hoechste G, beide markiert. Erscheint nur,
// wenn es mehr als einen Kontakt gab; normale Landungen sehen aus wie bisher.
import { useTranslation } from "react-i18next";
import type { LandingRecord } from "../lib/landungsDatensatz";
import { bahnPositionM, hopserSpannen, landeablauf, type Landeablauf } from "../lib/landeKontakte";
import { fmtNumber } from "../lib/landungsFormat";

type AblaufRecord = Pick<LandingRecord, "kontakte" | "haertester_kontakt_index" | "td_distance_from_threshold_m"> &
  Partial<Pick<LandingRecord, "sub_scores" | "sim_kind" | "score_algorithm_version">>;

/**
 * D1: gewertet werden die haerteste Sinkrate und das hoechste G der Episode.
 * Das G der Kontakte ist der Messwert des Simulators (wie die G-Kachel). Bei
 * X-Plane rechnet die Bewertung ihn vor den Punkten auf die MSFS-Messkette um;
 * dann steht die Zahl der G-Teilnote dazu, damit Kopf und Teilnote nicht
 * scheinbar widersprechen. Quelle ist die Teilnote selbst, nicht nachgerechnet.
 * Dieselbe Bedingung wie der X-Plane-Satz der G-Kachel (TouchdownAbschnitt).
 */
function kopfText(t: (k: string, o?: Record<string, unknown>) => string, a: Landeablauf, record: AblaufRecord): string {
  const vs = a.kontakte[a.haertester]!;
  const g = a.kontakte[a.hoechstesG]!;
  const text = t("landing.ablauf.kopf", {
    anzahl: a.kontakte.length,
    nr: a.haertester + 1,
    vs: fmtNumber(vs.vs_fpm, 0, "fpm"),
    nr_g: a.hoechstesG + 1,
    g: fmtNumber(g.scored_g, 2, "G"),
  });
  const xplane = (record.score_algorithm_version ?? 0) >= 19 && /x-?plane/i.test(record.sim_kind ?? "");
  if (!xplane) return text;
  const teilnote = record.sub_scores?.find((s) => s.key === "g_force" && !s.skipped)?.value;
  const gNote = teilnote != null ? Number.parseFloat(teilnote) : Number.NaN;
  if (g.scored_g == null || !Number.isFinite(gNote) || Math.abs(gNote - g.scored_g) < 0.005) return text;
  return `${text} ${t("landing.ablauf.g_umgerechnet", { g: teilnote })}`;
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
                      ft: fmtNumber(k.hopser_danach_ft, 1, "ft"),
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
