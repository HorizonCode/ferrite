import { fileURLToPath, URL } from "node:url";

import tailwindcss from "@tailwindcss/vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [tailwindcss(), svelte()],
  resolve: {
    alias: {
      $lib: fileURLToPath(new URL("./src/lib", import.meta.url)),
    },
  },
  build: {
    // The Rust build embeds this directory into the `fe` binary.
    outDir: "../crates/ferrite-assets/web",
    emptyOutDir: true,
    assetsDir: "assets",
    sourcemap: false,
  },
  server: {
    proxy: {
      "/api": process.env.FERRITE_DAEMON_URL ?? "http://127.0.0.1:9615",
    },
  },
});
