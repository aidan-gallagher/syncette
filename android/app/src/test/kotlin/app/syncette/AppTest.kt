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
		val status = Status("notes", synced = 0)
		assertEquals("Synced 5 min ago", headline(status, 5 * 60_000))
		assertEquals("Syncing…", headline(status.copy(isBusy = true, failure = Failure("offline", "")), 0))
		assertEquals("Offline", headline(status.copy(failure = Failure.of("offline\tNo network")), 0))
		assertEquals("Not allowed to use your files", headline(status.copy(failure = Failure(NO_ACCESS, "")), 0))
		assertEquals("Not connected", headline(Status(), 0))
	}
}
