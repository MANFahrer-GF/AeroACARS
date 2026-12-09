// Reiter „VATSIM“ (vPilot-Brücke) nur, wenn das Programm die Befehle kennt
// (Fähigkeit `vatsim-1`) UND der Host vPilot kann (Windows). Über die LAN-Brücke
// fragt `frage` den Host, nicht das Tablet; auf dem Mac meldet er `unterstuetzt: false`.
export async function vatsimVerfuegbar(
  faehigkeiten: readonly unknown[],
  frage: () => Promise<{ unterstuetzt?: boolean } | null | undefined>,
): Promise<boolean> {
  if (!faehigkeiten.includes("vatsim-1")) return false;
  try {
    return (await frage())?.unterstuetzt === true;
  } catch {
    return false;
  }
}
