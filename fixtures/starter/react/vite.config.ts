import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import laravel from "laravel-vite-plugin";
import { defineConfig } from "vite";

export default defineConfig(({ isSsrBuild }) => ({
  plugins: [
    laravel({
      input: "resources/js/app.tsx",
      ssr: "resources/js/ssr.tsx",
      refresh: ["resources/views/**"],
      // The Rust server uses HTTP by default.
      detectTls: false,
    }),
    react(),
    tailwindcss(),
  ],
  // The SSR bundle is bootstrap/ssr/app.js, where the framework looks for it.
  build: isSsrBuild ? { rolldownOptions: { output: { entryFileNames: "app.js" } } } : {},
  server: {
    host: "localhost",
    // The app writes to storage/ and Cargo to target/: neither is a change to the frontend.
    watch: { ignored: ["**/storage/**", "**/target/**"] },
  },
}));
