import { afterEach, beforeEach, expect, it } from "vitest";

import { startServer } from "./server.ts";
import { add, ask, call, create } from "./vault.ts";

const TAKEN = "The first device is already connected to this server";
const list = { type: "list" } as const;

let server: Awaited<ReturnType<typeof startServer>>;
beforeEach(async () => {
	server = await startServer("");
});
afterEach(() => server.close());

const start = (device: string) => create(server.origin, undefined, device);

it("lets the first device in by the address alone, and the others by a link", async () => {
	const lost = await start("Laptop");
	// It never connected, so the reply may have been lost. Only the last try counts.
	const laptop = await start("Laptop");
	expect((await call(lost, list)).status).toBe(401);
	expect((await call(laptop, list)).status).toBe(200);
	await expect(start("Thief")).rejects.toThrow(`409: ${TAKEN}`);
	expect((await call(await add(laptop, "Phone"), list)).status).toBe(200);

	await ask(laptop, "removeDevice", laptop.token.split(".")[0]);
	await expect(start("Thief")).rejects.toThrow(TAKEN);
});

it("lets only one device in when many ask at once", async () => {
	const asked = await Promise.all(Array.from({ length: 10 }, (_, i) => start(`Device ${i}`)));
	const statuses = await Promise.all(asked.map(async (connection) => (await call(connection, list)).status));
	expect(statuses.filter((status) => status === 200)).toHaveLength(1);
});

it("explains a key that is too short", async () => {
	await server.close();
	server = await startServer("short");
	await expect(start("Laptop")).rejects.toThrow("at least 32 characters");
});
