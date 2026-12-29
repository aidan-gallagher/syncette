import { bindings, defineConfig, exports } from "cf/config";
import * as entrypoint from "./src/index.ts" with { type: "cf-worker" };

export default defineConfig(({ mode }) => ({
	worker: {
		name: "syncette",
		compatibilityDate: "2026-11-10",
		entrypoint,
		env: {
			// Left out of real deploys: a server without these could not be deployed, not even to update it.
			ADMIN_PASSWORD: mode !== "production" && bindings.secret(),
			SERVER_KEY: mode !== "production" && bindings.secret(),
			// Counts for each address that somebody signs in from. The namespace is only a number of our own.
			SIGN_INS: bindings.rateLimit({ namespace: "7962", simple: { limit: 10, period: 60 } }),
			// The first deploy makes the bucket, because it has no name here.
			FILES: bindings.r2(),
		},
		exports: {
			Owner: exports.durableObject({ storage: "sqlite" }),
			FileVault: exports.durableObject({ storage: "sqlite" }),
		},
	},
}));
