import { useEffect, useState } from "react";
import { invoke } from "./ipc";

const PFAD = "/api/kabinenansagen/briefing";
/** Webseiten, die den Weg schon bestätigt haben (für die Dauer des Programmlaufs). */
const bestaetigt = new Set<string>();

/**
 * Kann die Webseite der angemeldeten Airline Crew Stories annehmen? Bei der GSG
 * immer. Eine Partner-Airline braucht das Begleitmodul ab 1.1.0 mit
 * eingeschalteten Ansagen: Ein Aufruf ohne Flug gibt dann 422, sonst 404.
 * Bis zur Bestätigung und ohne Antwort `false`: lieber kein Knopf als einer,
 * der nur eine Fehlermeldung öffnet (Thomas 21.12.2026).
 */
async function moeglich(sitzung: string): Promise<boolean> {
  if (bestaetigt.has(sitzung)) return true;
  const a = await invoke<{ status?: unknown } | null>("modul_api", { methode: "GET", pfad: PFAD });
  const ja = a?.status === 422;
  if (ja) bestaetigt.add(sitzung);
  return ja;
}

async function istPartner(): Promise<boolean> {
  const i = await invoke<{ faehigkeiten?: unknown } | null>("paket_info");
  if (!Array.isArray(i?.faehigkeiten) || !i.faehigkeiten.includes("airlines-1")) return false;
  const liste = await invoke<{ kennung?: string; aktiv?: boolean }[] | null>("airlines_liste");
  const aktiv = Array.isArray(liste) ? liste.find((a) => a?.aktiv) : undefined;
  return !!aktiv?.kennung && aktiv.kennung !== "gsg";
}

/** `sitzung` = Adresse der Airline-Webseite; ein Airline-Wechsel fragt neu. */
export function useCrewStoryMoeglich(sitzung: string): boolean {
  const [ja, setJa] = useState(false);
  useEffect(() => {
    let weg = false;
    const setzen = (wert: boolean) => {
      if (!weg) setJa(wert);
    };
    void istPartner()
      .catch(() => false)
      .then(async (partner) => {
        if (!partner) return setzen(true);
        setzen(bestaetigt.has(sitzung));
        setzen(await moeglich(sitzung).catch(() => false));
      });
    return () => {
      weg = true;
    };
  }, [sitzung]);
  return ja;
}
