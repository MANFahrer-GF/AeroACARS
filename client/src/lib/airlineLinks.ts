// Mehr-Airline: Seiten der Airline-Webseite (Buchungswege, Wetter-Briefing).
// Der Kern liefert sie je Profil (`airline_links`, Faehigkeit `airlines-1`):
// GSG fest, andere Airlines nur, was ihr Begleitmodul meldet. Ein aelterer
// Kern kennt nur GSG — dann gelten die bisherigen festen Seiten.
import { useEffect, useState } from "react";
import { invoke } from "./ipc";

export type AirlineLinkSchluessel = "dashboard" | "flights" | "live_schedules" | "freeflight" | "adventures" | "weatherbriefing";
export type AirlineLinks = Partial<Record<AirlineLinkSchluessel, string>>;

/** Seiten bis 3.3.7 (nur GSG), fuer einen Kern ohne `airlines-1`. */
export const GSG_LINKS: AirlineLinks = {
  dashboard: "https://german-sky-group.eu/dashboard",
  flights: "https://german-sky-group.eu/flights",
  live_schedules: "https://german-sky-group.eu/live-schedules",
  freeflight: "https://german-sky-group.eu/dfreeflight",
  adventures: "https://german-sky-group.eu/adventures",
  weatherbriefing: "https://german-sky-group.eu/weatherbriefing",
};

export async function airlineLinksLaden(): Promise<AirlineLinks> {
  const info = await Promise.resolve(invoke<{ faehigkeiten?: unknown }>("paket_info")).catch(() => null);
  if (!Array.isArray(info?.faehigkeiten) || !info.faehigkeiten.includes("airlines-1")) return GSG_LINKS;
  try {
    const r = await invoke<{ links?: AirlineLinks }>("airline_links");
    return r?.links ?? {};
  } catch {
    return {};
  }
}

/** Links des geltenden Profils; `null`, solange sie laden. */
export function useAirlineLinks(): AirlineLinks | null {
  const [links, setLinks] = useState<AirlineLinks | null>(null);
  useEffect(() => {
    let weg = false;
    void airlineLinksLaden().then((l) => {
      if (!weg) setLinks(l);
    });
    return () => {
      weg = true;
    };
  }, []);
  return links;
}
