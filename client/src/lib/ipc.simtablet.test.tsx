// @vitest-environment-options {"url": "http://127.0.0.1:47848/"}
//
// Sim-Tablet (08.12.2026): Die Oberflaeche im Tablet des Simulators holt
// sich den Token ohne PIN von `/api/sim-auth`. Nur an genau dieser Adresse.
import { describe, it, expect, vi, afterEach } from "vitest";
import { render, screen, act } from "@testing-library/react";

const ipc = await import("./ipc");
const { SimTabletWarten, SIM_TABLET_WIEDERHOLUNG_MS } = await import(
  "../components/SimTabletWarten"
);

afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
  localStorage.clear();
});

function antwort(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), { status });
}

describe("Sim-Tablet-Anmeldung", () => {
  it("erkennt die Sim-Adresse", () => {
    expect(window.location.host).toBe("127.0.0.1:47848");
    expect(ipc.istSimTablet()).toBe(true);
  });

  it("holt den Token per POST und speichert ihn", async () => {
    const f = vi.spyOn(globalThis, "fetch").mockResolvedValue(antwort(200, { token: "t-sim" }));
    expect(await ipc.simTabletAnmelden()).toBe(true);
    expect(f).toHaveBeenCalledWith("/api/sim-auth", { method: "POST" });
    expect(ipc.getRemoteToken()).toBe("t-sim");
    expect(ipc.hasRemoteToken()).toBe(true);
  });

  it("speichert nichts bei 403 oder kaputter Antwort", async () => {
    vi.spyOn(globalThis, "fetch").mockResolvedValueOnce(antwort(403, {}));
    expect(await ipc.simTabletAnmelden()).toBe(false);
    vi.spyOn(globalThis, "fetch").mockResolvedValueOnce(antwort(200, { token: 5 }));
    expect(await ipc.simTabletAnmelden()).toBe(false);
    vi.spyOn(globalThis, "fetch").mockRejectedValueOnce(new TypeError("offline"));
    expect(await ipc.simTabletAnmelden()).toBe(false);
    expect(ipc.getRemoteToken()).toBeNull();
  });

  it("Warteseite versucht es weiter, bis AeroACARS antwortet", async () => {
    vi.useFakeTimers();
    const f = vi
      .spyOn(globalThis, "fetch")
      .mockResolvedValueOnce(antwort(403, {}))
      .mockResolvedValueOnce(antwort(200, { token: "t2" }));
    const fertig = vi.fn();
    render(<SimTabletWarten onAuthenticated={fertig} />);
    await act(async () => {});
    expect(fertig).not.toHaveBeenCalled();
    expect(screen.getByRole("heading")).toBeTruthy();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(SIM_TABLET_WIEDERHOLUNG_MS);
    });
    expect(f).toHaveBeenCalledTimes(2);
    expect(fertig).toHaveBeenCalledTimes(1);
  });
});
