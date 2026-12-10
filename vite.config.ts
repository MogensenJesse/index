import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// `pnpm tauri dev` loads the app from this fixed port (devUrl in tauri.conf.json); Vite leaves the terminal to Rust's
// errors and doesn't watch the Rust side.
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: { port: 1420, strictPort: true, watch: { ignored: ["**/src-tauri/**"] } },
});
