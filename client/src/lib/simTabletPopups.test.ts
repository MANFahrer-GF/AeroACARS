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

  it("Vorschlagsliste (<datalist>): eigene Liste statt Chromium-Fenster, Wahl setzt den Wert", () => {
    ab = simTabletPopupsErsetzen();
    document.body.innerHTML =
      '<input id="r" list="v"><datalist id="v"><option value="DLH4AB" label="SimBrief"></option><option value="DLH5364"></option></datalist>';
    const el = document.getElementById("r") as HTMLInputElement;
    let gemeldet = "";
    el.addEventListener("input", () => (gemeldet = el.value));
    el.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, cancelable: true, button: 0 }));
    expect(el.hasAttribute("list"), "Chromium bekommt keine Liste mehr").toBe(false);
    const optionen = document.querySelectorAll('[role="option"]');
    expect(Array.from(optionen).map((o) => o.textContent)).toEqual(["DLH4AB · SimBrief", "DLH5364"]);
    (optionen[1] as HTMLButtonElement).click();
    expect(el.value).toBe("DLH5364");
    expect(gemeldet).toBe("DLH5364");
    // Pfeil runter öffnet sie erneut (Attribut ist weg, Liste bleibt bekannt).
    el.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true, cancelable: true }));
    expect(document.querySelectorAll('[role="option"]')).toHaveLength(2);
  });

  it("Farbwähler: Farbfelder in der Seite statt Chromium-Fenster", () => {
    ab = simTabletPopupsErsetzen();
    document.body.innerHTML = '<input id="f" type="color" value="#123456">';
    const el = document.getElementById("f") as HTMLInputElement;
    let gemeldet = "";
    el.addEventListener("change", () => (gemeldet = el.value));
    const ev = new MouseEvent("mousedown", { bubbles: true, cancelable: true, button: 0 });
    el.dispatchEvent(ev);
    expect(ev.defaultPrevented).toBe(true);
    const optionen = document.querySelectorAll('[role="option"]');
    expect(optionen[0].textContent, "aktuelle Farbe zuerst").toBe("#123456");
    (optionen[1] as HTMLButtonElement).click();
    expect(gemeldet).toBe("#2f9e44");
  });

  it("Farbwähler: auch click (Aktivierung) wird verhindert, sonst öffnet Chromium sein Fenster", () => {
    ab = simTabletPopupsErsetzen();
    document.body.innerHTML = '<input id="f" type="color" value="#123456">';
    const klick = new MouseEvent("click", { bubbles: true, cancelable: true, button: 0 });
    document.getElementById("f")!.dispatchEvent(klick);
    expect(klick.defaultPrevented).toBe(true);
  });

  it("Datalist: Fokus über das Label nimmt Chromium die Liste schon vor dem Tippen", () => {
    ab = simTabletPopupsErsetzen();
    document.body.innerHTML =
      '<label><span id="t">Rufzeichen</span><input id="r" list="v"></label><datalist id="v"><option value="DLH4AB"></option></datalist>';
    const el = document.getElementById("r") as HTMLInputElement;
    el.focus();
    expect(el.hasAttribute("list")).toBe(false);
    el.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true, cancelable: true }));
    expect(document.querySelectorAll('[role="option"]')).toHaveLength(1);
  });

  it("ohne Aufruf (Hauptfenster, LAN) bleibt alles beim Alten", () => {
    const sel = auswahl();
    const ev = new MouseEvent("mousedown", { bubbles: true, cancelable: true, button: 0 });
    sel.dispatchEvent(ev);
    expect(ev.defaultPrevented).toBe(false);
  });
});
