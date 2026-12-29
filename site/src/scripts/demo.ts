/**
 * Three devices that share a file through a server. They follow Syncette's own rules: whole files travel, a file
 * waits on the server for a device that is offline, and the devices do the merging. Only the network is pretend.
 */
import { compare, merge } from "./merge";

const TYPING_PAUSE_MS = 800;
const SEAL_MS = 450;
const TRAVEL_MS = 950;
const NAME = "London trip.md";
const LETTERS = "ABCDEFGHJKLMNPQRSTUVWXYZabcdefghkmnpqrstuvwxyz23456789-_";

const START = "Friday\n09:12 Train to King’s Cross · K7M2QX\n11:30 Check in, The Alma · 48213\n\nSunday\n16:05 Train home · K7M2QX";
type Name = "laptop" | "phone" | "agent";
const PLAN = { after: "The Alma · 48213", text: "\n14:00 Meet John at his flat" };
const QUESTION = "Book an Italian near John’s for 7";
const DINNER = { after: "Meet John at his flat", text: "\n19:00 Dinner, Trattoria Rosa · TR552" };
const add = (note: string, { after, text }: typeof PLAN) => note.replace(after, after + text);
/** The note at each version of the story. The server starts with version 1. */
const NOTES = ["", START, add(START, PLAN), add(add(START, PLAN), DINNER)];
type Line = [from: "you" | "read" | "edited" | "reply", text: string, status: string];
const IDLE = "Online";
const CHAT: Line[] = [
	["you", QUESTION, "Thinking…"],
	["read", "Projects/London trip.md", "Reading files…"],
	["read", "Resources/People/John.md", "Reading files…"],
	["edited", "Projects/London trip.md", "Updating trip…"],
	["reply", "Booked Trattoria Rosa in Clapham for 19:00.", "Dinner booked"],
];
const OWNERS = { laptop: "Your laptop", phone: "Your phone", agent: "Your AI agent’s VM" };

const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
type IsOver = () => boolean;
/** A step of the story: what it leaves behind, and how it gets there from the step before. */
type Step = {
	says: string;
	version: number;
	/** The device that has the next version already, but has not sent it. */
	ahead?: Name;
	/** How many lines of the chat are there. */
	lines: number;
	/** How long the story waits here when it plays by itself. */
	rest?: number;
	play?: (isOver: IsOver) => Promise<void>;
};
const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, calm ? 0 : ms));
const scrambled = () => Array.from({ length: NAME.length }, () => LETTERS[Math.floor(Math.random() * LETTERS.length)]).join("");

/** Adds a line to a chat. What the agent does with files goes on a card. */
function append(chat: HTMLElement, [from, text]: Line) {
	const line = document.createElement("p");
	line.className = from;
	if (from === "you" || from === "reply") {
		line.textContent = text;
		return chat.append(line);
	}
	const folder = document.createElement("span");
	folder.className = "folder";
	folder.textContent = text.slice(0, text.lastIndexOf("/") + 1);
	line.append(folder, text.slice(folder.textContent.length));
	let card = chat.querySelector(".card");
	if (!card) {
		card = document.createElement("div");
		card.className = "card";
		chat.append(card);
	}
	card.append(line);
}

class Device {
	/** The agent has no text box. It shows a chat instead. */
	readonly input: HTMLTextAreaElement | null;
	private readonly ink: HTMLElement | null;
	private readonly chat: HTMLElement | null;
	readonly composer: HTMLElement | null;
	private readonly status: HTMLElement | null;
	private value = "";
	/** The version that this device and the server last agreed on. A merge starts from its text. */
	base = "";
	version = 0;
	isTyping = false;
	isBusy = false;
	pause = 0;

	constructor(readonly name: Name, readonly element: HTMLElement, readonly route: SVGPathElement) {
		this.input = element.querySelector("textarea");
		this.ink = element.querySelector<HTMLElement>(".ink");
		this.chat = element.querySelector<HTMLElement>(".chat");
		this.composer = element.querySelector<HTMLElement>(".composer");
		this.status = element.querySelector<HTMLElement>(".status");
		if (this.chat) {
			const room = this.chat.cloneNode() as HTMLElement;
			room.classList.add("room");
			room.ariaHidden = "true";
			for (const line of CHAT) append(room, line);
			this.chat.after(room);
		}
		this.input?.addEventListener("scroll", () => (this.ink!.scrollTop = this.input!.scrollTop));
	}

	get text() { return this.input?.value ?? this.value; }
	set text(text: string) {
		if (this.input) this.input.value = text;
		else this.value = text;
	}
	get hasEdits() { return this.text !== this.base; }

	reset(text: string, version: number) {
		clearTimeout(this.pause);
		this.text = this.base = text;
		this.version = version;
		this.isTyping = this.isBusy = false;
		this.chat?.replaceChildren();
		this.idle();
		if (this.status) this.status.textContent = IDLE;
		this.draw();
	}

	message(line: Line) {
		append(this.chat!, line);
		this.status!.textContent = line[2];
	}

	/** Drops what the agent was in the middle of. */
	idle() {
		if (this.composer) this.composer.textContent = "";
		if (this.status?.textContent!.endsWith("…")) this.status.textContent = IDLE;
	}

	/** Takes in the server's version. True if this device had edits of its own to merge. */
	receive(text: string, version: number): boolean {
		const { input } = this;
		const before = this.text;
		const hadEdits = this.hasEdits;
		const after = hadEdits ? merge(this.base, before, text) : text;
		const caret = input?.selectionStart ?? 0;
		this.text = after;
		const isBelow = after.slice(0, caret) !== before.slice(0, caret);
		const place = isBelow ? caret + after.length - before.length : caret;
		if (input && document.activeElement === input) input.setSelectionRange(place, place);
		this.base = text;
		this.version = version;
		let at = 0;
		const added: [number, number][] = [];
		for (const { text, isNew } of compare(before, after)) {
			if (isNew) added.push([at, at + text.length]);
			at += text.length;
		}
		this.draw(added);
		return hadEdits;
	}

	/** Draws the note over its text box, which can only show plain text. Each letter stays in the same place. */
	draw(added: [number, number][] = [], caret = -1) {
		if (!this.ink) return;
		let start = 0;
		this.ink.replaceChildren(...this.text.split("\n").map((line) => {
			const row = document.createElement("div");
			const time = line.match(/^\d\d:\d\d/) ? 5 : 0;
			const reference = line.lastIndexOf(" · ") < 0 ? line.length : line.lastIndexOf(" · ");
			row.classList.toggle("day", !time);
			const here = added.map(([first, last]) => [first - start, last - start]);
			const inside = caret - start;
			const cuts = new Set([0, time, reference, line.length, ...here.flat(), inside].filter((at) => at >= 0 && at <= line.length));
			const sorted = [...cuts].sort((a, b) => a - b);
			sorted.forEach((from, n) => {
				if (from === inside) row.append(document.createElement("i"));
				const to = sorted[n + 1];
				if (to === undefined) return;
				const isNew = here.some(([first, last]) => first <= from && last >= to);
				const part = document.createElement(isNew ? "mark" : "span");
				part.className = to <= time ? "time" : from >= reference ? "reference" : "";
				part.textContent = line.slice(from, to);
				row.append(part);
			});
			// An empty line takes up no space without something on it.
			row.append("\u200b");
			start += line.length + 1;
			return row;
		}));
		this.ink.scrollTop = this.input!.scrollTop;
	}
}

class Demo {
	private readonly laptop: Device;
	private readonly phone: Device;
	private readonly agent: Device;
	private readonly devices: Device[];
	private readonly server: HTMLElement;
	private readonly hint: HTMLElement;
	private readonly flight: HTMLButtonElement;
	private readonly back: HTMLButtonElement;
	private readonly next: HTMLButtonElement;
	private readonly playing: HTMLButtonElement;
	private readonly dots: HTMLElement;
	private saved = { text: START, version: 1 };
	private isOnline = true;
	private hasMerged = false;
	/** False once the visitor has taken over. */
	private isStory = false;
	/** Whether the story moves on by itself. It can be paused while it does. */
	private isAuto = false;
	private isPaused = false;
	/** The step that the story is at. */
	private at = 0;
	/** Goes up when the story moves or stops, so that an older one knows to stop. */
	private run = 0;
	/** Goes up at each reset, so that files still on their way are dropped. */
	private resets = 0;

	/** A plan is added on the laptop, the agent acts on it, and what it did reaches every device. */
	private readonly steps: Step[] = [
		{ says: "Step through it, or edit either note.", version: 1, lines: 0 },
		{ says: "Add a plan on your laptop…", version: 1, ahead: "laptop", lines: 0, play: (isOver) => this.write(PLAN, isOver) },
		{ says: "Only your devices can open it.", version: 2, lines: 0, rest: 900, play: (isOver) => this.send(this.laptop, isOver) },
		{ says: "Your agent has it too. So just ask.", version: 2, lines: 1, rest: 800, play: (isOver) => this.ask(isOver) },
		{ says: "It knows where John lives, from your notes.", version: 2, lines: 3, rest: 1900, play: (isOver) => this.read(isOver) },
		{ says: "It adds the booking to your trip.", version: 2, ahead: "agent", lines: 5, rest: 900, play: (isOver) => this.answer(isOver) },
		{ says: "And it’s on every device.", version: 3, lines: 5, rest: 4500, play: (isOver) => this.send(this.agent, isOver) },
		{ says: "Your turn: edit either note, or try flight mode.", version: 3, lines: 5 },
	];

	constructor(private readonly root: HTMLElement) {
		const find = <T extends Element>(selector: string) => root.querySelector<T>(selector)!;
		this.laptop = new Device("laptop", find(".laptop"), find(".route.to-laptop"));
		this.phone = new Device("phone", find(".phone"), find(".route.to-phone"));
		this.agent = new Device("agent", find(".agent"), find(".route.to-agent"));
		this.devices = [this.laptop, this.phone, this.agent];
		this.server = find(".server .parcel");
		this.hint = find(".hint");
		this.flight = find(".flight");
		this.back = find(".back");
		this.next = find(".next");
		this.playing = find(".play");
		this.dots = find(".dots");
		// Nothing has happened yet at the first step, so it has no dot.
		this.dots.replaceChildren(...this.steps.slice(1).map(() => document.createElement("i")));

		for (const device of [this.laptop, this.phone]) {
			const input = device.input!;
			input.addEventListener("focus", () => this.takeOver());
			input.addEventListener("input", () => this.typed(device));
		}
		this.flight.addEventListener("click", () => {
			this.takeOver();
			this.connect(!this.isOnline);
			this.say(this.isOnline ? "The phone is back online." : "The phone is offline. Edit both notes.");
		});
		this.back.addEventListener("click", () => { if (this.at > 0) this.show(this.at - 1); });
		this.next.addEventListener("click", () => {
			if (this.isLast) return;
			if (calm) this.show(this.at + 1);
			else void this.tell(this.at);
		});
		this.playing.addEventListener("click", () => {
			if (this.isAuto) this.pause(!this.isPaused);
			else void this.tell(this.isLast ? 0 : this.at, true);
		});

		new ResizeObserver(() => this.drawRoutes()).observe(find(".diagram"));
		this.show(0);
	}

	get isUntouched() { return this.run === 1; }

	private get isLast() { return this.at === this.steps.length - 1; }

	/** Like `sleep`, but time stands still while the story is paused. */
	private async wait(ms: number) {
		for (let left = ms; left > 0 || this.isPaused;) {
			const step = this.isPaused ? 50 : Math.min(left, 50);
			await sleep(step);
			if (!this.isPaused) left -= step;
		}
	}

	/** Animates, and waits by our own clock. A pause at the wrong moment can stop the browser from saying that it finished. */
	private async act(element: HTMLElement, frames: PropertyIndexedKeyframes, options: KeyframeAnimationOptions & { duration: number }) {
		element.animate(frames, options);
		await this.wait(options.duration);
	}

	private pause(isPaused: boolean) {
		this.isPaused = isPaused;
		for (const animation of this.root.querySelector(".diagram")!.getAnimations({ subtree: true })) {
			// One that has finished would start again.
			if (isPaused && animation.playState === "running") animation.pause();
			else if (!isPaused && animation.playState === "paused") animation.play();
		}
		this.showControls();
	}

	private showControls() {
		const state = this.isAuto && !this.isPaused ? "Pause" : this.isLast ? "Replay" : "Play";
		this.playing.dataset.state = this.playing.ariaLabel = this.playing.title = state;
		// These stay focusable, so that a keyboard does not lose its place at either end.
		this.back.ariaDisabled = String(this.at === 0);
		this.next.ariaDisabled = String(this.isLast);
		this.dots.ariaLabel = `Step ${this.at} of ${this.steps.length - 1}`;
		[...this.dots.children].forEach((dot, n) => (dot.className = n + 1 < this.at ? "done" : n + 1 === this.at ? "now" : ""));
	}

	private say(text: string) { this.hint.textContent = text; }

	private typed(device: Device) {
		device.draw();
		this.say("Saving…");
		device.isTyping = true;
		clearTimeout(device.pause);
		device.pause = window.setTimeout(() => {
			device.isTyping = false;
			if (!this.isOnline) this.say("The phone is offline. Turn off flight mode to see them merge.");
			void this.sync(device);
		}, TYPING_PAUSE_MS);
	}

	/** The lines that files follow: beside each other on a wide screen, and straight down on a phone. */
	private drawRoutes() {
		const box = this.root.querySelector(".diagram")!.getBoundingClientRect();
		const slot = this.server.getBoundingClientRect();
		const x = slot.left + slot.width / 2 - box.left;
		const y = slot.top + slot.height / 2 - box.top;
		const bend = this.root.querySelector(".server")!.getBoundingClientRect().bottom - box.top + 34;
		for (const { name, element, route } of this.devices) {
			const { left, right, top, bottom } = element.getBoundingClientRect();
			const isAbove = bottom <= slot.top;
			if (isAbove || top >= slot.bottom) {
				const middle = (left + right) / 2 - box.left;
				const end = (isAbove ? bottom : top) - box.top;
				const half = (end + y) / 2;
				route.setAttribute("d", `M${middle} ${end}C${middle} ${half} ${x} ${half} ${x} ${y}`);
				continue;
			}
			const edge = (name === "laptop" ? right : left) - box.left;
			const near = x + (edge - x) * .35;
			route.setAttribute("d", `M${edge} ${bend}C${near} ${bend} ${near} ${bend} ${near} ${y + 20}Q${near} ${y} ${x} ${y}`);
		}
	}

	/** Puts everything as this step leaves it, and drops whatever was going on. */
	private reset({ version, ahead, lines }: Step) {
		this.resets++;
		this.hasMerged = false;
		for (const parcel of this.root.querySelectorAll(".diagram > .parcel")) parcel.remove();
		this.saved = { text: NOTES[version]!, version };
		for (const device of this.devices) device.reset(this.saved.text, version);
		this.label(this.server, scrambled());
		this.connect(true);
		if (ahead) {
			this[ahead].text = NOTES[version + 1]!;
			this[ahead].draw();
		}
		for (const line of CHAT.slice(0, lines)) this.agent.message(line);
	}

	private connect(isOnline: boolean) {
		this.isOnline = isOnline;
		this.root.classList.toggle("offline", !isOnline);
		this.flight.setAttribute("aria-pressed", String(!isOnline));
		if (isOnline) void this.sync(this.phone);
	}

	private reaches(device: Device) { return device !== this.phone || this.isOnline; }

	/** Fetches what is new, then sends what changed, until nothing is left. */
	private async sync(device: Device) {
		if (device.isBusy) return;
		device.isBusy = true;
		const { resets } = this;
		const isStale = () => this.resets !== resets;
		while (this.reaches(device)) {
			if (device.version < this.saved.version) {
				const { text, version } = this.saved;
				await this.travel(device, "down");
				if (isStale()) return;
				if (!this.reaches(device)) break;
				const hadEdits = device.receive(text, version);
				this.hasMerged ||= hadEdits;
				this.say(hadEdits ? `${OWNERS[device.name]} merges both edits.` : this.hasMerged ? "Every device has both edits." : "Only your devices can open it.");
				if (hadEdits) await this.wait(900);
				if (isStale()) return;
			} else if (device.hasEdits && !device.isTyping) {
				const { text, version } = device;
				await this.travel(device, "up");
				if (isStale()) return;
				// If something newer got there first, that has to be merged before this can be saved.
				if (!this.reaches(device) || this.saved.version !== version) continue;
				this.saved = { text, version: version + 1 };
				device.base = text;
				device.version = version + 1;
				this.say(this.isOnline ? "Cloudflare passes it on, but can’t read it." : "Cloudflare keeps it until the phone is back.");
				await this.wait(500);
				if (isStale()) return;
				for (const other of this.devices) if (other !== device) void this.sync(other);
			} else break;
		}
		device.isBusy = false;
	}

	/** Shows a file on its way. It is only readable next to a device. */
	private async travel(device: Device, way: "up" | "down") {
		if (calm) return;
		const { resets } = this;
		const parcel = this.server.cloneNode(true) as HTMLElement;
		parcel.style.offsetPath = `path("${device.route.getAttribute("d")}")`;
		const [from, to] = way === "up" ? ["0%", "100%"] : ["100%", "0%"];
		parcel.style.offsetDistance = from;
		if (way === "up") {
			parcel.classList.remove("sealed");
			this.label(parcel, NAME);
		}
		this.root.querySelector(".diagram")!.append(parcel);
		if (way === "up") {
			if (!this.hasMerged) this.say(`${OWNERS[device.name]} encrypts the file before it leaves.`);
			await this.act(parcel, { opacity: [0, 1], scale: [.5, 1] }, { duration: 250, easing: "ease-out" });
			await this.wait(350);
			await this.scramble(parcel, true);
		}
		await this.act(parcel, { offsetDistance: [from, to] }, { duration: TRAVEL_MS, easing: "cubic-bezier(.5, 0, .3, 1)", fill: "forwards" });
		if (way === "up") {
			if (this.resets === resets) this.label(this.server, parcel.textContent!.trim());
		} else {
			await this.scramble(parcel, false);
			await this.wait(200);
			await this.act(parcel, { opacity: [1, 0], scale: [1, .5] }, { duration: 200, easing: "ease-in" });
		}
		parcel.remove();
	}

	private label(parcel: Element, text: string) { parcel.querySelector("span")!.textContent = text; }

	/** Turns the file's name into nonsense letter by letter, or back. */
	private async scramble(parcel: HTMLElement, isSealed: boolean) {
		parcel.classList.toggle("sealed", isSealed);
		const nonsense = isSealed ? scrambled() : parcel.textContent!.trim();
		for (let count = 1; count <= NAME.length; count++) {
			this.label(parcel, isSealed ? nonsense.slice(0, count) + NAME.slice(count) : NAME.slice(0, count) + nonsense.slice(count));
			await this.wait(SEAL_MS / NAME.length);
		}
	}

	private moveTo(at: number, isAuto = false) {
		this.at = at;
		this.isStory = !this.isLast;
		this.isAuto = isAuto && this.isStory;
		this.showControls();
		// A screen reader should not read out a story that nobody started.
		this.hint.ariaLive = this.isAuto ? "off" : "polite";
		this.say(this.steps[at]!.says);
	}

	/** Goes straight to how a step ends. */
	private show(at: number) {
		this.run++;
		this.pause(false);
		this.reset(this.steps[at]!);
		this.moveTo(at);
	}

	/** Acts out the step after this one, or all of them if `isAuto`. */
	private async tell(from: number, isAuto = false) {
		this.show(from);
		const { run } = this;
		const isOver = () => this.run !== run;
		do {
			this.moveTo(this.at + 1, isAuto);
			const { says, rest, play } = this.steps[this.at]!;
			await play?.(isOver);
			if (isOver()) return;
			this.say(says);
			if (isAuto && rest) await this.wait(rest);
		} while (isAuto && !isOver() && !this.isLast);
	}

	/** Plays the story from the start. */
	play() { void this.tell(0, true); }

	/** Ends the story, wherever it had got to. */
	private takeOver() {
		if (!this.isStory) return;
		this.run++;
		this.isStory = this.isAuto = false;
		this.pause(false);
		this.hint.ariaLive = "polite";
		this.agent.idle();
		for (const device of this.devices) {
			device.draw();
			device.isTyping = false;
			void this.sync(device);
		}
		this.say(this.isOnline ? "Your turn: edit either note, or try flight mode." : "The phone is offline. Edit both notes.");
	}

	/** Sends what this device has, and waits until every device has it. */
	private async send(device: Device, isOver: IsOver) {
		void this.sync(device);
		while (!isOver() && !this.isSettled) await this.wait(100);
	}

	private async ask(isOver: IsOver) {
		const { agent } = this;
		for (let count = 1; count <= QUESTION.length; count++) {
			agent.composer!.textContent = QUESTION.slice(0, count);
			await this.wait(35 + Math.random() * 35);
			if (isOver()) return;
		}
		await this.wait(350);
		if (isOver()) return;
		agent.composer!.textContent = "";
		agent.message(CHAT[0]!);
	}

	private async read(isOver: IsOver) {
		this.agent.message(CHAT[1]!);
		await this.wait(800);
		if (!isOver()) this.agent.message(CHAT[2]!);
	}

	private async answer(isOver: IsOver) {
		this.agent.message(CHAT[3]!);
		this.agent.text = NOTES[3]!;
		await this.wait(800);
		if (!isOver()) this.agent.message(CHAT[4]!);
	}

	/** Whether every device that can reach the server has what it has. */
	private get isSettled() {
		return this.devices.every((device) => !device.isBusy && (!this.reaches(device) || (!device.hasEdits && device.version === this.saved.version)));
	}

	/** Types on the laptop. */
	private async write({ after, text }: typeof PLAN, isOver: IsOver) {
		const device = this.laptop;
		device.isTyping = true;
		let at = device.text.indexOf(after) + after.length;
		await this.wait(400);
		for (const letter of text) {
			if (isOver()) return;
			device.text = device.text.slice(0, at) + letter + device.text.slice(at);
			device.draw([], ++at);
			await this.wait(50 + Math.random() * 50);
		}
		await this.wait(400);
		if (isOver()) return;
		device.isTyping = false;
		device.draw();
	}
}

for (const root of document.querySelectorAll<HTMLElement>("[data-demo]")) {
	const demo = new Demo(root);
	if (calm) continue;
	const observer = new IntersectionObserver(([entry]) => {
		if (!entry!.isIntersecting) return;
		observer.disconnect();
		if (demo.isUntouched) demo.play();
	}, { threshold: .4 });
	observer.observe(root);
}
