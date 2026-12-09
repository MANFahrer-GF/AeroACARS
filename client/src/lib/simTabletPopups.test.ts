import { describe, it, expect, afterEach } from "vitest";
import { simTabletPopupsErsetzen } from "./simTabletPopups";

let ab: (() => void) | null = null;
afterEach(() => {
  ab?.();
  ab = null;
  document.body.innerHTML = "";
});

function auswahl(): HTMLSelectElement {
  document.body.innerHTML =
    '<select id="s"><option value="de">Deutsch</option><option value="en">English</option><option value="it" disabled>Italiano</option></select>';
  return document.getElementById("s") as HTMLSelectElement;
}

describe("Sim-Tablet: Popups als Teil der Seite", () => {
  it("öffnet beim Klick die eigene Liste statt der Chromium-Liste", () => {
    ab = simTabletPopupsErsetzen();
    const sel = auswahl();
    const ev = new MouseEvent("mousedown", { bubbles: true, cancelable: true, button: 0 });
    sel.dispatchEvent(ev);
    expect(ev.defaultPrevented).toBe(true);
    const optionen = document.querySelectorAll('[role="option"]');
    expect(Array.from(optionen).map((o) => o.textContent)).toEqual(["Deutsch", "English", "Italiano"]);
    expect((optionen[2] as HTMLButtonElement).disabled).toBe(true);
  });

  it("Auswahl setzt den Wert und meldet change (für React)", () => {
    ab = simTabletPopupsErsetzen();
    const sel = auswahl();
    let gemeldet = "";
    sel.addEventListener("change", () => (gemeldet = sel.value));
    sel.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, cancelable: true, button: 0 }));
    (document.querySelectorAll('[role="option"]')[1] as HTMLButtonElement).click();
    expect(sel.value).toBe("en");
    expect(gemeldet).toBe("en");
    expect(document.querySelector('[role="listbox"]')).toBeNull();
  });

  it("Tastatur (Leertaste) öffnet ebenfalls die eigene Liste", () => {
    ab = simTabletPopupsErsetzen();
    const sel = auswahl();
    const ev = new KeyboardEvent("keydown", { key: " ", bubbles: true, cancelable: true });
    sel.dispatchEvent(ev);
    expect(ev.defaultPrevented).toBe(true);
    expect(document.querySelector('[role="listbox"]')).not.toBeNull();
  });

  it("alert() erscheint als Hinweis in der Seite", () => {
    ab = simTabletPopupsErsetzen();
    window.alert("Fehler beim Fortsetzen");
    const h = document.querySelector('[role="alertdialog"]');
    expect(h?.textContent).toContain("Fehler beim Fortsetzen");
    (h!.querySelector("button") as HTMLButtonElement).click();
    expect(document.querySelector('[role="alertdialog"]')).toBeNull();
  });

  it("Tooltips: title wandert vor dem Zeigen in aria-label (kein Chromium-Fenster)", () => {
    ab = simTabletPopupsErsetzen();
    document.body.innerHTML = '<button id="k" title="Speichern"><span id="i">x</span></button><a id="l" title="T" aria-label="eigen">y</a>';
    document.getElementById("i")!.dispatchEvent(new MouseEvent("mouseover", { bubbles: true }));
    const k = document.getElementById("k")!;
    expect(k.hasAttribute("title")).toBe(false);
    expect(k.getAttribute("aria-label")).toBe("Speichern");
    document.getElementById("l")!.dispatchEvent(new MouseEvent("mouseover", { bubbles: true }));
    expect(document.getElementById("l")!.getAttribute("aria-label")).toBe("eigen");
  });

  it("window.print öffnet nichts und meldet afterprint (sonst hinge der PDF-Export)", () => {
    ab = simTabletPopupsErsetzen();
    let gemeldet = 0;
    const h = () => { gemeldet += 1; };
    window.addEventListener("afterprint", h);
    window.print();
    window.removeEventListener("afterprint", h);
    expect(gemeldet).toBe(1);
  });

  it("Datumsfeld: Alt+Pfeil und F4 öffnen den Kalender nicht, Tippen bleibt", () => {
    ab = simTabletPopupsErsetzen();
    document.body.innerHTML = '<input id="d" type="datetime-local" />';
    const d = document.getElementById("d")!;
    const alt = new KeyboardEvent("keydown", { key: "ArrowDown", altKey: true, bubbles: true, cancelable: true });
    d.dispatchEvent(alt);
    expect(alt.defaultPrevented).toBe(true);
    const f4 = new KeyboardEvent("keydown", { key: "F4", bubbles: true, cancelable: true });
    d.dispatchEvent(f4);
    expect(f4.defaultPrevented).toBe(true);
    const ziffer = new KeyboardEvent("keydown", { key: "1", bubbles: true, cancelable: true });
    d.dispatchEvent(ziffer);
    expect(ziffer.defaultPrevented).toBe(false);
  });

  it("ohne Aufruf (Hauptfenster, LAN) bleibt alles beim Alten", () => {
    const sel = auswahl();
    const ev = new MouseEvent("mousedown", { bubbles: true, cancelable: true, button: 0 });
    sel.dispatchEvent(ev);
    expect(ev.defaultPrevented).toBe(false);
  });
});
