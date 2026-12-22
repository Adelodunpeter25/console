import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";
import { api } from "./server.js";

// The relay decides which Host header arrives.
const server = { port: 5199, strictPort: true, allowedHosts: true };

export default defineConfig({
	plugins: [react(), api()],
	// Relative asset paths stay under the forwarded URL's /<name>/p-<tag>/ prefix.
	base: "./",
	server,
	preview: server,
});
