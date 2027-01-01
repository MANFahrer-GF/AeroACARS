// „Neu in Generation N“ nach dem Neustart (30.10.2026, Thomas: die Piloten
// sehen nicht, was in einer Generation neu ist). Der Text steht in den
// Paket-Texten (`paket.neu_text`, DE/EN/IT) und kommt mit der Generation —
// ohne neuen Client. Gezeigt wird er einmal: „Verstanden“ merkt sich den
// (deutschen) Text, nicht die Generation. Eine Generation ohne neuen Text zeigt darum nichts
// Altes erneut, und ein leerer Text zeigt gar nichts. Im Flug kein Band.
//
// 01.01.2027 (Thomas: „zu viele Klicks“): Nach einem Client-Update (`clientNeu`)
// steht beides in diesem EINEN Band; das Release-Notes-Fenster springt nicht
// mehr von selbst auf, es öffnet über „Alle Änderungen“.
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { invoke } from "../lib/ipc";
import type { PaketInfo } from "./PaketUebersicht";

export const GESEHEN_KEY = "aeroacars.paket.neu_gesehen";

function gesehenLesen(): string | null {
  try {
    return localStorage.getItem(GESEHEN_KEY);
  } catch {
    return null;
  }
}

interface Props {
  imFlug: boolean;
  /** Ein Client-Update wartet: kein Band, nach dem Update steht alles in einem. */
  clientUpdateWartet: boolean;
  /** Version, auf die der Client seit dem letzten „Verstanden“ gewechselt ist. */
  clientNeu: string | null;
  onClientGesehen: () => void;
  onAenderungen: (version: string) => void;
  /** Steht das Band gerade? Dann wartet PaketHinweis mit der nächsten Generation. */
  onSichtbar?: (sichtbar: boolean) => void;
}

export function PaketNeu({ imFlug, clientUpdateWartet, clientNeu, onClientGesehen, onAenderungen, onSichtbar }: Props) {
  const { t, i18n } = useTranslation();
  const text = t("paket.neu_text", { defaultValue: "" }).trim();
  // Gemerkt wird der deutsche Text: sprachunabhängig, sonst käme dieselbe
  // Neuigkeit nach einem Sprachwechsel noch einmal (Prüfer 30.10.).
  const kennung = i18n.getFixedT("de")("paket.neu_text", { defaultValue: "" }).trim() || text;
  const [gesehen, setGesehen] = useState(gesehenLesen);
  const [generation, setGeneration] = useState<number | null>(null);

  useEffect(() => {
    void invoke<PaketInfo>("paket_info")
      .then((i) => setGeneration(i.generation))
      .catch(() => undefined);
  }, []);

  const paketNeu = text !== "" && kennung !== gesehen;
  const sichtbar = !imFlug && !clientUpdateWartet && (paketNeu || clientNeu !== null);
  useEffect(() => onSichtbar?.(sichtbar), [sichtbar, onSichtbar]);
  if (!sichtbar) return null;

  const verstanden = () => {
    if (paketNeu) {
      try {
        localStorage.setItem(GESEHEN_KEY, kennung);
      } catch {
        /* ohne Speicher: nur für diese Sitzung weg */
      }
      setGesehen(kennung);
    }
    if (clientNeu) onClientGesehen();
  };

  const titel = clientNeu
    ? t("paket.client_titel", { version: clientNeu })
    : generation
      ? t("paket.neu_titel", { n: generation })
      : t("paket.neu_titel_ohne");

  return (
    <div className="update-banner" role="status" aria-live="polite">
      <div className="update-banner__icon" aria-hidden="true">
        ✦
      </div>
      <div className="update-banner__text">
        <div className="update-banner__title">{titel}</div>
        <div className="update-banner__subtitle">{paketNeu ? text : t("paket.client_text")}</div>
      </div>
      <div className="update-banner__actions">
        <button type="button" className="button button--primary" onClick={verstanden}>
          {t("paket.neu_verstanden")}
        </button>
        {clientNeu && (
          <button type="button" className="button button--ghost" onClick={() => onAenderungen(clientNeu)}>
            {t("update.alle_aenderungen")}
          </button>
        )}
      </div>
    </div>
  );
}
