// Sim-Tablet: Chromium zeichnet Auswahllisten (`<select>`) und `alert()` als
// eigene Fenster. Die Bildübertragung erfasst nur die Seite, im Tablet fehlten
// sie also, und unter Windows erschienen sie auf dem Desktop (Prüfer
// 09.12.2026). Hier ersetzt: die Liste öffnet als Teil der Seite, `alert`
// als Hinweis mit OK-Knopf. Ebenso die Vorschlagsliste von `<input list>`
// (`<datalist>`) und der Farbwähler `<input type="color">` (VATSIM-Seite,
// Prüfer 09.12.2026). Nur im Sim-Tablet aktiv (siehe main.tsx).
//
// Bewusst ohne React: es muss jede `<select>` der App abdecken, auch in
// Komponenten, die davon nichts wissen.

const LISTE_KLASSE = "sim-popup-liste";
const HINWEIS_KLASSE = "sim-popup-hinweis";

let offen: { schliessen: () => void } | null = null;

function knopfStil(b: HTMLElement): void {
  b.style.cssText =
    "display:block;width:100%;text-align:left;padding:10px 14px;border:0;" +
    "background:transparent;color:var(--text,#e6edf3);font:inherit;cursor:pointer;";
}

/** Wert setzen wie ein Nutzer: React hört auf das native `change`. */
export function auswahlSetzen(sel: HTMLSelectElement, wert: string): void {
  const setter = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value")?.set;
  if (setter) setter.call(sel, wert);
  else sel.value = wert;
  sel.dispatchEvent(new Event("input", { bubbles: true }));
  sel.dispatchEvent(new Event("change", { bubbles: true }));
}

/** Ein Eintrag der Liste über der Seite. */
interface Eintrag {
  text: string;
  gewaehlt?: boolean;
  gesperrt?: boolean;
  /** Farbfeld vor dem Text (Farbwähler). */
  farbe?: string;
}

/** Wert eines Eingabefelds setzen wie ein Nutzer (React hört auf `input`). */
export function eingabeSetzen(el: HTMLInputElement, wert: string): void {
  const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set;
  if (setter) setter.call(el, wert);
  else el.value = wert;
  el.dispatchEvent(new Event("input", { bubbles: true }));
  el.dispatchEvent(new Event("change", { bubbles: true }));
}

/** Die Optionen einer Auswahl als Liste über der Seite zeigen. */
export function listeOeffnen(sel: HTMLSelectElement): void {
  const optionen = Array.from(sel.options);
  listeZeigen(
    sel,
    optionen.map((o) => ({ text: o.textContent ?? "", gewaehlt: o.selected, gesperrt: o.disabled })),
    (i) => {
      if (optionen[i].value !== sel.value) auswahlSetzen(sel, optionen[i].value);
    },
  );
}

/** Vorschläge eines `<input list>` (aus seiner `<datalist>`) als Liste zeigen. */
export function vorschlaegeOeffnen(el: HTMLInputElement, liste: HTMLDataListElement): void {
  const werte = Array.from(liste.options).map((o) => o.value).filter((w) => w !== "");
  if (werte.length === 0) return;
  listeZeigen(
    el,
    Array.from(liste.options)
      .filter((o) => o.value !== "")
      .map((o) => ({ text: o.label && o.label !== o.value ? `${o.value} · ${o.label}` : o.value, gewaehlt: o.value === el.value })),
    (i) => eingabeSetzen(el, werte[i]),
  );
}

/** Farben zur Auswahl statt des Chromium-Farbwählers. */
export const SIM_FARBEN = [
  "#2f9e44", "#37b24d", "#1c7ed6", "#4dabf7", "#7048e8", "#ae3ec9",
  "#e03131", "#f76707", "#f59f00", "#d4b62c", "#868e96", "#e6edf3",
] as const;

/** Farbwahl als Liste von Farbfeldern. */
export function farbenOeffnen(el: HTMLInputElement): void {
  const aktuell = el.value.toLowerCase();
  const farben = SIM_FARBEN.includes(aktuell as (typeof SIM_FARBEN)[number]) ? [...SIM_FARBEN] : [aktuell, ...SIM_FARBEN];
  listeZeigen(
    el,
    farben.map((f) => ({ text: f, farbe: f, gewaehlt: f === aktuell })),
    (i) => {
      if (farben[i] !== aktuell) eingabeSetzen(el, farben[i]);
    },
  );
}

function listeZeigen(anker: HTMLElement, eintraege: Eintrag[], waehlen: (i: number) => void): void {
  offen?.schliessen();
  const r = anker.getBoundingClientRect();
  const schleier = document.createElement("div");
  schleier.className = LISTE_KLASSE;
  schleier.style.cssText = "position:fixed;inset:0;z-index:2147483646;background:transparent;";
  const liste = document.createElement("div");
  liste.setAttribute("role", "listbox");
  const unten = window.innerHeight - r.bottom;
  const hoch = Math.max(unten, r.top) - 8;
  liste.style.cssText =
    "position:fixed;overflow:auto;border-radius:6px;" +
    "background:var(--surface-2,#151b22);border:1px solid var(--border,#2a3440);" +
    "box-shadow:0 12px 32px rgba(0,0,0,.5);" +
    `left:${Math.max(4, r.left)}px;min-width:${Math.max(160, r.width)}px;` +
    `max-height:${Math.max(120, Math.min(hoch, window.innerHeight * 0.7))}px;` +
    (unten >= r.top ? `top:${r.bottom + 2}px;` : `bottom:${window.innerHeight - r.top + 2}px;`);
  eintraege.forEach((eintrag, i) => {
    const b = document.createElement("button");
    b.type = "button";
    b.setAttribute("role", "option");
    knopfStil(b);
    if (eintrag.farbe) {
      const feld = document.createElement("span");
      feld.style.cssText = `display:inline-block;width:14px;height:14px;margin-right:8px;vertical-align:-2px;border-radius:3px;background:${eintrag.farbe};`;
      b.appendChild(feld);
    }
    b.appendChild(document.createTextNode(eintrag.text));
    if (eintrag.gesperrt) {
      b.disabled = true;
      b.style.opacity = "0.45";
    }
    if (eintrag.gewaehlt) {
      b.setAttribute("aria-selected", "true");
      b.style.background = "var(--surface-3,#1f2832)";
      b.style.fontWeight = "700";
    }
    b.addEventListener("click", (e) => {
      e.stopPropagation();
      schliessen();
      waehlen(i);
    });
    liste.appendChild(b);
  });
  const schliessen = () => {
    schleier.remove();
    if (offen?.schliessen === schliessen) offen = null;
  };
  schleier.addEventListener("mousedown", (e) => {
    if (e.target === schleier) schliessen();
  });
  schleier.appendChild(liste);
  document.body.appendChild(schleier);
  offen = { schliessen };
  const gewaehlt = liste.querySelector<HTMLElement>("[aria-selected=true]");
  if (gewaehlt && typeof gewaehlt.scrollIntoView === "function") gewaehlt.scrollIntoView({ block: "nearest" });
}

/** `alert()` als Hinweis in der Seite (blockiert nicht, OK schließt). */
export function hinweisZeigen(text: unknown): void {
  const schleier = document.createElement("div");
  schleier.className = HINWEIS_KLASSE;
  schleier.setAttribute("role", "alertdialog");
  schleier.style.cssText =
    "position:fixed;inset:0;z-index:2147483647;display:flex;align-items:center;" +
    "justify-content:center;background:rgba(0,0,0,.55);";
  const box = document.createElement("div");
  box.style.cssText =
    "max-width:min(560px,90vw);padding:18px 20px;border-radius:10px;white-space:pre-wrap;" +
    "background:var(--surface-2,#151b22);color:var(--text,#e6edf3);border:1px solid var(--border,#2a3440);";
  const p = document.createElement("p");
  p.style.margin = "0 0 14px";
  p.textContent = String(text ?? "");
  const ok = document.createElement("button");
  ok.type = "button";
  ok.className = "button";
  ok.textContent = "OK";
  ok.addEventListener("click", () => schleier.remove());
  box.append(p, ok);
  schleier.appendChild(box);
  document.body.appendChild(schleier);
  ok.focus();
}

const OEFFNEN_TASTEN = new Set([" ", "Enter", "F4"]);
/** Felder mit eigenem Chromium-Wähler (Kalender, Uhrzeit). */
const WAEHLER_TYPEN = new Set(["date", "datetime-local", "time", "month", "week"]);

function hatWaehler(el: EventTarget | null): boolean {
  return el instanceof HTMLInputElement && WAEHLER_TYPEN.has(el.type);
}

/** Datalist eines Eingabefelds; nimmt ihm das `list`-Attribut, damit Chromium
 * seine eigene Vorschlagsliste (ein eigenes Fenster) nicht mehr öffnet. */
function datalistVon(el: HTMLInputElement): HTMLDataListElement | null {
  const id = el.getAttribute("list") ?? el.dataset.simListe;
  if (!id) return null;
  if (el.hasAttribute("list")) {
    el.dataset.simListe = id;
    el.removeAttribute("list");
  }
  const d = document.getElementById(id);
  return d instanceof HTMLDataListElement ? d : null;
}

function istEingabe(el: EventTarget | null): el is HTMLInputElement {
  return el instanceof HTMLInputElement && !el.disabled && !el.readOnly;
}

/** Einmal beim Start im Sim-Tablet. Gibt eine Abmeldung zurück (Tests). */
export function simTabletPopupsErsetzen(): () => void {
  const runter = (e: MouseEvent) => {
    if (e.button === 0 && istEingabe(e.target)) {
      const el = e.target;
      if (el.type === "color") {
        e.preventDefault(); // sonst öffnet Chromium den Farbwähler als Fenster
        farbenOeffnen(el);
        return;
      }
      const liste = datalistVon(el);
      if (liste) {
        // Fokus und Tippen bleiben, die Vorschläge kommen als Liste in der Seite.
        vorschlaegeOeffnen(el, liste);
        return;
      }
    }
    const sel = (e.target as Element | null)?.closest?.("select");
    if (!sel || sel.disabled || sel.multiple || e.button !== 0) return;
    e.preventDefault(); // sonst öffnet Chromium seine eigene Liste
    sel.focus();
    listeOeffnen(sel);
  };
  const taste = (e: KeyboardEvent) => {
    // Kalender und Co.: Tippen bleibt, nur der Wähler (ein eigenes Fenster)
    // geht nicht auf. Den Knopf dafür blendet App.css aus (.sim-tablet).
    if (hatWaehler(e.target) && (e.key === "F4" || (e.altKey && (e.key === "ArrowDown" || e.key === "ArrowUp")))) {
      e.preventDefault();
      return;
    }
    if (istEingabe(e.target) && (e.key === "ArrowDown" || e.key === "F4")) {
      const el = e.target;
      if (el.type === "color") {
        e.preventDefault();
        farbenOeffnen(el);
        return;
      }
      const liste = datalistVon(el);
      if (liste) {
        e.preventDefault();
        vorschlaegeOeffnen(el, liste);
        return;
      }
    }
    if (istEingabe(e.target) && e.target.type === "color" && (e.key === " " || e.key === "Enter")) {
      e.preventDefault();
      farbenOeffnen(e.target);
      return;
    }
    const sel = e.target as HTMLElement | null;
    if (!(sel instanceof HTMLSelectElement) || sel.disabled || sel.multiple) return;
    if (OEFFNEN_TASTEN.has(e.key) || (e.altKey && (e.key === "ArrowDown" || e.key === "ArrowUp"))) {
      e.preventDefault();
      listeOeffnen(sel);
    }
  };
  // Tooltips (title) zeichnet Chromium als eigenes Fenster an der Maus, also
  // neben dem Tablet-Bild. Vor dem Zeigen den Text in aria-label umlagern.
  const ueber = (e: MouseEvent) => {
    const el = (e.target as Element | null)?.closest?.("[title]");
    if (!el) return;
    const text = el.getAttribute("title");
    el.removeAttribute("title");
    if (text && !el.hasAttribute("aria-label")) el.setAttribute("aria-label", text);
  };
  // Den Farbwähler öffnet Chromium bei der Aktivierung (click), nicht schon
  // bei mousedown: click (auch aus Leertaste/Enter) also ebenfalls verhindern.
  const klick = (e: MouseEvent) => {
    if (e.target instanceof HTMLInputElement && e.target.type === "color") e.preventDefault();
  };
  // Fokus über Label oder Tab: das list-Attribut sofort umlagern, sonst blendet
  // Chromium beim Tippen seine eigene Vorschlagsliste (ein Fenster) ein.
  const fokus = (e: FocusEvent) => {
    if (e.target instanceof HTMLInputElement) datalistVon(e.target);
  };
  const altAlert = window.alert;
  const altPrint = window.print;
  window.alert = hinweisZeigen;
  // Druckvorschau wäre ein eigenes Fenster und hielte die Seite an. Der
  // PDF-Knopf ist im Sim-Tablet ausgeblendet; das hier fängt den Rest ab.
  window.print = () => {
    window.dispatchEvent(new Event("afterprint"));
  };
  document.addEventListener("mousedown", runter, true);
  document.addEventListener("keydown", taste, true);
  document.addEventListener("mouseover", ueber, true);
  document.addEventListener("click", klick, true);
  document.addEventListener("focusin", fokus, true);
  return () => {
    document.removeEventListener("click", klick, true);
    document.removeEventListener("focusin", fokus, true);
    document.removeEventListener("mousedown", runter, true);
    document.removeEventListener("keydown", taste, true);
    document.removeEventListener("mouseover", ueber, true);
    window.alert = altAlert;
    window.print = altPrint;
    offen?.schliessen();
  };
}
