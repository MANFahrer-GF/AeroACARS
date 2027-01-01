// Update-Meldungen in der ganzen App (01.01.2027, Thomas: „einfach zu viele
// Klicks“): Die Einzeltests sehen nicht, ob App.tsx die Meldungen richtig
// gegeneinander ausblendet. Nachgebildet ist nur der Kern (Tauri-`invoke`).
import { describe, it, expect, beforeAll, beforeEach, afterEach, vi } from "vitest";
import { render, screen, act, fireEvent, cleanup, waitFor } from "@testing-library/react";
import i18next from "i18next";
import { initReactI18next } from "react-i18next";
import deCommon from "../../bundle/texte/de.json";

type Antwort = (werte: Record<string, unknown>) => unknown;
const kern = vi.hoisted(() => {
  const k = { befehle: {} as Record<string, unknown>, rufe: [] as string[] };
  let n = 1;
  Object.assign(globalThis, {
    __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener: () => undefined },
    __TAURI_INTERNALS__: {
      metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main", windowLabel: "main" } },
      transformCallback: () => n++,
      unregisterCallback: () => undefined,
      convertFileSrc: (p: string) => p,
      invoke: async (cmd: string, werte: Record<string, unknown> = {}) => {
        if (cmd.startsWith("plugin:event|")) return n++;
        const befehl = cmd === "shell_request" ? String(werte.befehl) : cmd;
        k.rufe.push(befehl);
        const a = k.befehle[befehl];
        if (a === undefined) throw { code: "unbekannt", message: befehl };
        return typeof a === "function" ? (a as Antwort)(werte) : a;
      },
    },
  });
  return k;
});

import App from "./App";
import { GESEHEN_KEY } from "./components/PaketNeu";

const LAST_SEEN = "aeroacars.releaseNotes.lastSeenVersion";
const TEXT = deCommon.paket.neu_text;
const UPDATE = { rid: 1, currentVersion: "3.3.15", version: "3.3.16", date: null, body: "", rawJson: {} };
const wartend = (generation: number) => ({ id: "x", generation, bewertung_fassung: 30 });
const paketInfo = (naechster: unknown = null) => ({
  herkunft: "paket", id: "150-ab", generation: 150, flug_offen: false, neuinstallation: false, naechster_start: naechster,
});
const baender = () => [...document.querySelectorAll(".update-banner__title")].map((e) => e.textContent);

beforeAll(async () => {
  window.matchMedia ??= ((q: string) => ({
    matches: false, media: q, addEventListener: () => undefined, removeEventListener: () => undefined,
    addListener: () => undefined, removeListener: () => undefined,
  })) as unknown as typeof window.matchMedia;
  if (!i18next.isInitialized) {
    await i18next.use(initReactI18next).init({
      lng: "de", resources: { de: { common: deCommon } }, defaultNS: "common", interpolation: { escapeValue: false },
    });
  }
  await i18next.changeLanguage("de");
});

beforeEach(() => {
  localStorage.clear();
  localStorage.setItem(LAST_SEEN, "3.3.15");
  localStorage.setItem(GESEHEN_KEY, TEXT);
  localStorage.setItem("aeroacars.errorReporting.enabled", "false");
  kern.rufe.length = 0;
  kern.befehle = {
    app_info: { name: "AeroACARS", version: "3.3.15", commit: null },
    "plugin:updater|check": null,
    paket_info: paketInfo(),
    phpvms_load_session: {
      base_url: "https://example.test",
      profile: { id: 1, pilot_id: 1, ident: "GSG0001", name: "Testpilot", email: null, airline_id: 1, curr_airport: "EDDF", home_airport: "EDDF", airline: null, rank: null },
    },
    flight_status: null,
    flight_wiederaufnahme_steht_aus: false,
    flight_discover_resumable: [],
    phpvms_get_bids: [],
    unfall_warteschlange_offen: [],
    news_fetch: [],
    ui_state_seed: (w: Record<string, unknown>) => w.values ?? {},
    sim_status: { state: "disconnected", kind: "off", snapshot: null, last_error: null, available: true },
    fetch_release_notes: { tag_name: "v3.3.16", name: "v3.3.16", body: "Text der Version", published_at: "2027-01-01T00:00:00Z", html_url: "https://example.test" },
  };
});
afterEach(cleanup);

const starten = async () => {
  render(<App />);
  await waitFor(() => expect(kern.rufe).toContain("flight_wiederaufnahme_steht_aus"));
  await act(async () => { await new Promise((f) => setTimeout(f, 50)); });
};
/** Das Update kommt erst in der laufenden Sitzung (kein Pflicht-Fenster). */
const updateErscheint = async () => {
  kern.befehle["plugin:updater|check"] = UPDATE;
  localStorage.setItem("aeroacars.update.last_check_at", "0");
  await act(async () => {
    window.dispatchEvent(new Event("focus"));
    await new Promise((f) => setTimeout(f, 50));
  });
};

describe("App: eine Update-Meldung zur Zeit", () => {
  it("ungelesene Generation, dann kommt der Client: nur noch das Client-Band, ohne Kopf-Knopf", async () => {
    localStorage.setItem(GESEHEN_KEY, "älterer Text");
    await starten();
    expect(baender()).toEqual(["Neu in Generation 150"]);
    await updateErscheint();
    expect(baender()).toEqual(["Neue Version v3.3.16 ist verfügbar"]);
    expect(document.querySelector(".update-button")).toBeNull();
  });

  it("wartende Generation, dann kommt der Client: nur noch das Client-Band", async () => {
    kern.befehle.paket_info = paketInfo(wartend(151));
    await starten();
    expect(baender()).toEqual(["Neues Paket bereit: Generation 151"]);
    await updateErscheint();
    expect(baender()).toEqual(["Neue Version v3.3.16 ist verfügbar"]);
  });

  it("ungelesene Generation und die nächste wartet: erst die eine, nach „Verstanden“ die andere", async () => {
    localStorage.setItem(GESEHEN_KEY, "älterer Text");
    kern.befehle.paket_info = paketInfo(wartend(151));
    await starten();
    expect(baender()).toEqual(["Neu in Generation 150"]);
    fireEvent.click(screen.getByText("Verstanden"));
    await waitFor(() => expect(baender()).toEqual(["Neues Paket bereit: Generation 151"]));
  });

  it("nach „Später“: kein Band, der Kopf-Knopf bleibt als Weg", async () => {
    await starten();
    await updateErscheint();
    fireEvent.click(screen.getByText("Später"));
    expect(baender()).toEqual([]);
    expect(document.querySelector(".update-button")).not.toBeNull();
  });

  it("Neustart mitten im Flug, Wiederaufnahme offen: kein Band, der Kopf-Knopf bleibt", async () => {
    kern.befehle.flight_wiederaufnahme_steht_aus = true;
    kern.befehle["plugin:updater|check"] = UPDATE;
    await starten();
    expect(baender()).toEqual([]);
    expect(document.querySelector(".update-button")).not.toBeNull();
  });

  it("Client und Generation neu: ein Band, das Textfenster springt nicht auf", async () => {
    localStorage.setItem(LAST_SEEN, "3.3.14");
    localStorage.setItem(GESEHEN_KEY, "älterer Text");
    await starten();
    expect(baender()).toEqual(["AeroACARS 3.3.15 ist installiert"]);
    expect(kern.rufe).not.toContain("fetch_release_notes");
    fireEvent.click(screen.getByText("Verstanden"));
    expect(baender()).toEqual([]);
    expect(localStorage.getItem(LAST_SEEN)).toBe("3.3.15");
    expect(localStorage.getItem(GESEHEN_KEY)).toBe(TEXT);
  });

  it("„Alle Änderungen“ vor dem Update merkt sich die neue Version nicht", async () => {
    await starten();
    await updateErscheint();
    fireEvent.click(screen.getByText("Alle Änderungen"));
    fireEvent.click(await screen.findByText(deCommon.release_notes.dismiss));
    expect(screen.queryByText(deCommon.release_notes.dismiss)).toBeNull();
    expect(localStorage.getItem(LAST_SEEN)).toBe("3.3.15");
  });

  it("Installation gescheitert: die Generation wird wieder angeboten", async () => {
    kern.befehle.paket_info = paketInfo(wartend(151));
    await starten();
    await updateErscheint();
    await act(async () => {
      fireEvent.click(screen.getByText("Jetzt aktualisieren"));
      await new Promise((f) => setTimeout(f, 50));
    });
    expect(kern.rufe).toContain("update_installieren");
    // Der Grund steht lesbar da (vorher „[object Object]“).
    expect(document.querySelector(".update-banner")?.textContent).toContain("Fehler: update_installieren");
    expect(baender()).toContain("Neues Paket bereit: Generation 151");
  });

  it("auf diesem Rechner übersprungene Version hält die Generation nicht zurück", async () => {
    localStorage.setItem("aeroacars.update.gate_skip_version", "3.3.16");
    kern.befehle.paket_info = paketInfo(wartend(151));
    await starten();
    await updateErscheint();
    expect(baender()).toContain("Neues Paket bereit: Generation 151");
  });
});
