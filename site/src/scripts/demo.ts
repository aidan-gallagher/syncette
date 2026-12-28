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
const ANSWER = "Booked Trattoria Rosa in Clapham for 19:00. It’s in your London trip.";
const DINNER = { after: "Meet John at his flat", text: "\n19:00 Dinner, Trattoria Rosa · TR552" };
const OWNERS = { laptop: "Your laptop", phone: "Your phone", agent: "Your agent" };

const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, calm ? 0 : ms));
const scrambled = () => Array.from({ length: NAME.length }, () => LETTERS[Math.floor(Math.random() * LETTERS.length)]).join("");

class Device {
	/** The agent has no text box. It shows a chat instead. */
	readonly input: HTMLTextAreaElement | null;
	private readonly ink: HTMLElement | null;
	private readonly chat: HTMLElement | null;
	readonly composer: HTMLElement | null;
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
		this.input?.addEventListener("scroll", () => (this.ink!.scrollTop = this.input!.scrollTop));
	}

	get text() { return this.input?.value ?? this.value; }
	set text(text: string) {
		if (this.input) this.input.value = text;
		else this.value = text;
	}
	get hasEdits() { return this.text !== this.base; }

	reset(text: string) {
		clearTimeout(this.pause);
		this.text = this.base = text;
		this.version = 1;
		this.isTyping = this.isBusy = false;
		this.chat?.replaceChildren();
		if (this.composer) this.composer.textContent = "";
		this.draw();
	}

	message(from: "you" | "file" | "reply", text: string) {
		const line = document.createElement("p");
		line.className = from;
		line.textContent = text;
		this.chat!.append(line);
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
	private saved = { text: START, version: 1 };
	private isOnline = true;
	private hasMerged = false;
	private isStory = false;
	/** Goes up when the story starts or stops, so that an older one knows to stop. */
	private run = 0;
	/** Goes up at each reset, so that files still on their way are dropped. */
	private resets = 0;

	constructor(private readonly root: HTMLElement) {
		const find = <T extends Element>(selector: string) => root.querySelector<T>(selector)!;
		this.laptop = new Device("laptop", find(".laptop"), find(".route.to-laptop"));
		this.phone = new Device("phone", find(".phone"), find(".route.to-phone"));
		this.agent = new Device("agent", find(".agent"), find(".route.to-agent"));
		this.devices = [this.laptop, this.phone, this.agent];
		this.server = find(".server .parcel");
		this.hint = find(".hint");
		this.flight = find(".flight");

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
		find(".replay").addEventListener("click", () => void this.play());

		new ResizeObserver(() => this.drawRoutes()).observe(find(".diagram"));
		this.reset();
		this.takeOver();
	}

	get isUntouched() { return this.run === 1; }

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

	private reset() {
		this.resets++;
		this.hasMerged = false;
		for (const parcel of this.root.querySelectorAll(".diagram > .parcel")) parcel.remove();
		this.saved = { text: START, version: 1 };
		for (const device of this.devices) device.reset(START);
		this.label(this.server, scrambled());
		this.connect(true);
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
				if (hadEdits) await sleep(900);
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
				await sleep(500);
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
			await parcel.animate({ opacity: [0, 1], scale: [.5, 1] }, { duration: 250, easing: "ease-out" }).finished;
			await sleep(350);
			await this.scramble(parcel, true);
		}
		await parcel.animate({ offsetDistance: [from, to] }, { duration: TRAVEL_MS, easing: "cubic-bezier(.5, 0, .3, 1)", fill: "forwards" }).finished;
		if (way === "up") {
			if (this.resets === resets) this.label(this.server, parcel.textContent!.trim());
		} else {
			await this.scramble(parcel, false);
			await sleep(200);
			await parcel.animate({ opacity: [1, 0], scale: [1, .5] }, { duration: 200, easing: "ease-in" }).finished;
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
			await sleep(SEAL_MS / NAME.length);
		}
	}

	private show(isStory: boolean) {
		this.isStory = isStory;
		// A screen reader should not read out a story that nobody started.
		this.hint.ariaLive = isStory ? "off" : "polite";
	}

	/** Ends the story, wherever it had got to. */
	private takeOver() {
		if (this.run > 0 && !this.isStory) return;
		this.run++;
		this.show(false);
		this.agent.composer!.textContent = "";
		for (const device of this.devices) {
			device.draw();
			device.isTyping = false;
			void this.sync(device);
		}
		this.say(this.isOnline ? "Your turn: edit either note, or try flight mode." : "The phone is offline. Edit both notes.");
	}

	/** A plan is added on the laptop, the agent acts on it, and what it did reaches every device. */
	async play() {
		const run = ++this.run;
		const isOver = () => this.run !== run;
		this.reset();
		this.show(true);
		this.say("Add a plan on your laptop…");
		await sleep(900);
		if (!(await this.write(PLAN, isOver))) return;
		await this.settle(isOver);
		await sleep(900);
		if (isOver()) return;

		this.say("Your agent has it too. So just ask.");
		const { agent } = this;
		for (let count = 1; count <= QUESTION.length; count++) {
			agent.composer!.textContent = QUESTION.slice(0, count);
			await sleep(35 + Math.random() * 35);
			if (isOver()) return;
		}
		await sleep(350);
		if (isOver()) return;
		agent.composer!.textContent = "";
		agent.message("you", QUESTION);
		for (const file of ["Projects/London trip.md", "Resources/People/John.md"]) {
			await sleep(800);
			if (isOver()) return;
			agent.message("file", file);
		}
		this.say("It knows where John lives, from your notes.");
		await sleep(1900);
		if (isOver()) return;
		agent.message("reply", ANSWER);
		agent.text = agent.text.replace(DINNER.after, DINNER.after + DINNER.text);
		await sleep(900);
		if (isOver()) return;
		void this.sync(agent);
		await this.settle(isOver);
		if (isOver()) return;
		this.say("And it’s on every device.");
		await sleep(4500);
		if (!isOver()) this.takeOver();
	}

	private async settle(isOver: () => boolean) {
		while (!isOver() && !this.isSettled) await new Promise((resolve) => setTimeout(resolve, 100));
	}

	/** Whether every device that can reach the server has what it has. */
	private get isSettled() {
		return this.devices.every((device) => !device.isBusy && (!this.reaches(device) || (!device.hasEdits && device.version === this.saved.version)));
	}

	/** Types on the laptop. False if the visitor took over. */
	private async write({ after, text }: typeof PLAN, isOver: () => boolean) {
		const device = this.laptop;
		device.isTyping = true;
		let at = device.text.indexOf(after) + after.length;
		for (const letter of text) {
			if (isOver()) return false;
			device.text = device.text.slice(0, at) + letter + device.text.slice(at);
			device.draw([], ++at);
			await sleep(50 + Math.random() * 50);
		}
		await sleep(400);
		if (isOver()) return false;
		device.isTyping = false;
		device.draw();
		void this.sync(device);
		return true;
	}
}

for (const root of document.querySelectorAll<HTMLElement>("[data-demo]")) {
	const demo = new Demo(root);
	if (calm) continue;
	const observer = new IntersectionObserver(([entry]) => {
		if (!entry!.isIntersecting) return;
		observer.disconnect();
		if (demo.isUntouched) void demo.play();
	}, { threshold: .4 });
	observer.observe(root);
}
