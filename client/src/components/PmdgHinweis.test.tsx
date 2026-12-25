import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import de from "../../../bundle/texte/de.json";
import type { FlightPhase, PmdgStatus, SimSnapshot } from "../types";
import type { PmdgFreischaltung } from "../lib/pmdgFreischaltung";

const invokeMock = vi.fn();
vi.mock("../lib/ipc", () => ({ isTauri: true, invoke: (...a: unknown[]) => invokeMock(...a), formatIpcError: String }));

import { GEDULD_MS, PmdgHinweis } from "./PmdgHinweis";
import { PmdgPremiumPanel } from "./PmdgPremiumPanel";

const T = de.pmdg_frei;
const snap = { aircraft_title: "PMDG 737-800", fuel_total_kg: 5000 } as SimSnapshot;
let stand: PmdgFreischaltung;
let status: PmdgStatus;
let alterKern = false;

beforeEach(() => {
  vi.useFakeTimers();
  localStorage.clear();
  alterKern = false;
  status = { variant: "ng3", paket: "738", subscribed: true, ever_received: false, stale_secs: null, looks_like_sdk_disabled: true };
  stand = {
    unterstuetzt: true,
    zustimmung: null,
    varianten: [
      { id: "s|738", paket: "738", name: "737-800", auch: "BBJ2, BCF, BDSF", familie: "ng3", simulator: "s", lage: "aus", schreibungen: 0, eingetragen_am: null, daten_gesehen: false, fehler: false },
      { id: "s|77f", paket: "77f", name: "777F", auch: "", familie: "x777", simulator: "s", lage: "nie_geladen", schreibungen: 0, eingetragen_am: null, daten_gesehen: false, fehler: false },
    ],
  };
  invokeMock.mockReset();
  invokeMock.mockImplementation(async (cmd: string, args?: { an: boolean }) => {
    if (cmd === "pmdg_status") return status;
    if (alterKern) throw new Error("unbekannter Befehl");
    if (cmd === "pmdg_freischaltung_setzen") stand = { ...stand, zustimmung: args!.an };
    return stand;
  });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

// In Schritten: Effekte laufen erst, wenn ein `act` endet.
const warte = async (ms: number) => {
  for (let rest = ms; rest >= 0; rest -= 10_000) await act(async () => void (await vi.advanceTimersByTimeAsync(Math.min(rest, 10_000))));
};
const bau = (phase: FlightPhase | null, onAnleitung = vi.fn()) => (
  <PmdgHinweis simState="connected" simSnapshot={snap} phase={phase} onAnleitung={onAnleitung} />
);

describe("PmdgHinweis", () => {
  it("wartet, fragt, schaltet frei und sagt, wann es gilt", async () => {
    render(bau("boarding"));
    await warte(GEDULD_MS - 20_000);
    expect(screen.queryByRole("status")).toBeNull();
    await warte(30_000);
    expect(screen.getByRole("status")).toHaveTextContent("PMDG 737-800 erkannt");
    fireEvent.click(screen.getByText(T.freischalten));
    await warte(0);
    expect(invokeMock).toHaveBeenCalledWith("pmdg_freischaltung_setzen", { an: true });
    expect(screen.getByRole("status")).toHaveTextContent(T.hinweis.nach_msfs);
    fireEvent.click(screen.getByText(T.ok));
    expect(screen.queryByRole("status")).toBeNull();
    stand.varianten[0] = { ...stand.varianten[0], lage: "an", schreibungen: 1, eingetragen_am: 7 };
    status = { ...status, variant: null, paket: null, looks_like_sdk_disabled: false };
    await warte(10_000);
    expect(screen.getByRole("status")).toHaveTextContent("PMDG freigeschaltet: 737-800. Gilt ab dem nächsten MSFS-Start.");
  });

  it("„Später“ hält bis nach dem Flug, dann einmal erinnern; „Nicht mehr fragen“ ist ein Nein", async () => {
    const { rerender } = render(bau("boarding"));
    await warte(GEDULD_MS + 10_000);
    fireEvent.click(screen.getByText(T.spaeter));
    expect(screen.queryByRole("status")).toBeNull();
    rerender(bau("cruise"));
    await warte(20_000);
    expect(screen.queryByRole("status")).toBeNull();
    rerender(bau("blocks_on"));
    expect(screen.getByRole("status")).toHaveTextContent("Dieser Flug lief ohne Cockpit-Daten der PMDG 737-800.");
    fireEvent.click(screen.getByText(T.nie));
    await warte(0);
    expect(invokeMock).toHaveBeenCalledWith("pmdg_freischaltung_setzen", { an: false });
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("„Selbst eintragen“ öffnet die Anleitung; ein älterer Kern zeigt nichts", async () => {
    const auf = vi.fn();
    const { unmount } = render(bau(null, auf));
    await warte(GEDULD_MS + 10_000);
    fireEvent.click(screen.getByText(T.selbst));
    expect(auf).toHaveBeenCalled();
    unmount();
    alterKern = true;
    render(bau(null));
    await warte(GEDULD_MS + 10_000);
    expect(screen.queryByRole("status")).toBeNull();
  });
});

describe("Einstellungen → Plugins", () => {
  it("zeigt Schalter und Lage je Variante; ohne den Befehl bleibt die Anleitung offen", async () => {
    const { unmount } = render(<PmdgPremiumPanel simState="connected" simSnapshot={snap} />);
    await warte(0);
    expect(screen.getByText("auch BBJ2, BCF, BDSF")).toBeInTheDocument();
    expect(screen.getByText(T.lage.erst_laden)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("checkbox"));
    await warte(0);
    expect(screen.getByRole("checkbox")).toBeChecked();
    expect(screen.getByText(T.lage.vorgemerkt)).toBeInTheDocument();
    expect(screen.getByText(T.lage.nach_msfs)).toBeInTheDocument();
    unmount();
    alterKern = true;
    render(<PmdgPremiumPanel simState="connected" simSnapshot={snap} />);
    await warte(0);
    expect(screen.queryByRole("checkbox")).toBeNull();
    expect(screen.getByText(de.pmdg_panel.sdk_disabled_explanation)).toBeInTheDocument();
  });
});
