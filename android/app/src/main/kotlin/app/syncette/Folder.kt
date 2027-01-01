package app.syncette

import android.content.Context
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import java.io.File
import java.util.concurrent.Executors

/** Android does not reliably say when another app saves a file, so the engine looks this often while it is connected. */
private const val LOOK_EVERY_MS = 3000L
/** Obsidian saves within about two seconds after you leave it. */
private const val FINISH_AFTER_MS = 3000L
/** The phone may sleep after this, even if the last sync still runs. */
private const val MAX_AWAKE_MS = 60_000L

/** Runs the engine for one folder, once at a time, and says how it goes with `update`. Call it on the main thread. */
class Folder(
	context: Context,
	private val path: String,
	private val state: File,
	trigger: Trigger,
	private val save: (synced: Long) -> Unit,
	private val update: ((Status) -> Status) -> Unit,
) : Listener {
	private val worker = Executors.newSingleThreadExecutor()
	private val main = Handler(Looper.getMainLooper())
	private val awake = context.getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "syncette:sync").apply { setReferenceCounted(false) }
	private val connection = Connection(trigger, ::watch) { Native.stop(state.path) }
	private val finish = Runnable { connection.finish() }
	private var isBusy = false
	@Volatile private var synced: Long? = null

	fun opened(by: Trigger) {
		if (!connection.opened(by)) return
		main.removeCallbacks(finish)
		awake.release()
	}

	fun closed(by: Trigger) {
		if (connection.closed(by)) finishSoon()
	}

	fun choose(trigger: Trigger) {
		connection.trigger = trigger
		finishSoon()
	}

	private fun finishSoon() {
		if (!connection.isRunning) return
		// Otherwise the phone could fall asleep before the last edits are sent.
		awake.acquire(MAX_AWAKE_MS)
		main.removeCallbacks(finish)
		main.postDelayed(finish, FINISH_AFTER_MS)
	}

	fun syncNow() {
		if (connection.isRunning) return Native.syncNow(state.path)
		if (isBusy) return
		awake.acquire(MAX_AWAKE_MS)
		run({ Native.sync(path, state.path, this) }) { failure ->
			if (failure == null) finished()
			if (!connection.isRunning) awake.release()
		}
	}

	private fun watch(): Unit = run({ Native.watch(path, state.path, LOOK_EVERY_MS, this) }) { failure ->
		update { it.copy(isLive = false) }
		awake.release()
		connection.ended(failure == null || failure.kind == "offline")
	}

	/** Forgets the vault, once the last changes are sent. Nothing can be asked of this folder afterwards. */
	fun leave(then: () -> Unit) {
		main.removeCallbacks(finish)
		connection.closed(connection.trigger)
		connection.finish()
		worker.execute {
			// The list of devices is not worth waiting for a connection.
			Native.leave(path, state.path)
			state.deleteRecursively()
			main.post(then)
		}
		worker.shutdown()
	}

	/** Does something in the background. `then` runs on the main thread, with what went wrong. */
	private fun run(work: () -> String?, then: (Failure?) -> Unit) {
		isBusy = true
		update { it.copy(isBusy = true, failure = null, problems = emptyList()) }
		worker.execute {
			val failure = Failure.of(ifAllowed(work))
			synced?.let(save)
			main.post {
				isBusy = false
				update { it.copy(isBusy = false, failure = failure) }
				then(failure)
			}
		}
	}

	/**
	 * Without the permission, Android can hide files instead of refusing them, and the engine would take them for deleted.
	 * Android ends the app when the permission is taken away, so it is enough to ask before each sync.
	 */
	private fun ifAllowed(work: () -> String?): String? = if (Environment.isExternalStorageManager()) work() else "$NO_ACCESS\tSyncette may not use your files"

	private fun finished() {
		val now = System.currentTimeMillis()
		synced = now
		update { it.copy(isBusy = false, failure = null, synced = now) }
	}

	override fun onReport(kind: String, text: String) {
		when (kind) {
			"connected" -> update { it.copy(isLive = true, failure = null) }
			"disconnected" -> update { it.copy(isLive = false, isBusy = false, failure = Failure("offline", text)) }
			"finished" -> finished()
			"unfinished" -> update { it.copy(isBusy = false) }
			"problem" -> update { it.copy(problems = it.problems + text) }
		}
	}
}
