import { describe, expect, it, vi } from "vitest";
import { SITZUNG_VERSUCHE, sitzungLaden } from "./sitzungLaden";

const belegt = { code: "flight_setup_in_progress", message: "busy" };
const sofort = () => Promise.resolve();

describe("sitzungLaden", () => {
  it("fragt bei belegter Sperre erneut und liefert dann die Sitzung", async () => {
    const laden = vi.fn().mockRejectedValueOnce(belegt).mockRejectedValueOnce(belegt).mockResolvedValue({ id: 1 });
    await expect(sitzungLaden(laden, sofort)).resolves.toEqual({ id: 1 });
    expect(laden).toHaveBeenCalledTimes(3);
  });

  it("reicht andere Fehler sofort durch (z. B. gesperrter Pilot)", async () => {
    const laden = vi.fn().mockRejectedValue({ code: "pilot_suspended" });
    await expect(sitzungLaden(laden, sofort)).rejects.toEqual({ code: "pilot_suspended" });
    expect(laden).toHaveBeenCalledTimes(1);
  });

  it("gibt nach der Hoechstzahl an Versuchen auf", async () => {
    const laden = vi.fn().mockRejectedValue(belegt);
    await expect(sitzungLaden(laden, sofort)).rejects.toEqual(belegt);
    expect(laden).toHaveBeenCalledTimes(SITZUNG_VERSUCHE);
  });
});
