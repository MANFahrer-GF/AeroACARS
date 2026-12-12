// Senderverzeichnis-Attrappe für die VATSIM-Vorschau (gekoppelte Frequenzen,
// Thomas 12.12.2026). EDDF_N_APP wie live am 12.12.2026 (120.805 + 125.355,
// 120.155, 136.130); der Turm koppelt zwei Bahnfrequenzen und hört Guard mit.
export * from "../lib/vatsimKopplung.ts";
import { senderAusRoh, type SenderJe } from "../lib/vatsimKopplung.ts";

const FRA = { latDeg: 50.0232, lonDeg: 8.5377, heightAglM: 30 };
const ROH = [
  { callsign: "EDDF_N_APP", transceivers: [120805000, 125355000, 120155000, 136130000].map((frequency) => ({ frequency, ...FRA })) },
  { callsign: "EDDF_TWR", transceivers: [119900000, 124855000, 136500000, 121500015].map((frequency) => ({ frequency, ...FRA })) },
];

export function ladeSender(): Promise<SenderJe> {
  return Promise.resolve(senderAusRoh(ROH));
}
