// Berichtigung einer Landung (06.12.2026): Vermerk im Kopf. GESPIEGELT in die
// Webapp (scripts/anzeige-sync.mjs), damit beide Seiten denselben Satz zeigen.
import { useTranslation } from "react-i18next";
import type { Berichtigung } from "../lib/berichtigung";
import { fmtNumber } from "../lib/landungsFormat";

/** ISO-Datum → TT.MM.JJJJ, ohne Zeitzone (fest auf beiden Seiten). */
function datum(am: string): string {
  const m = /^(\d{4})-(\d{2})-(\d{2})/.exec(am);
  return m ? `${m[3]}.${m[2]}.${m[1]}` : am;
}

export function BerichtigungsVermerk({ record }: { record: { berichtigung?: Berichtigung | null } }) {
  const { t } = useTranslation();
  const b = record.berichtigung;
  if (!b) return null;
  return (
    <p className="lande-ablauf-kopf berichtigung-vermerk" data-testid="berichtigung-vermerk">
      {t("landing.berichtigt.vermerk", {
        am: datum(b.am),
        grund: b.grund,
        vs: b.vorher.landing_rate_fpm != null ? fmtNumber(b.vorher.landing_rate_fpm, 0, "fpm") : "—",
        note: b.vorher.score_numeric != null ? Math.round(b.vorher.score_numeric) : "—",
      })}
    </p>
  );
}
