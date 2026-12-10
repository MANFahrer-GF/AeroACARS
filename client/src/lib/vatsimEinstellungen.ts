// Anzeige-Einstellungen der VATSIM-Seite (R18, R19, T5). Sie stehen im
// Einstellungsbereich, nicht auf der Seite, und gelten je Gerät (localStorage). Ab
// Client 3.3.1 teilen PC und Tablet die Farben über AeroACARS (`useGeteilteAnzeige`). Programm-Einstellungen (Wetter
// automatisch, Mitstarten) liegen dagegen im Client (`vatsim_*_setzen`).

import { useEffect, useState } from "react";
import { geteiltSetzen, type Geteilt } from "./vatsimGeteilt";

export const ANZEIGE_SCHLUESSEL = "aeroacars.vatsim.anzeige.v2";
const ALT_SCHLUESSEL = "aeroacars.vatsim.anzeige.v1";
const EREIGNIS = "aeroacars-vatsim-anzeige";

export type FarbGruppe = "del" | "gnd" | "twr" | "app" | "ctr" | "atis" | "ruft";
export const FARB_GRUPPEN: FarbGruppe[] = ["del", "gnd", "twr", "app", "ctr", "atis", "ruft"];

/** Hausfarben (wie im Entwurf); „standard“ setzt keine Variablen, die CSS-Werte gelten. */
export const STANDARD: Record<FarbGruppe, string> = {
  del: "#5b8def", gnd: "#4caf50", twr: "#e5534b", app: "#e08a2e", ctr: "#8e6bd8", atis: "#d4b62c", ruft: "#c45ad9",
};
/** Wie Handoff (`ControllerTheme.deuteranopiaSafe`, Okabe-Ito): bei Grünschwäche unterscheidbar. */
export const GRUENSCHWAECHE: Record<FarbGruppe, string> = {
  del: "#0072B2", gnd: "#009E73", twr: "#D55E00", app: "#E69F00", ctr: "#CC79A7", atis: "#F0E442", ruft: "#56B4E9",
};
/** Wie Handoff (`ControllerTheme.protanopiaSafe`, Okabe-Ito): bei Rotschwäche unterscheidbar. */
export const ROTSCHWAECHE: Record<FarbGruppe, string> = {
  del: "#0072B2", gnd: "#009E73", twr: "#E69F00", app: "#F0E442", ctr: "#9C7BC4", atis: "#56B4E9", ruft: "#CC79A7",
};
/** Gedeckt: weniger Sättigung für lange Nachtflüge. */
export const GEDECKT: Record<FarbGruppe, string> = {
  del: "#6f86b8", gnd: "#6f9a72", twr: "#b06a66", app: "#b38a5c", ctr: "#8a7aa8", atis: "#a89a5a", ruft: "#a070a8",
};

export interface Anzeige {
  vorlage: "standard" | "gruen" | "rot" | "gedeckt" | "eigen";
  eigen: Record<FarbGruppe, string>;
  /** Gespeicherte eigene Themen mit Namen (R18 wie Handoff `saveActive(as:)`). */
  themen: Thema[];
  /** Name des gewählten gespeicherten Themas (nur bei `vorlage: "eigen"`). */
  thema: string | null;
  /** Wie kräftig alle Zeilen in der Bereichsfarbe getönt sind, in %. Eigene Einstellung
   *  von AeroACARS: Handoff dunkelt stattdessen nicht relevante Zeilen ab. */
  zeilenton: number;
  /** Tablet: Bildschirm wach halten (Screen Wake Lock). */
  wach: boolean;
  /** Raster für mehrdeutige Tastenfeld-Eingaben. */
  raster: "833" | "25";
  /** Lotsen ausblenden, auf deren Frequenz man schon ist. */
  gerasteteAusblenden: boolean;
  /** Ton bei „Ruft dich“ und SELCAL. */
  ton: boolean;
}

export interface Thema {
  name: string;
  farben: Record<FarbGruppe, string>;
}

export const THEMEN_MAX = 10;
export const ZEILENTON_STANDARD = 20;

export const ANZEIGE_STANDARD: Anzeige = {
  vorlage: "standard",
  eigen: STANDARD,
  themen: [],
  thema: null,
  zeilenton: ZEILENTON_STANDARD,
  wach: false,
  raster: "833",
  gerasteteAusblenden: false,
  ton: true,
};

/** Gespeicherten (auch fremden, vom anderen Gerät) Stand auf alle Felder ergänzen. */
export function anzeigeAus(a: Partial<Anzeige>): Anzeige {
  // Bis 3.3.0 gab es eine einzige Vorlage „farbenblind“ (Okabe-Ito); sie wird Grünschwäche.
  const vorlage = (a.vorlage as string) === "farbenblind" ? "gruen" : a.vorlage;
  const themen = Array.isArray(a.themen)
    ? a.themen.filter((x) => x && typeof x.name === "string" && x.name.trim()).slice(0, THEMEN_MAX).map((x) => ({ name: x.name, farben: { ...STANDARD, ...x.farben } }))
    : [];
  const ton = typeof a.zeilenton === "number" && Number.isFinite(a.zeilenton) ? Math.min(45, Math.max(5, Math.round(a.zeilenton))) : ZEILENTON_STANDARD;
  return { ...ANZEIGE_STANDARD, ...a, vorlage: vorlage ?? "standard", eigen: { ...STANDARD, ...(a.eigen ?? {}) }, themen, zeilenton: ton };
}

/** Farben der gewählten Vorlage bzw. des eigenen Themas. */
export function farbenVon(a: Anzeige): Record<FarbGruppe, string> {
  switch (a.vorlage) {
    case "gruen": return GRUENSCHWAECHE;
    case "rot": return ROTSCHWAECHE;
    case "gedeckt": return GEDECKT;
    case "eigen": return a.eigen;
    default: return STANDARD;
  }
}

/** Aktuelle Farben unter einem Namen speichern; gleicher Name ersetzt (wie Handoff). */
export function themaSpeichern(a: Anzeige, name: string): Anzeige {
  const n = name.trim().slice(0, 30);
  if (!n) return a;
  const farben = { ...farbenVon(a) };
  const rest = a.themen.filter((x) => x.name !== n);
  if (rest.length >= THEMEN_MAX) return a;
  return { ...a, themen: [...rest, { name: n, farben }], vorlage: "eigen", eigen: farben, thema: n };
}

/** Gespeichertes Thema löschen; war es gewählt, gilt wieder Standard (wie Handoff). */
export function themaLoeschen(a: Anzeige, name: string): Anzeige {
  const themen = a.themen.filter((x) => x.name !== name);
  return a.thema === name ? { ...a, themen, vorlage: "standard", thema: null } : { ...a, themen };
}

export function anzeigeLesen(): Anzeige {
  try {
    const roh = localStorage.getItem(ANZEIGE_SCHLUESSEL);
    if (roh) return anzeigeAus(JSON.parse(roh) as Partial<Anzeige>);
    // Alte Fassung (vier Farbgruppen): nur Vorlage und „wach“ übernehmen.
    const alt = localStorage.getItem(ALT_SCHLUESSEL);
    if (alt) {
      const a = JSON.parse(alt) as { vorlage?: string; wach?: boolean };
      return { ...ANZEIGE_STANDARD, vorlage: a.vorlage === "farbenblind" ? "gruen" : "standard", wach: a.wach === true };
    }
  } catch {
    /* kaputter Eintrag: Standard */
  }
  return ANZEIGE_STANDARD;
}

export function anzeigeSpeichern(a: Anzeige, teilen = true): void {
  try {
    localStorage.setItem(ANZEIGE_SCHLUESSEL, JSON.stringify(a));
  } catch {
    /* nur Komfort */
  }
  window.dispatchEvent(new Event(EREIGNIS));
  if (!teilen) return;
  // Wie Handoff ThemeStore (400 ms): beim Ziehen am Farbregler nur den letzten Stand
  // an AeroACARS geben, nicht jedes Zwischenereignis (schreibt sonst jedes Mal vatsim.json).
  if (teilenZeitgeber !== undefined) window.clearTimeout(teilenZeitgeber);
  teilenZeitgeber = window.setTimeout(() => {
    teilenZeitgeber = undefined;
    void geteiltSetzen("anzeige", farbTeil(a));
  }, TEILEN_BUENDEL_MS);
}
export const TEILEN_BUENDEL_MS = 400;
let teilenZeitgeber: number | undefined;

/** Geteilt werden nur die Farben (wie Handoff Anheften und Lesestand teilt);
 * Wachhalten, Ton, Raster und Ausblenden bleiben je Gerät. */
const GETEILTE_FELDER = ["vorlage", "eigen", "themen", "thema", "zeilenton"] as const;
export function farbTeil(a: Partial<Anzeige>): Partial<Anzeige> {
  return Object.fromEntries(GETEILTE_FELDER.filter((k) => k in a).map((k) => [k, a[k]])) as Partial<Anzeige>;
}

const ANZEIGE_UEBERNOMMEN = "aeroacars.vatsim.anzeige.geteilt.v1";

/**
 * R18 für PC und Tablet: folgt der in AeroACARS verwahrten Anzeige. Hat AeroACARS
 * noch keine, gibt dieses Gerät seine bisherige einmal ab (Umzug vom Gerätespeicher).
 * `geteilt` fehlt bei Clients vor 3.3.1: dann bleibt alles je Gerät.
 */
export function useGeteilteAnzeige(geteilt: Geteilt | null | undefined): void {
  const fern = geteilt ? JSON.stringify(geteilt.anzeige ?? null) : undefined;
  useEffect(() => {
    if (fern === undefined) return;
    try {
      if (fern === "null") {
        // Umzug nur einmal, und als erledigt gemerkt erst, wenn AeroACARS ihn angenommen hat.
        if (localStorage.getItem(ANZEIGE_UEBERNOMMEN) === null && localStorage.getItem(ANZEIGE_SCHLUESSEL)) {
          void geteiltSetzen("anzeige", farbTeil(anzeigeLesen())).then((ok) => { if (ok) localStorage.setItem(ANZEIGE_UEBERNOMMEN, "1"); });
        }
        return;
      }
      localStorage.setItem(ANZEIGE_UEBERNOMMEN, "1");
      const jetzt = anzeigeLesen();
      const neu = anzeigeAus({ ...jetzt, ...farbTeil(JSON.parse(fern) as Partial<Anzeige>) });
      if (JSON.stringify(neu) !== JSON.stringify(jetzt)) anzeigeSpeichern(neu, false);
    } catch {
      /* kaputter Wert: beim Gerät bleiben */
    }
  }, [fern]);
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
  const ton: Record<string, string> = a.zeilenton !== ZEILENTON_STANDARD ? { "--vatsim-zeilenton": `${a.zeilenton}%` } : {};
  if (a.vorlage === "standard") return ton;
  const farben = farbenVon(a);
  return {
    ...ton,
    ...Object.fromEntries(FARB_GRUPPEN.filter((g) => /^#[0-9a-fA-F]{6}$/.test(farben[g] ?? "")).map((g) => [`--vatsim-farbe-${g}`, farben[g]])),
  };
}
