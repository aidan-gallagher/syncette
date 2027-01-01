package app.syncette

import android.content.Context
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import java.io.File
import java.util.concurrent.Executors
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

/** Android does not reliably say when another app saves a file, so the engine looks this often while it is connected. */
private const val LOOK_EVERY_MS = 3000L
/** Obsidian saves within about two seconds after you leave it. */
private const val FINISH_AFTER_MS = 3000L
/** The phone may sleep after this, even if the last sync still runs. */
private const val MAX_AWAKE_MS = 60_000L

/** What this phone is connected to, by the IDs that the server has for it. */
data class Here(val server: String, val vault: String, val device: String)

data class Status(
	val folder: String? = null,
	val isBusy: Boolean = false,
	val isLive: Boolean = false,
	/** When everything was last in sync. */
	val synced: Long? = null,
	val failure: Failure? = null,
	/** Files that cannot sync, and why. */
	val problems: List<String> = emptyList(),
)

/** Runs the engine, once at a time, and says how it goes. Call it on the main thread. */
class Sync(context: Context, private val settings: Settings) : Listener {
	private val state = File(context.filesDir, "state")
	private val saved = context.getSharedPreferences("status", Context.MODE_PRIVATE)
	private val worker = Executors.newSingleThreadExecutor()
	private val main = Handler(Looper.getMainLooper())
	private val awake = context.getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "syncette:sync").apply { setReferenceCounted(false) }
	private val connection = Connection(settings.trigger, ::connect, Native::stop)
	private val finish = Runnable { connection.finish() }

	private val mutableStatus = MutableStateFlow(Status(settings.folder, synced = saved.getLong("synced", 0).takeIf { it > 0 }))
	val status: StateFlow<Status> = mutableStatus.asStateFlow()

	/** One of the chosen apps came to the front, or the phone was unlocked. */
	fun opened(by: Trigger) {
		if (settings.folder == null || !connection.opened(by)) return
		main.removeCallbacks(finish)
		awake.release()
	}

	/** None of the apps is in front any more, or the screen is off. */
	fun closed(by: Trigger) {
		if (connection.closed(by)) finishSoon()
	}

	/** Disconnects, unless the new trigger wants to stay connected. */
	fun choose(trigger: Trigger) {
		if (trigger == connection.trigger) return
		settings.trigger = trigger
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
		if (connection.isRunning) return Native.syncNow()
		val folder = settings.folder ?: return
		if (mutableStatus.value.isBusy) return
		awake.acquire(MAX_AWAKE_MS)
		run({ ifAllowed { Native.sync(folder, state.path, this) } }) { failure ->
			if (failure == null) finished()
			if (!connection.isRunning) awake.release()
		}
	}

	/** Connects a folder to a vault, and syncs it for the first time. */
	fun connect(folder: String, device: String, invite: () -> Result<String>) = run({
		invite().fold({ Native.connect(folder, state.path, it, device) }) { problem -> failureOf(problem).let { "${it.kind}\t${it.text}" } }
	}) { failure ->
		// A state without access is of no use, and would be in the way of the next try.
		if (failure != null) return@run
		settings.folder = folder
		mutableStatus.update { it.copy(folder = folder) }
		syncNow()
	}

	/** Makes an invite for one more device. Takes a moment, and works while the engine syncs. */
	fun invite(): Result<String> = answered(Native.invite(settings.folder.orEmpty(), state.path))

	/** Nothing if no folder is connected. Not for the main thread. */
	fun here(): Here? {
		val folder = settings.folder ?: return null
		val (server, vault, device) = answered(Native.here(folder, state.path)).getOrNull()?.split('\t') ?: return null
		return Here(server, vault, device)
	}

	/** Forgets the vault. The files stay on the phone. */
	fun leave(then: () -> Unit = {}) {
		val folder = settings.folder ?: return then()
		connection.closed(connection.trigger)
		connection.finish()
		// What a new set-up says it does.
		settings.trigger = Trigger.UNLOCK
		connection.trigger = Trigger.UNLOCK
		settings.folder = null
		saved.edit().clear().apply()
		worker.execute {
			// The list of devices is not worth waiting for a connection.
			Native.leave(folder, state.path)
			state.deleteRecursively()
			main.post {
				mutableStatus.value = Status()
				then()
			}
		}
	}

	private fun connect() {
		val folder = settings.folder ?: return connection.ended(false)
		run({ ifAllowed { Native.watch(folder, state.path, LOOK_EVERY_MS, this) } }) { failure ->
			mutableStatus.update { it.copy(isLive = false) }
			awake.release()
			connection.ended(failure == null || failure.kind == "offline")
		}
	}

	/** Does something in the background. `then` runs on the main thread, with what went wrong. */
	private fun run(work: () -> String?, then: (Failure?) -> Unit) {
		mutableStatus.update { it.copy(isBusy = true, failure = null, problems = emptyList()) }
		worker.execute {
			val failure = Failure.of(work())
			mutableStatus.value.synced?.let { saved.edit().putLong("synced", it).apply() }
			main.post {
				mutableStatus.update { it.copy(isBusy = false, failure = failure) }
				then(failure)
			}
		}
	}

	/**
	 * Without the permission, Android can hide files instead of refusing them, and the engine would take them for deleted.
	 * Android ends the app when the permission is taken away, so it is enough to ask before each sync.
	 */
	private fun ifAllowed(work: () -> String?): String? = if (Environment.isExternalStorageManager()) work() else "$NO_ACCESS\tSyncette may not use your files"

	private fun finished() = mutableStatus.update { it.copy(isBusy = false, failure = null, synced = System.currentTimeMillis()) }

	override fun onReport(kind: String, text: String) {
		when (kind) {
			"connected" -> mutableStatus.update { it.copy(isLive = true, failure = null) }
			"disconnected" -> mutableStatus.update { it.copy(isLive = false, isBusy = false, failure = Failure("offline", text)) }
			"finished" -> finished()
			"unfinished" -> mutableStatus.update { it.copy(isBusy = false) }
			"problem" -> mutableStatus.update { it.copy(problems = it.problems + text) }
		}
	}
}
