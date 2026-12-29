import { renderSVG } from "uqr";

import type { VaultSummary } from "./vault.ts";

/** Names come from devices, and those can be somebody else's. */
const escape = (text: string) => text.replace(/[&<>"']/g, (letter) => `&#${letter.charCodeAt(0)};`);

function html(title: string, body: string, status = 200): Response {
	const page = `<!doctype html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="referrer" content="no-referrer">
<title>${title}</title>
<style>
	:root { color-scheme: light dark; }
	body { font: 17px/1.5 system-ui, sans-serif; max-width: 34rem; margin: 3rem auto; padding: 0 1.25rem; }
	li { margin: .5rem 0; }
	ul.vaults { list-style: none; padding: 0; }
	ul.vaults li { display: flex; justify-content: space-between; gap: 1rem; padding: .75rem 0; border-top: 1px solid #8886; overflow-wrap: anywhere; }
	ul.vaults small { display: block; }
	.main { box-sizing: border-box; display: block; width: 100%; margin: 1.5rem 0; padding: .9rem; border: 0; border-radius: .6rem; background: #ff7a1a; color: #111; font: inherit; font-weight: 600; text-align: center; text-decoration: none; cursor: pointer; }
	input { box-sizing: border-box; display: block; width: 100%; margin-top: .25rem; padding: .7rem; border: 1px solid #8888; border-radius: .6rem; font: inherit; }
	code { padding: .1rem .35rem; border-radius: .3rem; background: #8883; overflow-wrap: anywhere; }
	.copy { padding: .75rem; border-radius: .6rem; background: #8883; font-family: ui-monospace, monospace; font-size: .85em; overflow-wrap: anywhere; }
	svg { display: block; width: 14rem; max-width: 100%; margin: 1.5rem auto; border-radius: .6rem; }
	.wrong { color: light-dark(#b3261e, #ffb4ab); }
	small, .small { font-size: .85em; opacity: .75; }
</style>
<h1>${title}</h1>
${body}
</html>`;
	return new Response(page, {
		status,
		headers: {
			"Content-Type": "text/html; charset=utf-8",
			"Content-Security-Policy": "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'",
			"Cache-Control": "no-store",
		},
	});
}

const COPY = `
	for (const button of document.querySelectorAll("button.copies")) {
		button.onclick = async () => {
			await navigator.clipboard.writeText(button.previousElementSibling.textContent);
			button.textContent = "Copied";
		};
	}`;

const APP = `<a href="https://syncette-site.aidangallagher.workers.dev/setup/#app">Install the app</a>`;

/** Without a password, nobody can start a vault. Devices that are connected go on as before. */
export const lockedPage = () =>
	html(
		"This server is locked",
		`<p>It has no password yet, so nobody can start a vault on it.</p>
<p>If this is your server:</p>
<ol>
	<li>Open it <a href="https://dash.cloudflare.com/?to=/:account/workers-and-pages">in Cloudflare</a>, under <b>Workers &amp; Pages</b>.</li>
	<li>Go to <b>Settings</b>, then <b>Variables and Secrets</b>.</li>
	<li>Add a secret called <code>ADMIN_PASSWORD</code>, with a password that you choose, and deploy it.</li>
	<li>Come back here, and sign in.</li>
</ol>
<p class="small">Devices that are connected already keep syncing.</p>`,
		503,
	);

export const signInPage = (problem = "", status = 200) =>
	html(
		"Your Syncette server",
		`<form method="post" action="/">
	${problem && `<p class="wrong">${problem}</p>`}
	<label>Password<input type="password" name="password" autocomplete="current-password" required autofocus></label>
	<button class="main">Sign in</button>
</form>
<p class="small">You only need this to start a new vault. To add a device to a vault that you have, run <code>syncette add-device</code> on a connected computer.</p>
<p class="small">Forgot the password? Change the secret <code>ADMIN_PASSWORD</code> in the server's settings at Cloudflare. Your devices stay connected.</p>`,
		status,
	);

export function vaultsPage(vaults: VaultSummary[]): Response {
	const rows = vaults.map(
		({ name, devices, bytes }) => `<li><span>${escape(name ?? "Unnamed vault")}<small>${escape(devices.join(", ") || "No devices")}</small></span><small>${size(bytes)}</small></li>`,
	);
	return html(
		"Vaults",
		`${rows.length > 0 ? `<ul class="vaults">${rows.join("")}</ul>` : "<p>None yet. A <b>vault</b> is one folder that stays the same on several devices.</p>"}
<form method="post" action="/new-vault"><button class="main">New vault</button></form>
<p class="small">You see the names and sizes here, but never the files. They are encrypted.</p>`,
	);
}

export const newVaultPage = (invite: string) =>
	html(
		"Invite for a new vault",
		`<p>On a computer, run this, with your own folder:</p>
<p class="copy">syncette connect ~/my-folder ${escape(invite)}</p>
<button class="main copies">Copy</button>
<p>On a phone, scan this in the Syncette app:</p>
${renderSVG(invite, { border: 3 })}
<p>Or give somebody else a vault of their own, which you cannot read. Send them this address privately:</p>
<p class="copy" id="invite">${escape(invite)}</p>
<button class="main copies">Copy</button>
<ul class="small">
	<li>The invite works once, within a day.</li>
	<li>No <code>syncette</code> yet? <a href="https://github.com/aidan-gallagher/syncette#install">Install it</a> first.</li>
</ul>
<p><a href="/">Back to the vaults</a></p>
<script>${COPY}
</script>`,
	);

/** For who opens an invite in a browser. What is in it comes after the #, which browsers never send to the server. */
export const invitePage = () =>
	html(
		"Your Syncette invite",
		`<div id="phone" hidden>
	<a class="main" id="open">Open the Syncette app</a>
	<p>Nothing happens? ${APP} first.</p>
</div>
<div id="computer">
	<p>Run this, with your own folder:</p>
	<p class="copy" id="command"></p>
	<button class="main copies">Copy</button>
	<p class="small">No <code>syncette</code> yet? <a href="https://github.com/aidan-gallagher/syncette#install">Install it</a> first.</p>
</div>
<p class="small">An invite works once. Keep it private, because it can give access to files.</p>
<script>
	// Only what an invite can have in it, because people copy this into a terminal.
	if (/^#(start|join)=[\\w.-]+$/.test(location.hash)) {
		const invite = location.origin + "/invite" + location.hash;
		document.getElementById("command").textContent = "syncette connect ~/my-folder " + invite;
		if (/Android/.test(navigator.userAgent)) {
			document.getElementById("open").href = invite.replace(/^https?/, "syncette");
			document.getElementById("phone").hidden = false;
			document.getElementById("computer").hidden = true;
		}${COPY}
	} else {
		document.getElementById("computer").textContent = "This invite is not complete. Copy the whole address again.";
	}
</script>`,
	);

function size(bytes: number): string {
	const units = ["KB", "MB", "GB", "TB"];
	let [amount, unit] = [Math.ceil(bytes / 1000), 0];
	while (amount >= 999.5 && unit < units.length - 1) [amount, unit] = [amount / 1000, unit + 1];
	return `${amount.toFixed(unit > 0 && amount < 10 ? 1 : 0)} ${units[unit]}`;
}
