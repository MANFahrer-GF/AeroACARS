// Baut das MSFS-2024-Paket "aeroacars-efb" ohne MSFS-SDK: es enthaelt nur
// kopierte Dateien, dafuer reichen manifest.json + layout.json.
// Aufruf: node msfs-efb/paket-bauen.mjs  → msfs-efb/paket/aeroacars-efb/
// Prueft vorher, was im Sim sonst still kaputtgeht (Port, ASCII, Syntax).
import { readFileSync, writeFileSync, mkdirSync, rmSync, cpSync, statSync, readdirSync } from "node:fs";
import { join, dirname, relative, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { execFileSync } from "node:child_process";

const hier = dirname(fileURLToPath(import.meta.url));
const quelle = join(hier, "paket-quelle");
const ziel = join(hier, "paket", "aeroacars-efb");
const appJs = join(quelle, "html_ui/efb_ui/efb_apps/AeroACARSEfbApp/AeroACARSEfbApp.js");
const fehler = [];

// 1) Port passt zum Client
const rust = readFileSync(join(hier, "../client/src-tauri/src/remote/sim_tablet.rs"), "utf8");
const rustPort = rust.match(/pub const SIM_TABLET_PORT: u16 = (\d+);/)?.[1];
const js = readFileSync(appJs, "utf8");
const jsPort = js.match(/var BASIS = "http:\/\/127\.0\.0\.1:(\d+)";/)?.[1];
if (!rustPort || rustPort !== jsPort) fehler.push(`Port: Client ${rustPort}, Tablet-App ${jsPort}`);

// 2) Nur ASCII in JS/CSS (fehlende Zeichen erscheinen im Sim als Kaestchen)
function dateien(d) {
  return readdirSync(d, { withFileTypes: true }).flatMap((e) =>
    e.isDirectory() ? dateien(join(d, e.name)) : [join(d, e.name)],
  );
}
for (const f of dateien(quelle)) {
  if (!/\.(js|css|html)$/.test(f)) continue;
  const t = readFileSync(f, "utf8");
  const i = t.search(/[^\x09\x0a\x0d\x20-\x7e]/);
  if (i >= 0) fehler.push(`Nicht-ASCII in ${relative(quelle, f)} bei Zeichen ${i}`);
}

// 3) Syntax
try { execFileSync(process.execPath, ["--check", appJs]); }
catch (e) { fehler.push(`Syntax: ${e.stderr}`); }

if (fehler.length) {
  console.error("Paket NICHT gebaut:\n- " + fehler.join("\n- "));
  process.exit(1);
}

// 4) Zusammenstellen + layout.json (Zeit als Windows-FILETIME)
rmSync(ziel, { recursive: true, force: true });
mkdirSync(ziel, { recursive: true });
cpSync(quelle, ziel, { recursive: true });

// 4a) Version des Clients übernehmen: Das Paket entsteht mit jedem Release
// neu und gehört zu genau dieser Client-Schnittstelle (/sim/*). So zeigt der
// Content Manager, zu welchem AeroACARS es passt.
const version = JSON.parse(readFileSync(join(hier, "../client/src-tauri/tauri.conf.json"), "utf8")).version;
if (!/^\d+\.\d+\.\d+$/.test(version || "")) {
  console.error(`Paket NICHT gebaut: Client-Version unlesbar (${version})`);
  process.exit(1);
}
const zielJs = join(ziel, relative(quelle, appJs));
const altJs = readFileSync(zielJs, "utf8");
const neuJs = altJs.replace(/var VERSION = "[^"]*";/, `var VERSION = "${version}";`);
if (neuJs === altJs && !altJs.includes(`var VERSION = "${version}";`)) {
  console.error("Paket NICHT gebaut: VERSION in der Tablet-App nicht gefunden");
  process.exit(1);
}
writeFileSync(zielJs, neuJs);
const FILETIME_1970 = 116444736000000000n;
const inhalt = dateien(ziel)
  .map((f) => relative(ziel, f).split(sep).join("/"))
  .filter((p) => p !== "layout.json" && p !== "manifest.json")
  .sort()
  .map((p) => {
    const st = statSync(join(ziel, p));
    return { path: p, size: st.size, date: Number(FILETIME_1970 + BigInt(Math.floor(st.mtimeMs)) * 10000n) };
  });
writeFileSync(join(ziel, "layout.json"), JSON.stringify({ content: inhalt }, null, 2));
const gesamt = inhalt.reduce((s, e) => s + e.size, 0);
const man = JSON.parse(readFileSync(join(ziel, "manifest.json"), "utf8"));
man.total_package_size = String(gesamt).padStart(20, "0");
man.package_version = version;
writeFileSync(join(ziel, "manifest.json"), JSON.stringify(man, null, 2));
console.log(`Gebaut: ${ziel} (${inhalt.length} Dateien, ${gesamt} Bytes, Version ${version})`);
