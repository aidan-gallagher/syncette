import { defineConfig } from "astro/config";

export default defineConfig({
	// The code on the setup page that opens the site on a phone needs the full address.
	site: "https://notetide-site.aidangallagher.workers.dev",
	devToolbar: { enabled: false },
});
