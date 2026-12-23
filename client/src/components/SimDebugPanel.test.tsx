import { describe, expect, it } from "vitest";
import { apuLaeuft } from "./SimDebugPanel";

describe("APU läuft", () => {
  it("nimmt die Meldung des Clients, auch wenn die Drehzahl dagegen spricht", () => {
    expect(apuLaeuft({ apu_running: true, apu_pct_rpm: null })).toBe(true);
    expect(apuLaeuft({ apu_running: false, apu_pct_rpm: 100 })).toBe(false);
    expect(apuLaeuft({ apu_running: null, apu_pct_rpm: 100 })).toBe(false);
  });
  it("rechnet bei Clients vor 3.3.12 aus der Drehzahl", () => {
    expect(apuLaeuft({ apu_pct_rpm: 100 })).toBe(true);
    expect(apuLaeuft({ apu_pct_rpm: 40 })).toBe(false);
    expect(apuLaeuft({ apu_pct_rpm: null })).toBe(false);
  });
});
