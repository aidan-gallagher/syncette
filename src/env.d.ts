declare namespace Cloudflare {
	interface Env {
		/** What the owner signs in with to start vaults. Without it, the server starts none. */
		ADMIN_PASSWORD?: string;
		/** Only for servers that were set up with it: takes the place of the key the server makes for itself. Adding, changing or removing it disconnects every device. */
		SERVER_KEY?: string;
	}
}
