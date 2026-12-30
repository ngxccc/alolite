import path from "node:path";
import { defineConfig } from "vite";
import react, { reactCompilerPreset } from "@vitejs/plugin-react";
import babel from "@rolldown/plugin-babel";
import tailwindcss from "@tailwindcss/vite";

export default defineConfig({
  plugins: [
    react(),
    babel({
      include: [/\.[jt]sx$/, /\/use-[^/]+\.ts$/],
      presets: [reactCompilerPreset()],
    }),
    tailwindcss(),
  ],
  resolve: {
    alias: {
      "@": path.resolve(import.meta.dirname, "./src"),
    },
  },
  server: {
    port: 1420,
    strictPort: true,
    host: "127.0.0.1",
  },
  build: {
    outDir: "dist",
    emptyOutDir: true,
    chunkSizeWarningLimit: 600,
    target: ["es2022", "chrome105", "safari15"],
    rolldownOptions: {
      output: {
        codeSplitting: {
          groups: [
            {
              name: "vendor-react",
              priority: 40,
              test: /[\\/]node_modules[\\/](react|react-dom|scheduler|use-sync-external-store)[\\/]/,
            },
            {
              name: "vendor-editor",
              priority: 30,
              test: /[\\/]node_modules[\\/](@tiptap|prosemirror-|linkifyjs|rope-sequence|orderedmap|w3c-keyname|crelt)[\\/]/,
            },
            {
              name: "vendor-calendar",
              priority: 30,
              test: /[\\/]node_modules[\\/](react-day-picker|date-fns|@date-fns)[\\/]/,
            },
            {
              name: "vendor-virtual",
              priority: 25,
              test: /[\\/]node_modules[\\/]@tanstack[\\/]/,
            },
            {
              name: "vendor-tauri",
              priority: 25,
              test: /[\\/]node_modules[\\/]@tauri-apps[\\/]/,
            },
            {
              name: "vendor-state",
              priority: 22,
              test: /[\\/]node_modules[\\/](zustand|immer|sonner|class-variance-authority|clsx|tailwind-merge|cn)[\\/]/,
            },
            {
              name: "vendor-icons",
              priority: 20,
              minShareCount: 2,
              test: /[\\/]node_modules[\\/]lucide-react[\\/]/,
            },
            {
              name: "vendor-base-ui",
              priority: 18,
              minShareCount: 2,
              test: /[\\/]node_modules[\\/](@base-ui|@floating-ui)[\\/]/,
            },
          ],
        },
      },
    },
  },
});
