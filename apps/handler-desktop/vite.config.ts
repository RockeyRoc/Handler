import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  build: {
    chunkSizeWarningLimit: 1600,
    rollupOptions: {
      output: {
        manualChunks(id) {
          if (!id.includes("node_modules")) return undefined;
          if (id.includes("elkjs")) return "vendor-elk";
          if (id.includes("@xyflow")) return "vendor-xyflow";
          if (id.includes("@xterm")) return "vendor-xterm";
          if (id.includes("katex") || id.includes("react-markdown") || id.includes("remark-") || id.includes("rehype-")) {
            return "vendor-markdown";
          }
          if (id.includes("lucide-react")) return "vendor-icons";
          if (id.includes("motion") || id.includes("framer-motion")) return "vendor-motion";
          if (id.includes("react-dom") || id.includes("/react/")) return "vendor-react";
          return undefined;
        },
      },
    },
  },
  server: {
    port: 1420,
    strictPort: true,
    watch: {
      ignored: ["**/src-tauri/**"],
    },
  },
});
