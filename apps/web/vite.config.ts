import { fileURLToPath } from "node:url";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vite";

export default defineConfig({
	plugins: [svelte()],
	// Vitest reads this file too. tsconfig.json names the same alias for the type check.
	resolve: { alias: { $lib: fileURLToPath(new URL("./src/lib", import.meta.url)) } },
	// The icons live with the desktop app, outside this folder.
	server: { fs: { allow: ["../.."] } },
	build: { target: "es2022" },
});
