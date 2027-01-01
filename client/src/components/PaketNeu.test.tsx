// „Neu in Generation N“ nach dem Neustart (30.10.2026, Thomas).
import { describe, it, expect, beforeAll, beforeEach, vi } from "vitest";
import { render, screen, act, fireEvent } from "@testing-library/react";
import i18next from "i18next";
import { initReactI18next } from "react-i18next";
import deCommon from "../../../bundle/texte/de.json";

const invokeMock = vi.fn();
vi.mock("../lib/ipc", () => ({
  invoke: (...a: unknown[]) => invokeMock(...a),
  isTauri: true,
}));

import { PaketNeu, GESEHEN_KEY } from "./PaketNeu";

const TEXT = deCommon.paket.neu_text;

beforeAll(async () => {
  if (!i18next.isInitialized) {
    await i18next.use(initReactI18next).init({
      lng: "de",
      resources: { de: { common: deCommon } },
      defaultNS: "common",
      interpolation: { escapeValue: false },
    });
  }
});

beforeEach(() => {
  localStorage.clear();
  i18next.addResource("de", "common", "paket.neu_text", TEXT);
  invokeMock.mockReset();
  invokeMock.mockResolvedValue({ generation: 57 });
});

const gesehen = vi.fn();
const aenderungen = vi.fn();
const rendern = async (imFlug = false, clientNeu: string | null = null, clientUpdateWartet = false) => {
  let r!: ReturnType<typeof render>;
  await act(async () => {
    r = render(<PaketNeu imFlug={imFlug} clientUpdateWartet={clientUpdateWartet} clientNeu={clientNeu} onClientGesehen={gesehen} onAenderungen={aenderungen} />);
  });
  return r;
};

describe("PaketNeu", () => {
  it("die Paket-Texte haben einen Text für Piloten", () => {
    expect(TEXT.trim().length).toBeGreaterThan(20);
  });

  it("zeigt den Text der Generation mit ihrer Nummer", async () => {
    await rendern();
    expect(screen.getByText("Neu in Generation 57")).toBeTruthy();
    expect(screen.getByText(TEXT)).toBeTruthy();
  });

  it("„Verstanden“ blendet aus und merkt sich den Text — derselbe Text kommt nicht wieder", async () => {
    const r = await rendern();
    fireEvent.click(screen.getByText("Verstanden"));
    expect(r.container.textContent).toBe("");
    expect(localStorage.getItem(GESEHEN_KEY)).toBe(TEXT);
    r.unmount();
    const neu = await rendern();
    expect(neu.container.textContent).toBe("");
  });

  it("ein neuer Text in einer späteren Generation erscheint wieder", async () => {
    localStorage.setItem(GESEHEN_KEY, TEXT);
    i18next.addResource("de", "common", "paket.neu_text", "Etwas anderes ist neu.");
    await rendern();
    expect(screen.getByText("Etwas anderes ist neu.")).toBeTruthy();
  });

  it("im Flug und bei leerem Text: kein Band", async () => {
    expect((await rendern(true)).container.textContent).toBe("");
    i18next.addResource("de", "common", "paket.neu_text", "  ");
    expect((await rendern()).container.textContent).toBe("");
  });

  it("nach „Verstanden“ auf Deutsch kommt dieselbe Neuigkeit auf Englisch nicht wieder", async () => {
    i18next.addResourceBundle("en", "common", { paket: { neu_text: "Same news in English." } }, true, true);
    const r = await rendern();
    fireEvent.click(screen.getByText("Verstanden"));
    r.unmount();
    await act(async () => {
      await i18next.changeLanguage("en");
    });
    try {
      expect((await rendern()).container.textContent).toBe("");
    } finally {
      await act(async () => {
        await i18next.changeLanguage("de");
      });
    }
  });

  // 01.01.2027 (Thomas: „einfach zu viele Klicks“)
  it("Client und Generation neu: EIN Band, EIN „Verstanden“ für beides", async () => {
    gesehen.mockClear();
    const r = await rendern(false, "3.3.16");
    expect(r.container.querySelectorAll(".update-banner").length).toBe(1);
    expect(screen.getByText("AeroACARS 3.3.16 ist installiert")).toBeTruthy();
    expect(screen.getByText(TEXT)).toBeTruthy();
    fireEvent.click(screen.getByText("Alle Änderungen"));
    expect(aenderungen).toHaveBeenCalledWith("3.3.16");
    expect(gesehen).not.toHaveBeenCalled();
    fireEvent.click(screen.getByText("Verstanden"));
    expect(gesehen).toHaveBeenCalledTimes(1);
    expect(localStorage.getItem(GESEHEN_KEY)).toBe(TEXT);
  });

  it("nur der Client neu: Band ohne den alten Paket-Text, im Flug keins", async () => {
    localStorage.setItem(GESEHEN_KEY, TEXT);
    const r = await rendern(false, "3.3.16");
    expect(screen.getByText(deCommon.paket.client_text)).toBeTruthy();
    expect(screen.queryByText(TEXT)).toBeNull();
    r.unmount();
    expect((await rendern(true, "3.3.16")).container.textContent).toBe("");
  });

  it("wartet ein Client-Update: kein Band, der Text bleibt ungelesen", async () => {
    const r = await rendern(false, null, true);
    expect(r.container.textContent).toBe("");
    expect(localStorage.getItem(GESEHEN_KEY)).toBeNull();
    r.unmount();
    await rendern();
    expect(screen.getByText(TEXT)).toBeTruthy();
  });

  it("nur die Generation neu: kein „Alle Änderungen“", async () => {
    await rendern();
    expect(screen.queryByText("Alle Änderungen")).toBeNull();
  });

  it("eingebauter Stand (Generation 0): Titel ohne Nummer statt „Generation 0“", async () => {
    invokeMock.mockResolvedValue({ generation: 0 });
    await rendern();
    expect(screen.getByText("Neu in diesem Paket")).toBeTruthy();
  });

  it("ohne paket_info (älterer Kern): Titel ohne Nummer", async () => {
    invokeMock.mockRejectedValue("unbekannt");
    await rendern();
    expect(screen.getByText("Neu in diesem Paket")).toBeTruthy();
  });
});
