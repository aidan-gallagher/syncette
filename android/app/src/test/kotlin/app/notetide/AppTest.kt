package app.notetide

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
	private val connection = Connection({ done += "start" }, { done += "stop" })

	@Test
	fun `connects once, and stops some time after leaving`() {
		connection.opened()
		connection.opened()
		connection.finish()
		connection.closed()
		connection.finish()
		connection.finish()
		assertEquals(listOf("start", "stop"), done)
		connection.ended(true)
		assertEquals(listOf("start", "stop"), done)
		assertEquals(false, connection.isRunning)
	}

	@Test
	fun `connects again if the app was opened during the last sync`() {
		connection.opened()
		connection.closed()
		connection.finish()
		connection.opened()
		assertEquals(listOf("start", "stop"), done)
		connection.ended(true)
		assertEquals(listOf("start", "stop", "start"), done)
	}

	@Test
	fun `does not try again and again after a failure`() {
		connection.opened()
		connection.ended(false)
		assertEquals(listOf("start"), done)
		connection.opened()
		assertEquals(listOf("start", "start"), done)
	}

	@Test
	fun `turns the button's link into the server's`() {
		assertEquals("https://notes.example.com/pair#vault=a&code=b", webLink("notetide://notes.example.com/pair#vault=a&code=b"))
		assertEquals("http://localhost:8787/pair#vault=a", webLink("notetide://localhost:8787/pair#vault=a"))
		assertEquals("https://notes.example.com/pair#vault=a", webLink(" https://notes.example.com/pair#vault=a\n"))
		assertEquals("https://localhost.example.com/pair", webLink("notetide://localhost.example.com/pair"))
		assertEquals("https://notes.example.com/pair#vault=a&code=b", webLink("  notetide connect ~/notes 'https://notes.example.com/pair#vault=a&code=b'"))
		assertEquals("nonsense", webLink(" nonsense "))
	}

	@Test
	fun `says which server a link really leads to`() {
		assertEquals("notes.example.com", serverOf("notetide connect ~/notes 'https://notes.example.com/pair#vault=a&code=b'"))
		assertEquals("evil.example.com", serverOf("notetide://notes.example.com@evil.example.com/pair#vault=a"))
		for (wrong in listOf("", "nonsense", "https://", "https://notes.example.com\\@evil.example.com/pair")) assertEquals(null, serverOf(wrong))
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
