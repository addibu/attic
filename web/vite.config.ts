import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// During development, the interface talks to the Rust server started next to it.
export default defineConfig({ plugins: [react()], server: { proxy: { "/api": "http://127.0.0.1:8420", "/extensions": "http://127.0.0.1:8420" } } });
