package app.syncette

import org.junit.Assert.assertEquals
import org.junit.Test

class AppTest {
	private val ignored = setOf("keyboard")
	private val apps = setOf("notes", "editor")

	@Test
	fun `the keyboard does not hide the app, but another app does`() {
		val front = Front()
		val seen = listOf("home", "notes", "keyboard", "editor", "home", "keyboard").map {
			front.windowChanged(it, ignored)
			front.isOpen(apps)
		}
		assertEquals(listOf(false, true, true, true, false, false), seen)
	}

	@Test
	fun `the app from before is in front again after unlocking`() {
		val front = Front()
		front.windowChanged("notes", ignored)
		front.screenOff()
		assertEquals(false, front.isOpen(apps))
		front.unlocked()
		assertEquals(true, front.isOpen(apps))
	}

	private val done = mutableListOf<String>()
	private val connection = Connection(Trigger.APP, { done += "start" }, { done += "stop" })

	@Test
	fun `connects once, and stops some time after leaving`() {
		connection.opened(Trigger.APP)
		connection.opened(Trigger.APP)
		connection.finish()
		connection.closed(Trigger.APP)
		connection.finish()
		connection.finish()
		assertEquals(listOf("start", "stop"), done)
		connection.ended(true)
		assertEquals(listOf("start", "stop"), done)
		assertEquals(false, connection.isRunning)
	}

	@Test
	fun `connects again if the app was opened during the last sync`() {
		connection.opened(Trigger.APP)
		connection.closed(Trigger.APP)
		connection.finish()
		connection.opened(Trigger.APP)
		assertEquals(listOf("start", "stop"), done)
		connection.ended(true)
		assertEquals(listOf("start", "stop", "start"), done)
	}

	@Test
	fun `does not try again and again after a failure`() {
		connection.opened(Trigger.APP)
		connection.ended(false)
		assertEquals(listOf("start"), done)
		connection.opened(Trigger.APP)
		assertEquals(listOf("start", "start"), done)
	}

	@Test
	fun `only listens to what the user chose`() {
		assertEquals(false, connection.opened(Trigger.UNLOCK))
		assertEquals(emptyList<String>(), done)
		connection.opened(Trigger.APP)
		assertEquals(false, connection.closed(Trigger.UNLOCK))
		connection.finish()
		assertEquals(listOf("start"), done)
	}

	@Test
	fun `stays connected if the new choice wants that too`() {
		connection.opened(Trigger.APP)
		connection.trigger = Trigger.UNLOCK
		connection.opened(Trigger.UNLOCK)
		// The app from before closes a moment later.
		connection.closed(Trigger.APP)
		connection.finish()
		assertEquals(listOf("start"), done)
	}

	@Test
	fun `disconnects if the new choice does not want to connect`() {
		connection.trigger = Trigger.UNLOCK
		connection.opened(Trigger.UNLOCK)
		connection.trigger = Trigger.APP
		connection.finish()
		assertEquals(listOf("start", "stop"), done)
		connection.ended(true)
		assertEquals(listOf("start", "stop"), done)
	}

	@Test
	fun `reads an invite that was scanned, pasted or opened`() {
		assertEquals("https://notes.example.com/invite#vault=a&code=b", webInvite("syncette://notes.example.com/invite#vault=a&code=b"))
		assertEquals("http://localhost:8787/invite#vault=a", webInvite("syncette://localhost:8787/invite#vault=a"))
		assertEquals("https://notes.example.com/invite#vault=a", webInvite(" https://notes.example.com/invite#vault=a\n"))
		assertEquals("https://localhost.example.com/invite", webInvite("syncette://localhost.example.com/invite"))
		assertEquals("https://notes.example.com/invite#vault=a&code=b", webInvite("  paste this invite: 'https://notes.example.com/invite#vault=a&code=b'"))
		assertEquals("nonsense", webInvite(" nonsense "))
	}

	@Test
	fun `says which server an invite really leads to`() {
		assertEquals("notes.example.com", serverOf("paste this invite: 'https://notes.example.com/invite#vault=a&code=b'"))
		assertEquals("evil.example.com", serverOf("syncette://notes.example.com@evil.example.com/invite#vault=a"))
		for (wrong in listOf("", "nonsense", "https://", "https://notes.example.com\\@evil.example.com/invite")) assertEquals(null, serverOf(wrong))
	}

	@Test
	fun `tells an invite for a new vault from one for a vault that exists`() {
		assertEquals(true, startsVault("syncette://notes.example.com/invite#start=a.1.b"))
		assertEquals(false, startsVault("syncette://notes.example.com/invite#join=a.b.1.c.d"))
	}

	@Test
	fun `knows when an invite is complete`() {
		val code = "e65008e1-7baf-45ab-babd-0e50f0e5907b.1798905094346.Gbz7niozSu0g-V7ZXmxXc9s2E48ZNOWcaVxdl88lYQY"
		for (whole in listOf("syncette://notes.example.com/invite#start=$code", "syncette connect ~/my-folder https://notes.example.com/invite#join=a.$code.b")) assertEquals(true, isInvite(whole))
		for (part in listOf("", "https://notes.example.com", "https://notes.example.com/invite#start=e65008e1", "/invite#start=$code")) assertEquals(false, isInvite(part))
	}

	@Test
	fun `says how things are`() {
		val status = Status("1", "notes", synced = 0)
		assertEquals("Synced 5 min ago", headline(status, 5 * 60_000))
		assertEquals("Syncing…", headline(status.copy(isBusy = true, failure = Failure("offline", "")), 0))
		assertEquals("Offline", headline(status.copy(failure = Failure.of("offline\tNo network")), 0))
		assertEquals("Not allowed to use your files", headline(status.copy(failure = Failure(NO_ACCESS, "")), 0))
		assertEquals("Not connected", headline(together(emptyList()), 0))
	}

	@Test
	fun `says how several folders are, and the worst comes first`() {
		val good = Status("1", "notes", isLive = true, synced = 60_000)
		val say = { other: Status -> headline(together(listOf(good, other)), 5 * 60_000) }
		assertEquals("In sync", say(good))
		assertEquals("Synced 5 min ago", say(good.copy(isLive = false, synced = 0)))
		assertEquals("Not synced yet", say(good.copy(isLive = false, synced = null)))
		assertEquals("Syncing…", say(good.copy(isBusy = true)))
		assertEquals("Some files cannot sync", say(good.copy(problems = listOf("a"))))
		assertEquals("Offline", say(good.copy(failure = Failure("offline", ""))))
		assertEquals("Something is wrong", say(good.copy(failure = Failure("removed", ""))))
		assertEquals("This phone was removed", headline(together(listOf(good.copy(failure = Failure("removed", "")))), 0))
	}

	@Test
	fun `knows when folders overlap`() {
		for (other in listOf("/a/Notes", "/a/notes/", "/a", "/a/Notes/b", "/a/x/../Notes")) assertEquals(true, overlap("/a/Notes", other))
		for (other in listOf("/a/Notes 2", "/a/b", "/b/Notes")) assertEquals(false, overlap("/a/Notes", other))
	}

	@Test
	fun `says how a device does, as the server's page does`() {
		val now = 10 * 60_000L
		val device = Device("1", "Laptop")
		assertEquals("Not synced yet" to Mood.RESTING, stateOf(device, now))
		assertEquals("Last seen 9 min ago" to Mood.RESTING, stateOf(device.copy(seen = 60_000), now))
		assertEquals("Last synced 5 min ago" to Mood.RESTING, stateOf(device.copy(isComplete = true, synced = 5 * 60_000, seen = now), now))
		assertEquals("Online" to Mood.GOOD, stateOf(device.copy(isOnline = true), now))
		assertEquals("Fully synced" to Mood.GOOD, stateOf(device.copy(isOnline = true, isComplete = true), now))
		assertEquals("Syncing" to Mood.BUSY, stateOf(device.copy(isOnline = true, isComplete = false), now))
		assertEquals("Some files can’t sync" to Mood.WRONG, stateOf(device.copy(isStuck = true), now))
	}

	@Test
	fun `writes sizes as the server's page does`() {
		val sizes = mapOf(0L to "0 KB", 1L to "1 KB", 999_000L to "999 KB", 1_500_000L to "1.5 MB", 12_345_678L to "12 MB", 3_100_000_000L to "3.1 GB")
		for ((bytes, text) in sizes) assertEquals(text, sizeOf(bytes))
	}

	@Test
	fun `tells an answer from a failure`() {
		assertEquals("https://notes.example.com\ttoken", answered("ok\thttps://notes.example.com\ttoken").getOrThrow())
		assertEquals(Failure("offline", "No network"), failureOf(answered("offline\tNo network").exceptionOrNull()!!))
	}
}
