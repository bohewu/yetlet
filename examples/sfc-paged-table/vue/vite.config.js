import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";

export default defineConfig({
  plugins: [vue()],
  define: { "process.env.NODE_ENV": JSON.stringify("production") },
  build: {
    lib: {
      entry: "widget.js",
      formats: ["es"],
      fileName: "widget",
      cssFileName: "widget",
    },
  },
});
