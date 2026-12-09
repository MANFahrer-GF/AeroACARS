// Gespeicherte Anmeldung beim Start holen.
//
// `phpvms_load_session` laeuft unter derselben Sperre wie Login und Flugstart
// und lehnt einen zweiten gleichzeitigen Aufruf mit `flight_setup_in_progress`
// ab. Beim Start fragen Hauptfenster und Sim-Tablet (oder ein schon
// verbundenes LAN-Tablet) im selben Moment — der Verlierer zeigte dann die
// Anmeldeseite, obwohl der Client angemeldet war (Test 09.12.2026). Darum:
// bei „belegt“ kurz warten und erneut fragen. Der andere Aufrufer haelt die
// Sperre fuer einen phpVMS-Abruf (`get_profile`); bis zu 15 s abwarten,
// damit ein langsamer Server nicht zur Anmeldeseite fuehrt.

export const SITZUNG_VERSUCHE = 50;
export const SITZUNG_PAUSE_MS = 300;

function code(e: unknown): string {
  return e && typeof e === "object" && "code" in e ? String((e as { code: unknown }).code) : "";
}

export async function sitzungLaden<T>(
  laden: () => Promise<T>,
  warten: (ms: number) => Promise<void> = (ms) => new Promise((r) => setTimeout(r, ms)),
): Promise<T> {
  for (let versuch = 1; ; versuch++) {
    try {
      return await laden();
    } catch (e) {
      if (code(e) !== "flight_setup_in_progress" || versuch >= SITZUNG_VERSUCHE) throw e;
      await warten(SITZUNG_PAUSE_MS);
    }
  }
}
