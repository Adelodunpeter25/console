import { bindings, defineConfig, exports } from "cf/config";
import * as entrypoint from "./src/index.ts" with { type: "cf-worker" };

export default defineConfig({
	worker: {
		name: "control-plane",
		compatibilityDate: "2026-10-23",
		entrypoint,
		env: {
			TUNNEL: bindings.durableObject({ worker: "control-plane", exportName: "Tunnel" }),
			ACCOUNT: bindings.durableObject({ worker: "control-plane", exportName: "Account" }),
			DIRECTORY: bindings.durableObject({ worker: "control-plane", exportName: "Directory" }),
		},
		exports: {
			Tunnel: exports.durableObject({ storage: "sqlite" }),
			Account: exports.durableObject({ storage: "sqlite" }),
			Directory: exports.durableObject({ storage: "sqlite" }),
		},
	},
});
