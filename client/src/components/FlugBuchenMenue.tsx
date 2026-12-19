// „Flug buchen“ in der Kopfzeile der Buchungsliste: Buchen bleibt auf der Webseite
// (Entscheidung vom 21.06.2026), das Menü führt nur auf die Buchungswege, die
// die Airline hat (Mehr-Airline: `airline_links`; GSG alle vier).
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { AirlineLinks } from "../lib/airlineLinks";

const WEGE = [
  { link: "flights", schluessel: "bids.buchen_flugplan" },
  { link: "live_schedules", schluessel: "bids.buchen_live" },
  { link: "freeflight", schluessel: "bids.buchen_freiflug" },
  { link: "adventures", schluessel: "bids.buchen_adventures" },
] as const;

interface Props {
  /** `null`, solange die Links laden: dann kein Menü. */
  links: AirlineLinks | null;
  onOeffnen: (url: string) => void;
}

export function FlugBuchenMenue({ links, onOeffnen }: Props) {
  const { t } = useTranslation();
  const [offen, setOffen] = useState(false);
  const wurzel = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!offen) return;
    const klick = (e: MouseEvent) => {
      if (!wurzel.current?.contains(e.target as Node)) setOffen(false);
    };
    const taste = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOffen(false);
    };
    document.addEventListener("mousedown", klick);
    window.addEventListener("keydown", taste);
    return () => {
      document.removeEventListener("mousedown", klick);
      window.removeEventListener("keydown", taste);
    };
  }, [offen]);

  const wege = WEGE.flatMap((w) => {
    const url = links?.[w.link];
    return url ? [{ ...w, url }] : [];
  });
  if (wege.length === 0) return null;

  return (
    <div className="bids__buchen" ref={wurzel}>
      <button type="button" className="bids__refresh" aria-haspopup="menu" aria-expanded={offen} onClick={() => setOffen((o) => !o)}>
        {t("bids.buchen")}
      </button>
      {offen && (
        <div className="bids__buchen-menue" role="menu">
          {wege.map((w) => (
            <button
              key={w.link}
              type="button"
              role="menuitem"
              onClick={() => {
                setOffen(false);
                onOeffnen(w.url);
              }}
            >
              {t(w.schluessel)}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
