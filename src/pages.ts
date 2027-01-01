import textFont from "@fontsource-variable/atkinson-hyperlegible-next/files/atkinson-hyperlegible-next-latin-wght-normal.woff2?inline";
import titleFont from "@fontsource-variable/familjen-grotesk/files/familjen-grotesk-latin-wght-normal.woff2?inline";
import { renderSVG } from "uqr";

import type { Kind } from "./protocol.ts";
import type { DeviceSummary, VaultSummary } from "./vault.ts";

/** Devices choose their own names, and those can have any character. */
const escape = (text: string) => text.replace(/[&<>"']/g, (letter) => `&#${letter.charCodeAt(0)};`);

/** The logo, an S made of two matching pieces. site/public/logo.svg is the same drawing. */
const LOGO = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="36" height="36" aria-hidden="true"><rect width="64" height="64" rx="14" fill="#111"/><g transform="translate(6.4 6.4) scale(.8)" fill="none" stroke-width="10"><path stroke="#ff7a1a" d="M45 17.5C42.5 11.5 37.5 9 32 9C24.5 9 19 13.5 19 20C19 27.24 24.73 29.57 30.27 31.42"/><path stroke="#ffb566" d="M33.73 32.58C39.27 34.43 45 36.76 45 44C45 50.5 39.5 55 32 55C26.5 55 21.5 52.5 19 46.5"/><circle cx="45" cy="17.5" r="5" fill="#ff7a1a" stroke="none"/><circle cx="19" cy="46.5" r="5" fill="#ffb566" stroke="none"/></g></svg>`;

/** A device is drawn in 104 by 64, and stands on the bottom. */
const shape = (drawing: string) => `<svg viewBox="0 0 104 64" fill="#1e1e1e" stroke="#6b6058" stroke-width="2" aria-hidden="true">${drawing}</svg>`;
const unit = (y: number) => `<rect x="18" y="${y}" width="68" height="17" rx="4" fill="#26211d"/><g stroke="none"><circle cx="28" cy="${y + 8.5}" r="2.5" fill="#58d68d"/><circle cx="37" cy="${y + 8.5}" r="2.5" fill="#ff7a1a"/></g>`;
const SHAPES: Record<Kind, string> = {
	phone: shape(`<rect x="35" y="1" width="34" height="62" rx="8"/><path d="M47 7h10" stroke-linecap="round"/>`),
	laptop: shape(`<rect x="11" y="5" width="82" height="52" rx="6"/><path d="M1 57h102l-5 6H6z" fill="#6b6058" stroke="none"/>`),
	desktop: shape(`<rect x="12" y="1" width="80" height="49" rx="5"/><path d="M52 50v11M36 62h32" stroke-width="4" stroke-linecap="round"/>`),
	server: shape([4, 25, 46].map(unit).join("")),
};

/** On the website too, orange with a lock is what an encrypted file looks like. */
const LOCK = `<svg class="lock" viewBox="0 0 16 16" aria-hidden="true"><path d="M5 7.500V5a3 3 0 0 1 6 0v2.500" fill="none" stroke="currentColor" stroke-width="1.800"/><rect x="3" y="7" width="10" height="7" rx="1.500" fill="currentColor"/></svg>`;

/** The colours and type of the website, in site/src/styles/site.css. The fonts are part of the page, so that nothing jumps while it loads. */
const STYLE = `
	@font-face { font-family: Title; src: url(${titleFont}) format("woff2"); font-weight: 400 700; }
	@font-face { font-family: Text; src: url(${textFont}) format("woff2"); font-weight: 200 800; }
	:root {
		color-scheme: dark;
		--page: #0a0908; --panel: #171513; --line: #322d29; --ink: #f6f3f0; --quiet: #aca49d;
		--orange: #ff7a1a; --amber: #ffb566; --link: #ffa766; --warning: #f39bcb;
		--title: Title, system-ui, sans-serif; --code: ui-monospace, monospace;
	}
	*, ::before, ::after { box-sizing: border-box; }
	html { -webkit-text-size-adjust: 100%; }
	body { min-height: 100vh; margin: 0; overflow-x: clip; background: radial-gradient(min(44rem, 90vw) 26rem at 50% 9rem, #ff7a1a26, transparent) no-repeat var(--page); color: var(--ink); font: 1.0625rem/1.6 Text, system-ui, sans-serif; }
	header, main { width: min(100% - 2.5rem, 56rem); margin-inline: auto; }
	header { padding-block: 1.1rem; }
	.name { display: inline-flex; align-items: center; gap: .6rem; color: inherit; font: 700 1.4rem/1 var(--title); letter-spacing: -.02em; text-decoration: none; }
	main { padding-block: clamp(2.5rem, 9vh, 5.5rem) 5rem; }
	h1, h2 { margin: 0; font-family: var(--title); font-weight: 700; text-wrap: balance; }
	h1 { font-size: clamp(2.7rem, 8vw, 4.6rem); letter-spacing: -.045em; line-height: 1; }
	h2 { font-size: 1.35rem; letter-spacing: -.02em; line-height: 1.25; overflow-wrap: anywhere; }
	p { margin: .75rem 0; text-wrap: pretty; }
	a { color: var(--link); text-underline-offset: .18em; }
	:focus-visible { outline: 3px solid var(--orange); outline-offset: 3px; border-radius: 4px; }
	svg { display: block; }
	[hidden] { display: none !important; }
	code { padding: .1em .35em; border-radius: 4px; background: var(--panel); font: .9em var(--code); overflow-wrap: anywhere; }
	.lead { color: var(--quiet); font-size: 1.2rem; line-height: 1.45; }
	.small { color: var(--quiet); font-size: .95rem; }
	.wrong { color: var(--warning); font-weight: 600; }

	.main { display: inline-block; padding: .75rem 1.4rem; border: 0; border-radius: 12px; background: var(--orange); color: #111; font: inherit; font-weight: 650; text-align: center; text-decoration: none; cursor: pointer; transition: filter .15s; }
	.main:hover { filter: brightness(1.1); }
	.main:focus-visible, input:focus-visible { border-radius: 12px; }
	.panel { padding: 1.5rem; border: 1px solid var(--line); border-radius: 1.25rem; background: var(--panel); }
	.panel > :first-child { margin-top: 0; }
	.panel > :last-child { margin-bottom: 0; }

	/* One thing to do, in the middle. */
	.single { max-width: 34rem; margin-inline: auto; text-align: center; }
	.single .panel { margin-block: 2.25rem; text-align: left; }
	.single > form:not(.panel) { margin-top: 2.25rem; }
	.single .main { display: block; width: 100%; }
	label { font-weight: 600; }
	input { display: block; width: 100%; margin: .4rem 0 1rem; padding: .75rem .9rem; border: 1px solid var(--line); border-radius: 12px; background: var(--page); color: inherit; font: inherit; }
	input:focus { outline: none; border-color: var(--orange); box-shadow: 0 0 0 3px #ff7a1a40; }

	.top { display: flex; flex-wrap: wrap; align-items: end; justify-content: space-between; gap: 1.5rem; }
	.vaults { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 24rem), 1fr)); gap: 1rem; margin: 2.5rem 0 0; padding: 0; list-style: none; }
	.vault { position: relative; background: radial-gradient(closest-side, #ff7a1a4d, transparent) 50% -6rem / 100% 17rem no-repeat var(--panel); }
	/* The menu can reach over the next vault. */
	.vault:has([open]) { z-index: 1; }
	/* With more devices, the picture needs the whole width. */
	.wide { grid-column: 1 / -1; }
	.sealed { display: flex; align-items: center; gap: .7rem; width: min(100% - 5.5rem, 17rem); margin: 0 auto; padding: .6rem 1rem; border-radius: 14px; background: var(--orange); color: #111; box-shadow: 0 0 2rem #ff7a1a59; }
	.sealed svg { flex: none; width: 1.25rem; }
	.sealed h2 { flex: 1; min-width: 0; }
	.size { font-weight: 650; line-height: 1.2; text-align: right; white-space: nowrap; }
	.size small { display: block; font-size: .78rem; font-weight: 400; }
	.picture { overflow-x: auto; }
	.fits { min-width: calc(var(--count) * 6rem); max-width: calc(var(--count) * 15rem); margin: 0 auto; }
	.lines { width: 100%; height: 4rem; }
	.lines path { fill: none; stroke: #c9621c; stroke-width: 2.5; stroke-linecap: round; stroke-dasharray: 1 8; vector-effect: non-scaling-stroke; }
	.lines .online { stroke: var(--orange); stroke-dasharray: none; }
	.devices { display: grid; grid-template-columns: repeat(var(--count), minmax(0, 1fr)); margin: 0; padding: 0; list-style: none; text-align: center; }
	.devices li { padding: 0 .3rem; }
	.devices svg { height: 4rem; margin: 0 auto .5rem; }
	.devices b { display: block; font-weight: 650; line-height: 1.3; overflow-wrap: anywhere; }
	.status { display: block; margin-top: .15rem; color: var(--quiet); font-size: .9rem; line-height: 1.35; }
	.good { color: #8eeab3; }
	.busy { color: var(--amber); }
	.stuck { color: var(--warning); }
	.more { position: absolute; top: .8rem; right: .8rem; }
	.more summary { display: grid; place-items: center; width: 2.25rem; height: 2.25rem; border-radius: 8px; color: var(--quiet); font: 700 1.3rem/1 var(--title); list-style: none; cursor: pointer; }
	.more summary::-webkit-details-marker { display: none; }
	.more summary:hover, .more[open] summary { background: #ffffff14; color: var(--ink); }
	.more form { position: absolute; top: 2.6rem; right: 0; width: max-content; min-width: 12rem; max-width: 17rem; padding: .4rem; border: 1px solid #4a433d; border-radius: 12px; background: #221f1c; box-shadow: 0 1rem 2.5rem #000c; }
	.more button { display: block; width: 100%; padding: .5rem .8rem; border: 0; border-radius: 8px; background: none; color: inherit; font: inherit; font-size: .98rem; text-align: left; overflow-wrap: anywhere; cursor: pointer; }
	.more button:hover { background: #ffffff14; }
	.more hr { margin: .35rem .4rem; border: 0; border-top: 1px solid var(--line); }
	.more .delete { color: var(--warning); }

	.ways { display: grid; gap: 1rem; margin: 2.5rem 0 1.5rem; }
	.ways > * { min-width: 0; }
	.scan svg { width: 16rem; max-width: 100%; margin: 1.25rem auto; border-radius: 1rem; }
	@media (min-width: 48rem) { .ways { grid-template-columns: 1fr 1fr; align-items: start; } }
	/* A phone cannot scan its own screen. */
	@media (pointer: coarse) { .scan { display: none; } }
	@media not (pointer: coarse) { .tap { display: none; } }
	/* An invite is long and says nothing to people, so only its start is shown. Copying takes all of it. */
	.copies { display: flex; align-items: center; gap: .6rem; margin: 1rem 0; padding: .5rem .5rem .5rem 1rem; border: 1px solid var(--line); border-radius: 12px; background: var(--page); }
	.copies code { flex: 1; min-width: 0; padding: 0; overflow: hidden; background: none; line-height: 1.5; display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; }
	.copies button { flex: none; min-width: 5.6rem; padding: .5rem .9rem; border: 0; border-radius: 8px; background: var(--orange); color: #111; font: inherit; font-weight: 650; cursor: pointer; }
	.copies button:hover { filter: brightness(1.1); }

	ol { display: grid; gap: 1.1rem; margin: 1.25rem 0 0; padding: 0; list-style: none; counter-reset: step; }
	ol li { display: grid; grid-template-columns: 1.6rem 1fr; gap: .5rem; counter-increment: step; }
	ol li::before { content: counter(step); color: var(--orange); font: 700 1.5rem/1.1 var(--title); }
`;

function html(title: string, body: string, status = 200): Response {
	const page = `<!doctype html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="referrer" content="no-referrer">
<meta name="theme-color" content="#0a0908">
<title>${title} · Syncette</title>
<link rel="icon" href="data:image/svg+xml,${encodeURIComponent(LOGO)}">
<style>${STYLE}</style>
<header><a class="name" href="/">${LOGO}Syncette</a></header>
<main>
${body}
</main>
</html>`;
	return new Response(page, {
		status,
		headers: {
			"Content-Type": "text/html; charset=utf-8",
			"Content-Security-Policy": "default-src 'none'; style-src 'unsafe-inline'; font-src data:; img-src data:; script-src 'unsafe-inline'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'",
			"Cache-Control": "no-store",
		},
	});
}

/** Something to copy, with its button. */
const copies = (text: string, id = "") => `<div class="copies"><code${id && ` id="${id}"`}>${text}</code><button type="button">Copy</button></div>`;

const COPY = `
	for (const button of document.querySelectorAll(".copies button")) {
		button.onclick = async () => {
			await navigator.clipboard.writeText(button.previousElementSibling.textContent);
			button.textContent = "Copied";
			setTimeout(() => (button.textContent = "Copy"), 2000);
		};
	}`;

/** The website says how to install it. */
const install = (page: "linux" | "android") => `<a href="https://syncette-site.aidangallagher.workers.dev/docs/${page}/">Install it</a>`;

const COMMAND = `<p class="small">No <code>syncette</code> yet? ${install("linux")} first.</p>`;

/** Only the app knows addresses that start with syncette. */
const inApp = (invite: string) => invite.replace(/^https?/, "syncette");

/** Without a password, nobody can start a vault. Devices that are connected go on as before. */
export const lockedPage = () =>
	html(
		"This server is locked",
		`<div class="single">
<h1>This server is locked</h1>
<p class="lead">It has no password yet, so nobody can start a vault on it.</p>
<div class="panel">
	<h2>Is this your server?</h2>
	<ol>
		<li><span>Open it <a href="https://dash.cloudflare.com/?to=/:account/workers-and-pages">in Cloudflare</a>, under <b>Workers &amp; Pages</b>.</span></li>
		<li><span>Go to <b>Settings</b>, then <b>Variables and Secrets</b>.</span></li>
		<li><span>Add a variable of the type <b>Secret</b>, called <code>ADMIN_PASSWORD</code>, with a password that you choose. Then deploy it.</span></li>
		<li><span>Come back here, and sign in.</span></li>
	</ol>
</div>
<p class="small">Devices that are connected already keep syncing.</p>
</div>`,
		503,
	);

export const signInPage = (problem = "", status = 200) =>
	html(
		"Sign in",
		`<div class="single">
<h1>Your Syncette server</h1>
<form class="panel" method="post" action="/">
	${problem && `<p class="wrong" role="alert">${problem}</p>`}
	<label>Password<input type="password" name="password" autocomplete="current-password" required autofocus></label>
	<button class="main">Sign in</button>
</form>
<p class="small">You only need this to start a new vault. To add a device to a vault that you have, press <b>Add a device</b> in the app on a connected phone, or run <code>syncette invite</code> on a connected computer.</p>
<p class="small">Forgot the password? Change the secret <code>ADMIN_PASSWORD</code> in the server's settings at Cloudflare. Your devices stay connected.</p>
</div>`,
		status,
	);

export function vaultsPage(vaults: VaultSummary[]): Response {
	const button = `<form method="post" action="/new-vault"><button class="main">New vault</button></form>`;
	if (vaults.length === 0) {
		return html(
			"Vaults",
			`<div class="single">
<h1>Start your first vault</h1>
<p class="lead">A vault is one folder that stays the same on several devices.</p>
${button}
</div>`,
		);
	}
	return html("Vaults", `<div class="top"><h1>Vaults</h1>${button}</div>
<ul class="vaults">${vaults.map(vaultCard).join("")}</ul>
<script>
	for (const button of document.querySelectorAll("[data-ask]")) button.onclick = () => confirm(button.dataset.ask);
	const close = (except) => document.querySelectorAll(".more[open]").forEach((menu) => menu.contains(except) || (menu.open = false));
	document.onclick = (event) => close(event.target);
	document.onkeydown = (event) => event.key === "Escape" && close(null);
</script>`);
}

/** The vault with a line to each of its devices, as on the website's first page. */
function vaultCard({ id, name, devices, bytes }: VaultSummary): string {
	const shown = escape(name ?? "Unnamed vault");
	const line = ({ online }: DeviceSummary, n: number) => {
		const x = ((n + 0.5) / devices.length) * 100;
		const start = 50 + (x - 50) / 4;
		return `<path${online ? ` class="online"` : ""} d="M${start} 0C${start} 30 ${x} 30 ${x} 58"/>`;
	};
	const picture = `<div class="picture"><div class="fits" style="--count: ${devices.length}">
		<svg class="lines" viewBox="0 0 100 60" preserveAspectRatio="none" aria-hidden="true">${devices.map(line).join("")}</svg>
		<ul class="devices">${devices.map((device) => `<li>${SHAPES[device.kind ?? "server"]}<b>${escape(device.name)}</b>${status(device)}</li>`).join("")}</ul>
	</div></div>`;
	// Only devices have the vault's key.
	const last = devices.length === 1 ? " It is the last device, so nobody can open this vault any more." : "";
	const remove = (device: DeviceSummary) => `<button name="remove" value="${device.id}" data-ask="Disconnect ${escape(device.name)}?${last}">Disconnect ${escape(device.name)}</button>`;
	return `<li class="panel vault${devices.length > 3 ? " wide" : ""}">
	<div class="sealed">${LOCK}<h2>${shown}</h2><span class="size"><small>Vault size</small>${size(bytes)}</span></div>
	${devices.length > 0 ? picture : `<p class="small">No devices</p>`}
	<details class="more"><summary aria-label="Change ${shown}">⋯</summary><form method="post" action="/vault/${id}">
		${devices.map(remove).join("")}${devices.length > 0 ? "<hr>" : ""}
		<button class="delete" name="delete" data-ask="Delete ${shown}? This cannot be undone.">Delete vault</button>
	</form></details>
</li>`;
}

export const newVaultPage = (invite: string) =>
	html(
		"Invite for a new vault",
		`<h1>New vault</h1>
<p class="lead">Connect its first device, a phone or a computer. This invite works once, within a day.</p>
<div class="ways">
	<section class="panel">
		<h2>On a phone</h2>
		<div class="scan">
			<p>Scan this with your phone:</p>
			${renderSVG(invite, { border: 3 })}
			<p class="small">Is this page on your phone? <a href="${escape(inApp(invite))}">Open the Syncette app</a>.</p>
		</div>
		<div class="tap">
			<p><a class="main" href="${escape(inApp(invite))}">Open the Syncette app</a></p>
			<p class="small">Nothing happens? ${install("android")} first.</p>
		</div>
	</section>
	<section class="panel">
		<h2>On a computer</h2>
		<p>Run this, with your own folder:</p>
		${copies(`syncette connect ~/my-folder ${escape(invite)}`)}
		${COMMAND}
	</section>
</div>
<p><a href="/">Back to the vaults</a></p>
<script>${COPY}
</script>`,
	);

/**
 * For who opens an invite in a browser, such as with a phone's camera. What is in it comes after the #, which browsers never send to the server.
 * Shows both ways, because browsers on a phone can pretend to be on a computer.
 */
export const invitePage = () =>
	html(
		"Your invite",
		`<div class="single">
<h1>Your Syncette invite</h1>
<p class="lead" id="wrong" hidden>This invite is not complete. Scan it, or copy all of it again.</p>
<div id="ways">
	<div class="panel">
		<h2>On this phone</h2>
		<p><a class="main" id="open">Open the Syncette app</a></p>
		<p class="small">Nothing happens? ${install("android")} first.</p>
	</div>
	<div class="panel">
		<h2>On a computer</h2>
		<p>Run this, with your own folder:</p>
		${copies("", "command")}
		${COMMAND}
	</div>
	<p class="small">An invite works once. Keep it private, because it can give access to your files.</p>
</div>
</div>
<script>
	// Only what an invite can have in it, because people copy this into a terminal.
	if (/^#(start|join)=[\\w.-]+$/.test(location.hash)) {
		const invite = location.origin + "/invite" + location.hash;
		document.getElementById("command").textContent = "syncette connect ~/my-folder " + invite;
		document.getElementById("open").href = invite.replace(/^https?/, "syncette");
	} else {
		document.getElementById("wrong").hidden = false;
		document.getElementById("ways").hidden = true;
	}${COPY}
</script>`,
	);

function status({ online, complete, stuck, synced, seen }: DeviceSummary): string {
	const show = (kind: string, text: string) => `<span class="status ${kind}">${text}</span>`;
	if (stuck) return show("stuck", "Some files can’t sync");
	// Out of reach, it can have edits that nobody knows of yet.
	if (!online) return show("", synced ? `Last synced ${ago(synced)}` : seen ? `Last seen ${ago(seen)}` : "Not synced yet");
	if (complete === null) return show("good", "Online");
	return complete ? show("good", "Fully synced") : show("busy", "Syncing");
}

function ago(time: number): string {
	const minutes = Math.floor((Date.now() - time) / 60_000);
	if (minutes < 1) return "just now";
	if (minutes < 60) return `${minutes} min ago`;
	return minutes < 48 * 60 ? `${Math.floor(minutes / 60)} h ago` : `${Math.floor(minutes / (24 * 60))} days ago`;
}

function size(bytes: number): string {
	const units = ["KB", "MB", "GB", "TB"];
	let [amount, unit] = [Math.ceil(bytes / 1000), 0];
	while (amount >= 999.5 && unit < units.length - 1) [amount, unit] = [amount / 1000, unit + 1];
	return `${amount.toFixed(unit > 0 && amount < 10 ? 1 : 0)} ${units[unit]}`;
}
