// Gängige ICAO-Typkürzel (Doc 8643) für die Auswahl beim Verbinden. vPilot
// selbst bietet eine Liste und warnt bei unbekannten Typen, weil andere
// Piloten sonst ein falsches Modell sehen; wir tun dasselbe. Die Liste ist
// bewusst eine Auswahl der Muster, die auf VATSIM geflogen werden; ein
// fehlender Typ lässt sich trotzdem eintragen (mit Warnung).

export const ICAO_TYPEN: readonly (readonly [string, string])[] = [
  ["A19N", "Airbus A319neo"], ["A20N", "Airbus A320neo"], ["A21N", "Airbus A321neo"], ["A306", "Airbus A300-600"],
  ["A310", "Airbus A310"], ["A318", "Airbus A318"], ["A319", "Airbus A319"], ["A320", "Airbus A320"], ["A321", "Airbus A321"],
  ["A332", "Airbus A330-200"], ["A333", "Airbus A330-300"], ["A338", "Airbus A330-800"], ["A339", "Airbus A330-900"],
  ["A342", "Airbus A340-200"], ["A343", "Airbus A340-300"], ["A345", "Airbus A340-500"], ["A346", "Airbus A340-600"],
  ["A359", "Airbus A350-900"], ["A35K", "Airbus A350-1000"], ["A388", "Airbus A380-800"], ["BCS1", "Airbus A220-100"],
  ["BCS3", "Airbus A220-300"], ["A400", "Airbus A400M"], ["B712", "Boeing 717"], ["B722", "Boeing 727-200"],
  ["B732", "Boeing 737-200"], ["B733", "Boeing 737-300"], ["B734", "Boeing 737-400"], ["B735", "Boeing 737-500"],
  ["B736", "Boeing 737-600"], ["B737", "Boeing 737-700"], ["B738", "Boeing 737-800"], ["B739", "Boeing 737-900"],
  ["B37M", "Boeing 737 MAX 7"], ["B38M", "Boeing 737 MAX 8"], ["B39M", "Boeing 737 MAX 9"], ["B3XM", "Boeing 737 MAX 10"],
  ["B741", "Boeing 747-100"], ["B742", "Boeing 747-200"], ["B744", "Boeing 747-400"], ["B748", "Boeing 747-8"],
  ["B752", "Boeing 757-200"], ["B753", "Boeing 757-300"], ["B762", "Boeing 767-200"], ["B763", "Boeing 767-300"],
  ["B764", "Boeing 767-400"], ["B772", "Boeing 777-200"], ["B77L", "Boeing 777-200LR/F"], ["B773", "Boeing 777-300"],
  ["B77W", "Boeing 777-300ER"], ["B778", "Boeing 777-8"], ["B779", "Boeing 777-9"], ["B788", "Boeing 787-8"],
  ["B789", "Boeing 787-9"], ["B78X", "Boeing 787-10"], ["MD11", "McDonnell Douglas MD-11"], ["MD82", "McDonnell Douglas MD-82"],
  ["MD83", "McDonnell Douglas MD-83"], ["MD88", "McDonnell Douglas MD-88"], ["DC10", "McDonnell Douglas DC-10"],
  ["E170", "Embraer 170"], ["E175", "Embraer 175"], ["E190", "Embraer 190"], ["E195", "Embraer 195"], ["E290", "Embraer E190-E2"],
  ["E295", "Embraer E195-E2"], ["E145", "Embraer ERJ-145"], ["CRJ2", "Bombardier CRJ200"], ["CRJ7", "Bombardier CRJ700"],
  ["CRJ9", "Bombardier CRJ900"], ["CRJX", "Bombardier CRJ1000"], ["DH8D", "De Havilland Dash 8-400"], ["AT72", "ATR 72"],
  ["AT76", "ATR 72-600"], ["AT45", "ATR 42-500"], ["SF34", "Saab 340"], ["F70", "Fokker 70"], ["F100", "Fokker 100"],
  ["B461", "BAe 146-100"], ["B462", "BAe 146-200"], ["B463", "BAe 146-300"], ["RJ85", "Avro RJ85"], ["RJ1H", "Avro RJ100"],
  ["CONC", "Concorde"], ["C172", "Cessna 172"], ["C182", "Cessna 182"], ["C208", "Cessna 208 Caravan"], ["C25A", "Cessna Citation CJ2"],
  ["C25B", "Cessna Citation CJ3"], ["C25C", "Cessna Citation CJ4"], ["C56X", "Cessna Citation Excel"], ["C68A", "Cessna Citation Latitude"],
  ["C700", "Cessna Citation Longitude"], ["PC12", "Pilatus PC-12"], ["PC24", "Pilatus PC-24"], ["TBM9", "Daher TBM 900"],
  ["SR22", "Cirrus SR22"], ["SF50", "Cirrus Vision Jet"], ["DA40", "Diamond DA40"], ["DA42", "Diamond DA42"], ["DA62", "Diamond DA62"],
  ["PA28", "Piper PA-28"], ["P28A", "Piper PA-28 Archer"], ["BE58", "Beechcraft Baron 58"], ["BE36", "Beechcraft Bonanza"],
  ["B350", "Beechcraft King Air 350"], ["CL60", "Bombardier Challenger 600"], ["CL35", "Bombardier Challenger 350"],
  ["GLEX", "Bombardier Global Express"], ["GL7T", "Bombardier Global 7500"], ["GLF5", "Gulfstream G550"], ["GLF6", "Gulfstream G650"],
  ["FA7X", "Dassault Falcon 7X"], ["FA8X", "Dassault Falcon 8X"], ["H25B", "Hawker 800"], ["LJ45", "Learjet 45"],
  ["DC3", "Douglas DC-3"], ["JU52", "Junkers Ju 52"], ["C130", "Lockheed C-130"], ["C17", "Boeing C-17"], ["EC35", "Airbus H135"],
  ["EC45", "Airbus H145"], ["B06", "Bell 206"], ["R44", "Robinson R44"],
];

const BEKANNT = new Set(ICAO_TYPEN.map(([c]) => c));

/** Typ aus der Liste? (sonst warnt die Maske wie vPilot) */
export function typBekannt(code: string): boolean {
  return BEKANNT.has(code.trim().toUpperCase());
}
