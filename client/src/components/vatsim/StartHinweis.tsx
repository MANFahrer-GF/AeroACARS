// Leerer Zustand der VATSIM- und Pilot-Ears-Seite: ein Programm fehlt oder
// läuft nicht. Eine Aussage, höchstens ein Knopf (T12).
import type { ReactNode } from "react";
import { openExternal } from "../../lib/ipc";

export function StartHinweis({
  titel, text, knopf, onKnopf, busy = false, fuss, link,
}: {
  titel: string;
  text: string;
  knopf?: string;
  onKnopf?: () => void;
  busy?: boolean;
  fuss?: ReactNode;
  link?: { text: string; url: string };
}) {
  return (
    <div className="vt-start">
      <section className="vt-karte vt-start__karte">
        <h3>{titel}</h3>
        <p className="vt-dim">{text}</p>
        {link && (
          <button className="button button--secondary" onClick={() => void openExternal(link.url)}>
            {link.text}<span aria-hidden="true"> ↗</span>
          </button>
        )}
        {knopf && (
          <button className="button button--primary" disabled={busy} onClick={onKnopf}>
            {knopf}
          </button>
        )}
        {fuss && <div className="vt-dim vt-klein vt-start__fuss">{fuss}</div>}
      </section>
    </div>
  );
}
