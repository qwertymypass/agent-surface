import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  // Порт прописан в tauri.conf.json и в проверке Origin на сервере.
  server: { host: "localhost", port: 1420, strictPort: true },
  build: { target: "safari16" },
});
