import { fileURLToPath } from "node:url";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vite";

export default defineConfig({
	plugins: [svelte()],
	// Dev proxy so a local demo can run the control plane same-origin (no CORS):
	// point VITE_CONTROL_PLANE_URL at /control-plane and the demo server on :3100.
	server: {
		proxy: {
			"/control-plane": {
				target: "http://localhost:3100",
				rewrite: (path) => path.replace(/^\/control-plane/, ""),
			},
			// The dev server behind a same-origin demo relay.
			"/api": { target: "http://localhost:3000", ws: true },
		},
	},
	// Vitest reads this file too. tsconfig.json names the same alias for the type check.
	resolve: { alias: { $lib: fileURLToPath(new URL("./src/lib", import.meta.url)) } },
	build: {
		target: "es2022",
		// 318 small SVGs in src/assets/icons become URLs fetched on demand instead
		// of data URIs baked into the entry JS (~44 KB gzip).
		assetsInlineLimit: 0,
		rollupOptions: {
			output: {
				manualChunks(id) {
					if (!id.includes("node_modules")) return;
					if (id.includes("bits-ui") || id.includes("@melt-ui")) return "vendor-menu";
					if (id.includes("@bufbuild/protobuf")) return "vendor-proto";
					if (id.includes("/marked/") || id.includes("dompurify")) return "vendor-markdown";
					if (id.includes("svelte/") || id.includes("/svelte/")) return "svelte-runtime";
				},
			},
		},
	},
});
