import { bindings, defineConfig, exports } from "cf/config";
import * as entrypoint from "./src/index.ts" with { type: "cf-worker" };

// `--mode preview` builds a separate Worker (own Durable Objects, own data) for testing.
export default defineConfig(({ mode }) => {
	const name = mode === "preview" ? "control-plane-preview" : "control-plane";
	return {
		worker: {
			name,
			compatibilityDate: "2026-10-23",
			entrypoint,
			env: {
				TUNNEL: bindings.durableObject({ worker: name, exportName: "Tunnel" }),
				ACCOUNT: bindings.durableObject({ worker: name, exportName: "Account" }),
				DIRECTORY: bindings.durableObject({ worker: name, exportName: "Directory" }),
			},
			exports: {
				Tunnel: exports.durableObject({ storage: "sqlite" }),
				Account: exports.durableObject({ storage: "sqlite" }),
				Directory: exports.durableObject({ storage: "sqlite" }),
			},
		},
	};
});
