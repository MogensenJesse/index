import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// `pnpm tauri dev` loads the app from this fixed port (devUrl in tauri.conf.json); Vite leaves the terminal to Rust's
// errors and doesn't watch the Rust side.
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: { port: 1420, strictPort: true, watch: { ignored: ["**/src-tauri/**"] } },
  // One chunk on purpose: Tauri serves it from inside the app, not over a network, and dockview (half of it) and
  // react-dom are needed before the first paint, so splitting would load nothing later. Warn if it grows past this.
  build: { chunkSizeWarningLimit: 900 },
});
