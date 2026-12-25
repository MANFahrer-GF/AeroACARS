// Hinweis im Hauptfenster zur PMDG-Freischaltung (Thomas 25.12.2026): fragt
// einmal, sobald eine PMDG ohne Cockpit-Daten geladen ist, erinnert nach dem
// Flug und meldet, was AeroACARS eingetragen hat. Nie zwischen Startlauf und
// Parkposition. Was wann dran ist, entscheidet `hinweisWaehlen`.
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { invoke } from "../lib/ipc";
import { hinweisWaehlen, inRuhe, usePmdgFreischaltung } from "../lib/pmdgFreischaltung";
import type { FlightPhase, PmdgStatus, SimConnectionState, SimSnapshot } from "../types";
import { Button, Notice } from "./ui";

const TAKT_MS = 10_000;
/** PMDG braucht nach dem Laden bis zu einer Minute, bis Daten kommen. */
export const GEDULD_MS = 90_000;
const GESEHEN_KEY = "aeroacars.pmdg.gesehen";

function gesehenLesen(): string[] {
  try {
    const v: unknown = JSON.parse(localStorage.getItem(GESEHEN_KEY) ?? "[]");
    return Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : [];
  } catch {
    return [];
  }
}

export function PmdgHinweis({
  simState,
  simSnapshot,
  phase,
  onAnleitung,
}: {
  simState: SimConnectionState;
  simSnapshot: SimSnapshot | null;
  phase: FlightPhase | null;
  /** Öffnet Einstellungen → Plugins mit der Anleitung. */
  onAnleitung: () => void;
}) {
  const { t } = useTranslation();
  const { stand, setzen, fehler } = usePmdgFreischaltung(TAKT_MS);
  const [status, setStatus] = useState<PmdgStatus | null>(null);
  const [datenFehlen, setDatenFehlen] = useState(false);
  const [liefOhne, setLiefOhne] = useState<string | null>(null);
  const [spaeter, setSpaeter] = useState(false);
  const [gesehen, setGesehen] = useState(gesehenLesen);
  const fehltSeit = useRef<{ paket: string; seit: number } | null>(null);
  const lage = useRef({ simState, simSnapshot, phase });
  lage.current = { simState, simSnapshot, phase };
  const aktiv = stand !== null;

  useEffect(() => {
    if (!aktiv) return;
    let weg = false;
    const lesen = async () => {
      let s: PmdgStatus | null;
      try {
        s = await invoke<PmdgStatus>("pmdg_status");
      } catch {
        return;
      }
      if (weg || !s) return;
      const { simState: sim, simSnapshot: snap, phase: ph } = lage.current;
      const geladen = sim === "connected" && !!snap?.aircraft_title && snap.fuel_total_kg > 0;
      const paket = s.paket ?? s.variant;
      if (geladen && s.looks_like_sdk_disabled && paket) {
        if (fehltSeit.current?.paket !== paket) fehltSeit.current = { paket, seit: Date.now() };
      } else {
        fehltSeit.current = null;
      }
      const fehlen = fehltSeit.current !== null && Date.now() - fehltSeit.current.seit >= GEDULD_MS;
      setStatus(s);
      setDatenFehlen(fehlen);
      if (s.ever_received) setLiefOhne(null);
      else if (fehlen && inRuhe(ph)) setLiefOhne(paket);
    };
    void lesen();
    const id = window.setInterval(() => void lesen(), TAKT_MS);
    return () => {
      weg = true;
      window.clearInterval(id);
    };
  }, [aktiv]);

  const nameOhne = liefOhne && (stand?.varianten.find((v) => v.paket === liefOhne)?.name ?? (liefOhne.includes("77") ? "777" : "737"));
  const h = hinweisWaehlen({ stand, status, datenFehlen, liefOhne: nameOhne, phase, spaeter, gesehen });
  if (!h) return null;

  const merken = (merkmal: string) => {
    // Nur Kennungen behalten, die es noch gibt: die Liste wächst nicht.
    const neu = [...gesehen.slice(-40), ...merkmal.split("\n")];
    setGesehen(neu);
    try {
      // „neustart/nach_msfs/von_hand“ gelten nur für diese Sitzung.
      localStorage.setItem(GESEHEN_KEY, JSON.stringify(neu.filter((m) => m.includes("|"))));
    } catch {
      /* noop */
    }
  };
  const anleitung = (
    <Button size="sm" onClick={onAnleitung}>
      {t("pmdg_frei.selbst")}
    </Button>
  );

  if ("merkmal" in h) {
    return (
      <Notice
        className="pmdg-hinweis"
        tone={h.art === "eingetragen" ? "success" : h.art === "nach_msfs" ? "info" : "warn"}
        title={t(`pmdg_frei.hinweis.${h.art}_titel`, { name: h.name })}
        detail={t(`pmdg_frei.hinweis.${h.art}`, { name: h.name })}
        actions={
          <>
            {h.art === "von_hand" && anleitung}
            <Button variant="quiet" size="sm" onClick={() => merken(h.merkmal)}>
              {t("pmdg_frei.ok")}
            </Button>
          </>
        }
      />
    );
  }

  const nachher = h.art === "nach_flug";
  const wegklicken = () => {
    setSpaeter(true);
    setLiefOhne(null);
  };
  return (
    <Notice
      className="pmdg-hinweis"
      tone="info"
      title={t(`pmdg_frei.hinweis.${h.art}_titel`, { name: h.name })}
      detail={fehler ? t("pmdg_frei.speichern_fehler") : t("pmdg_frei.hinweis.fragen")}
      actions={
        <>
          <Button variant="primary" size="sm" onClick={() => void setzen(true)}>
            {t("pmdg_frei.freischalten")}
          </Button>
          {anleitung}
          <Button variant="quiet" size="sm" onClick={wegklicken}>
            {t("pmdg_frei.spaeter")}
          </Button>
          {nachher && (
            <Button variant="quiet" size="sm" onClick={() => void setzen(false)}>
              {t("pmdg_frei.nie")}
            </Button>
          )}
        </>
      }
    />
  );
}
