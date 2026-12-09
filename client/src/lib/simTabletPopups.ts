// Sim-Tablet: Chromium zeichnet Auswahllisten (`<select>`) und `alert()` als
// eigene Fenster. Die Bildübertragung erfasst nur die Seite, im Tablet fehlten
// sie also, und unter Windows erschienen sie auf dem Desktop (Prüfer
// 09.12.2026). Hier ersetzt: die Liste öffnet als Teil der Seite, `alert`
// als Hinweis mit OK-Knopf. Nur im Sim-Tablet aktiv (siehe main.tsx).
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

/** Die Optionen einer Auswahl als Liste über der Seite zeigen. */
export function listeOeffnen(sel: HTMLSelectElement): void {
  offen?.schliessen();
  const r = sel.getBoundingClientRect();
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
  for (const opt of Array.from(sel.options)) {
    const b = document.createElement("button");
    b.type = "button";
    b.setAttribute("role", "option");
    b.textContent = opt.textContent;
    knopfStil(b);
    if (opt.disabled) {
      b.disabled = true;
      b.style.opacity = "0.45";
    }
    if (opt.selected) {
      b.setAttribute("aria-selected", "true");
      b.style.background = "var(--surface-3,#1f2832)";
      b.style.fontWeight = "700";
    }
    b.addEventListener("click", (e) => {
      e.stopPropagation();
      schliessen();
      if (opt.value !== sel.value) auswahlSetzen(sel, opt.value);
    });
    liste.appendChild(b);
  }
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

/** Einmal beim Start im Sim-Tablet. Gibt eine Abmeldung zurück (Tests). */
export function simTabletPopupsErsetzen(): () => void {
  const runter = (e: MouseEvent) => {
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
  return () => {
    document.removeEventListener("mousedown", runter, true);
    document.removeEventListener("keydown", taste, true);
    document.removeEventListener("mouseover", ueber, true);
    window.alert = altAlert;
    window.print = altPrint;
    offen?.schliessen();
  };
}
