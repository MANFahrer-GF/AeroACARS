// Feed-Attrappe für die VATSIM-Vorschau: passende Lotsen und Verkehr um EDDF.
export { ratingLabel } from "../lib/vatsimKarte.ts";
export type { VatsimData } from "../lib/vatsimKarte.ts";
import type { VatsimData, VatSpyData } from "../lib/vatsimKarte.ts";

const FEED: VatsimData = {
  pilots: [
    { callsign: "DLH4AB", cid: 1234567, latitude: 50.033, longitude: 8.57, altitude: 364, groundspeed: 0, heading: 250, flight_plan: { departure: "EDDF", arrival: "EGLL", aircraft_short: "A20N" } },
    { callsign: "BAW907", latitude: 50.1, longitude: 8.3, altitude: 6000, groundspeed: 250, heading: 70, flight_plan: { departure: "EGLL", arrival: "EDDF", aircraft_short: "A321" } },
    { callsign: "CFG1KM", latitude: 50.03, longitude: 8.55, altitude: 364, groundspeed: 12, heading: 180, flight_plan: { departure: "EDDF", arrival: "LEPA", aircraft_short: "A320" } },
    { callsign: "UAE45", latitude: 50.4, longitude: 8.9, altitude: 23000, groundspeed: 410, heading: 230, flight_plan: { departure: "OMDB", arrival: "EDDF", aircraft_short: "A388" } },
  ],
  controllers: [
    { callsign: "EDDF_TWR", frequency: "119.900", facility: 4, rating: 4, latitude: null, longitude: null, name: "Jonas M." },
    { callsign: "EDDF_N_GND", frequency: "121.800", facility: 3, rating: 3, latitude: null, longitude: null, name: "Lea K." },
    { callsign: "EDDF_N_APP", frequency: "120.805", facility: 5, rating: 5, latitude: null, longitude: null, name: "Markus B." },
    { callsign: "EDGG_KTG_CTR", frequency: "124.725", facility: 6, rating: 5, latitude: null, longitude: null, name: "Sarah W." },
    { callsign: "EGTT_CTR", frequency: "127.830", facility: 6, rating: 5, latitude: null, longitude: null, name: "Tom H." },
    { callsign: "EGLL_N_TWR", frequency: "118.505", facility: 4, rating: 3, latitude: null, longitude: null, name: "Oliver P." },
  ],
  atis: [{ callsign: "EDDF_ATIS", frequency: "118.025", code: "K" }],
};

export async function fetchVatsimData(): Promise<VatsimData> {
  return FEED;
}
export async function loadVatSpy(): Promise<VatSpyData> {
  return {
    airports: new Map([["EDDF", [8.5706, 50.0333]], ["EGLL", [-0.4614, 51.4775]]]),
    prefixToBoundary: new Map(),
    platzNamen: new Map([["EDDF", "Frankfurt"], ["EGLL", "London Heathrow"]]),
    firNamen: new Map([["EDGG", "Langen Radar"], ["EGTT", "London Control"]]),
    firGrenzen: [{ id: "EDGG", name: "Langen", praefixe: ["EDGG"] }, { id: "EGTT", name: "London", praefixe: ["EGTT"] }],
    ctrWort: new Map([["ED", "Radar"], ["EG", "Control"]]),
  };
}
/** Grobe Rechtecke statt der echten Umrisse, genug für die Vorschau. */
export async function loadBoundaries(): Promise<Map<string, GeoJSON.Feature<GeoJSON.Polygon>>> {
  const rechteck = (id: string, w: number, s: number, o: number, n: number): GeoJSON.Feature<GeoJSON.Polygon> => ({
    type: "Feature", properties: { id }, geometry: { type: "Polygon", coordinates: [[[w, s], [o, s], [o, n], [w, n], [w, s]]] },
  });
  return new Map([["EDGG", rechteck("EDGG", 6, 48.5, 10.5, 51.5)], ["EGTT", rechteck("EGTT", -6, 50, 2, 55.5)]]);
}
