import { reactRouter } from "@react-router/dev/vite";
import tailwindcss from "@tailwindcss/vite";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [tailwindcss(), reactRouter()],
  resolve: {
    tsconfigPaths: true,
  },
  // npm run dev passes the API on to a panel running on this machine.
  server: { proxy: { "/v1": "http://127.0.0.1:8080" } },
});
