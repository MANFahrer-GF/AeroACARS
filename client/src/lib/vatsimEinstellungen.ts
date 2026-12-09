// Anzeige-Einstellungen der VATSIM-Seite (R18, R19, T5). Sie stehen im
// Einstellungsbereich, nicht auf der Seite, und gelten je Gerät (localStorage:
// das Tablet über die LAN-Brücke hat eigene). Programm-Einstellungen (Wetter
// automatisch, Mitstarten) liegen dagegen im Client (`vatsim_*_setzen`).

import { useEffect, useState } from "react";

export const ANZEIGE_SCHLUESSEL = "aeroacars.vatsim.anzeige.v2";
const ALT_SCHLUESSEL = "aeroacars.vatsim.anzeige.v1";
const EREIGNIS = "aeroacars-vatsim-anzeige";

export type FarbGruppe = "del" | "gnd" | "twr" | "app" | "ctr" | "atis" | "ruft";
export const FARB_GRUPPEN: FarbGruppe[] = ["del", "gnd", "twr", "app", "ctr", "atis", "ruft"];

/** Hausfarben (wie im Entwurf); „standard“ setzt keine Variablen, die CSS-Werte gelten. */
export const STANDARD: Record<FarbGruppe, string> = {
  del: "#5b8def", gnd: "#4caf50", twr: "#e5534b", app: "#e08a2e", ctr: "#8e6bd8", atis: "#d4b62c", ruft: "#c45ad9",
};
/** Okabe-Ito: auch bei Rot-Grün-Schwäche unterscheidbar. */
export const FARBENBLIND: Record<FarbGruppe, string> = {
  del: "#0072B2", gnd: "#56B4E9", twr: "#D55E00", app: "#E69F00", ctr: "#009E73", atis: "#F0E442", ruft: "#CC79A7",
};
/** Gedeckt: weniger Sättigung für lange Nachtflüge. */
export const GEDECKT: Record<FarbGruppe, string> = {
  del: "#6f86b8", gnd: "#6f9a72", twr: "#b06a66", app: "#b38a5c", ctr: "#8a7aa8", atis: "#a89a5a", ruft: "#a070a8",
};

export interface Anzeige {
  vorlage: "standard" | "farbenblind" | "gedeckt" | "eigen";
  eigen: Record<FarbGruppe, string>;
  /** Tablet: Bildschirm wach halten (Screen Wake Lock). */
  wach: boolean;
  /** Raster für mehrdeutige Tastenfeld-Eingaben. */
  raster: "833" | "25";
  /** Lotsen ausblenden, auf deren Frequenz man schon ist. */
  gerasteteAusblenden: boolean;
  /** Ton bei „Ruft dich“ und SELCAL. */
  ton: boolean;
}

export const ANZEIGE_STANDARD: Anzeige = {
  vorlage: "standard",
  eigen: STANDARD,
  wach: false,
  raster: "833",
  gerasteteAusblenden: false,
  ton: true,
};

export function anzeigeLesen(): Anzeige {
  try {
    const roh = localStorage.getItem(ANZEIGE_SCHLUESSEL);
    if (roh) {
      const a = JSON.parse(roh) as Partial<Anzeige>;
      return { ...ANZEIGE_STANDARD, ...a, eigen: { ...STANDARD, ...(a.eigen ?? {}) } };
    }
    // Alte Fassung (vier Farbgruppen): nur Vorlage und „wach“ übernehmen.
    const alt = localStorage.getItem(ALT_SCHLUESSEL);
    if (alt) {
      const a = JSON.parse(alt) as { vorlage?: string; wach?: boolean };
      return { ...ANZEIGE_STANDARD, vorlage: a.vorlage === "farbenblind" ? "farbenblind" : "standard", wach: a.wach === true };
    }
  } catch {
    /* kaputter Eintrag: Standard */
  }
  return ANZEIGE_STANDARD;
}

export function anzeigeSpeichern(a: Anzeige): void {
  try {
    localStorage.setItem(ANZEIGE_SCHLUESSEL, JSON.stringify(a));
  } catch {
    /* nur Komfort */
  }
  window.dispatchEvent(new Event(EREIGNIS));
}

/** Liest die Anzeige und folgt Änderungen aus den Einstellungen (auch aus anderen Fenstern). */
export function useAnzeige(): [Anzeige, (a: Anzeige) => void] {
  const [a, setA] = useState<Anzeige>(anzeigeLesen);
  useEffect(() => {
    const neu = () => setA(anzeigeLesen());
    window.addEventListener(EREIGNIS, neu);
    window.addEventListener("storage", neu);
    return () => {
      window.removeEventListener(EREIGNIS, neu);
      window.removeEventListener("storage", neu);
    };
  }, []);
  return [a, anzeigeSpeichern];
}

/** CSS-Variablen der Bereichsfarben; „standard“ setzt keine (Hausfarben aus vatsim.css). */
export function farbVariablen(a: Anzeige): Record<string, string> {
  const farben = a.vorlage === "farbenblind" ? FARBENBLIND : a.vorlage === "gedeckt" ? GEDECKT : a.vorlage === "eigen" ? a.eigen : null;
  if (!farben) return {};
  return Object.fromEntries(
    FARB_GRUPPEN.filter((g) => /^#[0-9a-fA-F]{6}$/.test(farben[g] ?? "")).map((g) => [`--vatsim-farbe-${g}`, farben[g]]),
  );
}
