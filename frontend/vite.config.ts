import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [svelte()],
  // Vitest needs Svelte's browser build rather than its server build.
  resolve: process.env.VITEST ? { conditions: ["browser"] } : {},
  // The content security policy blocks data: URLs, so never inline assets.
  build: { assetsInlineLimit: 0 },
  server: { proxy: { "/api": "http://127.0.0.1:8967" } },
  test: { environment: "happy-dom", include: ["tests/**/*.test.ts"] },
});
