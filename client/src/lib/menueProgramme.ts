// Zusatzprogramme in der Menüleiste (vPilot-Plugin = Reiter „VATSIM“,
// Pilot Ears = Reiter „Pilot Ears“). Wer ein Programm nicht nutzt, blendet
// den Reiter aus, damit die Leiste nicht wächst. Gilt je Gerät (wie die
// übrigen VATSIM-Anzeigen); gefragt wird im Einrichtungs-Assistenten,
// änderbar unter Einstellungen › Cockpit. Ohne Eintrag sind beide sichtbar
// (bisheriges Verhalten).
import { useEffect, useState } from "react";

export const MENUE_KEY = "aeroacars.menue.programme";
const EREIGNIS = "aeroacars-menue-programme";

export interface MenueProgramme {
  vatsim: boolean;
  pilotears: boolean;
}

export const MENUE_STANDARD: MenueProgramme = { vatsim: true, pilotears: true };

export function menueLesen(): MenueProgramme {
  try {
    const roh = JSON.parse(localStorage.getItem(MENUE_KEY) ?? "null") as Partial<MenueProgramme> | null;
    if (!roh || typeof roh !== "object") return { ...MENUE_STANDARD };
    return {
      vatsim: roh.vatsim !== false,
      pilotears: roh.pilotears !== false,
    };
  } catch {
    return { ...MENUE_STANDARD };
  }
}

export function menueSpeichern(m: MenueProgramme): void {
  try {
    localStorage.setItem(MENUE_KEY, JSON.stringify({ vatsim: m.vatsim, pilotears: m.pilotears }));
  } catch {
    /* ohne Speicher gilt die Wahl bis zum Neustart nicht; Anzeige folgt trotzdem */
  }
  window.dispatchEvent(new Event(EREIGNIS));
}

export function useMenueProgramme(): [MenueProgramme, (m: MenueProgramme) => void] {
  const [m, setM] = useState<MenueProgramme>(menueLesen);
  useEffect(() => {
    const neu = () => setM(menueLesen());
    window.addEventListener(EREIGNIS, neu);
    window.addEventListener("storage", neu);
    return () => {
      window.removeEventListener(EREIGNIS, neu);
      window.removeEventListener("storage", neu);
    };
  }, []);
  return [m, menueSpeichern];
}
