// Vorschau der VATSIM-Seite (src/dev/vatsim.html) mit IPC-Attrappe.
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const hier = dirname(fileURLToPath(import.meta.url));
const attrappe = resolve(hier, "src/dev/vatsimFakeIpc.ts");

export default defineConfig({
  plugins: [react()],
  root: resolve(hier, "src/dev"),
  resolve: {
    alias: [
      { find: /^(\.\.\/lib\/ipc|\.\/ipc|\.\.\/\.\.\/lib\/ipc)$/, replacement: attrappe },
      { find: /^(\.\.\/lib\/vatsimKarte|\.\.\/\.\.\/lib\/vatsimKarte)$/, replacement: resolve(hier, "src/dev/vatsimFakeVatsimKarte.ts") },
      { find: /^(\.\.\/lib\/vatsimKopplung|\.\.\/\.\.\/lib\/vatsimKopplung)$/, replacement: resolve(hier, "src/dev/vatsimFakeKopplung.ts") },
    ],
  },
});
