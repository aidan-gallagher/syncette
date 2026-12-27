const page = (title: string, body: string, heading = title) => `<!doctype html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="referrer" content="no-referrer">
<title>${title}</title>
<style>
	:root { color-scheme: light dark; }
	body { font: 17px/1.5 system-ui, sans-serif; max-width: 34rem; margin: 3rem auto; padding: 0 1.25rem; }
	li { margin: .5rem 0; }
	a.button { display: block; margin: 1.5rem 0; padding: .9rem; border-radius: .6rem; background: #0e3a53; color: #fff; text-align: center; text-decoration: none; font-weight: 600; }
	code { padding: .1rem .35rem; border-radius: .3rem; background: #8883; overflow-wrap: anywhere; }
	button { font: inherit; font-size: .85em; padding: .1rem .6rem; }
	small, .small { font-size: .85em; opacity: .75; }
</style>
<h1>${heading}</h1>
${body}
</html>`;

const COPY = `
	for (const button of document.querySelectorAll("button")) {
		button.onclick = async () => {
			await navigator.clipboard.writeText(button.previousElementSibling.textContent);
			button.textContent = "Copied";
		};
	}`;

const GET_NOTETIDE = `<li>If this computer doesn't have the <code>notetide</code> command yet, <a href="https://github.com/aidan-gallagher/notetide#install">install it</a>.</li>`;

const ready = (hasKey: boolean) =>
	page(
		"Your Notetide server is ready",
		`<p>To connect your first computer:</p>
<ol>
	${GET_NOTETIDE}
	<li>Run this, with your own notes folder:<br><code id="command"></code> <button>Copy</button>${hasKey ? "<br>It asks for the key you gave this server." : ""}</li>
</ol>
<p class="small">To add another device after that, run <code>notetide add-device</code> on the first one.</p>
<script>
	document.getElementById("command").textContent = "notetide connect ~/notes " + location.origin;${COPY}
</script>`,
	);

/** What a QR code opens. The code, and the secret that unlocks the vault's key, are in the part of the address after #, which browsers never send to the server. */
const PAIR = page(
	// What apps show as a preview of the link.
	"Notetide: add a device",
	`<p>The notes from <b id="from">another device</b> will show up here, and stay in sync.</p>
<div id="phone" hidden>
	<a class="button" id="open">Open the Notetide app</a>
	<p>Nothing happens? <a href="https://notetide-site.aidangallagher.workers.dev/setup/#app">Install the app</a> first.</p>
</div>
<ol id="computer">
	${GET_NOTETIDE}
	<li>Run this, with the folder you want your notes in:<br><code id="command"></code> <button>Copy</button></li>
</ol>
<ul class="small">
	<li>This link works once, within 10 minutes</li>
	<li>Keep it private, as it gives access to your notes</li>
</ul>
<script>
	const given = new URLSearchParams(location.hash.slice(1));
	if (given.get("from")) document.getElementById("from").textContent = given.get("from");
	if (given.get("vault") && given.get("code") && given.get("secret")) {
		// Without the names, which could hold characters that a terminal takes for something else.
		const link = location.origin + "/pair#" + new URLSearchParams({ vault: given.get("vault"), code: given.get("code"), secret: given.get("secret") });
		if (/Android/.test(navigator.userAgent)) {
			document.getElementById("open").href = link.replace(/^https?/, "notetide");
			document.getElementById("phone").hidden = false;
			document.getElementById("computer").hidden = true;
		}
		document.getElementById("command").textContent = "notetide connect ~/notes '" + link + "'";${COPY}
	} else {
		document.getElementById("computer").replaceWith("This link is not complete. Scan the QR code again, or copy the whole link.");
	}
</script>`,
	"Sync your notes on this device",
);

function html(body: string): Response {
	return new Response(body, {
		headers: {
			"Content-Type": "text/html; charset=utf-8",
			"Content-Security-Policy": "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; base-uri 'none'; frame-ancestors 'none'",
			"Cache-Control": "no-store",
		},
	});
}

export const homePage = (hasKey: boolean) => html(ready(hasKey));
export const pairPage = () => html(PAIR);
