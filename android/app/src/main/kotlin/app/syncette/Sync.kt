package app.syncette

import android.content.Context
import android.os.Handler
import android.os.Looper
import androidx.core.content.edit
import java.io.File
import java.util.UUID
import java.util.concurrent.Executors
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

/** What one folder of this phone is connected to, by the IDs that the server has for it. */
data class Here(val server: String, val vault: String, val device: String, val folder: String)

/** How a folder does. */
data class Status(
	val id: String,
	val folder: String,
	val isBusy: Boolean = false,
	val isLive: Boolean = false,
	/** When everything was last in sync. */
	val synced: Long? = null,
	val failure: Failure? = null,
	/** Files that cannot sync, and why. */
	val problems: List<String> = emptyList(),
)

/** How it goes with a folder that is not connected yet. */
data class Connecting(val isBusy: Boolean = false, val failure: Failure? = null)

/** The folders of this phone, which all sync at the same times. Call it on the main thread. */
class Sync(private val context: Context, private val settings: Settings) {
	private val states = File(context.filesDir, "state")
	private val saved = context.getSharedPreferences("status", Context.MODE_PRIVATE)
	private val worker = Executors.newSingleThreadExecutor()
	private val main = Handler(Looper.getMainLooper())
	/** Whether files should sync by themselves now. */
	private var isOpen = false

	private val mutableFolders = MutableStateFlow(settings.folders.map { (id, path) -> Status(id, path, synced = saved.getLong(id, 0).takeIf { it > 0 }) })
	val folders: StateFlow<List<Status>> = mutableFolders.asStateFlow()
	private val running = settings.folders.mapValues { (id, path) -> open(id, path) }.toMutableMap()

	private val mutableConnecting = MutableStateFlow(Connecting())
	val connecting: StateFlow<Connecting> = mutableConnecting.asStateFlow()

	init {
		// What is left if Android ended the app while it connected a folder, or left a vault.
		val known = running.keys.toSet()
		worker.execute { states.listFiles()?.filter { it.name !in known }?.forEach(File::deleteRecursively) }
	}

	private fun stateOf(id: String) = File(states, id)

	private fun open(id: String, path: String) = Folder(context, path, stateOf(id), settings.trigger, { time -> saved.edit { putLong(id, time) } }) { change ->
		mutableFolders.update { all -> all.map { if (it.id == id) change(it) else it } }
	}

	/** One of the chosen apps came to the front, or the phone was unlocked. */
	fun opened(by: Trigger) {
		if (by == settings.trigger) isOpen = true
		running.values.forEach { it.opened(by) }
	}

	/** None of the apps is in front any more, or the screen is off. */
	fun closed(by: Trigger) {
		if (by == settings.trigger) isOpen = false
		running.values.forEach { it.closed(by) }
	}

	/** Disconnects, unless the new trigger wants to stay connected. */
	fun choose(trigger: Trigger) {
		if (trigger == settings.trigger) return
		settings.trigger = trigger
		isOpen = false
		running.values.forEach { it.choose(trigger) }
	}

	fun syncNow() = running.values.forEach { it.syncNow() }

	/** Connects one more folder to a vault, and syncs it for the first time. */
	fun connect(path: String, device: String, invite: () -> Result<String>) {
		if (connecting.value.isBusy) return
		folders.value.find { overlap(it.folder, path) }?.let {
			mutableConnecting.value = Connecting(failure = Failure("other", "This overlaps with ${shortPath(it.folder)}, which syncs already."))
			return
		}
		mutableConnecting.value = Connecting(isBusy = true)
		val id = UUID.randomUUID().toString()
		worker.execute {
			val failure = invite().fold({ Failure.of(Native.connect(path, stateOf(id).path, it, device)) }, ::failureOf)
			if (failure != null) stateOf(id).deleteRecursively()
			main.post {
				mutableConnecting.value = Connecting(failure = failure)
				if (failure == null) add(id, path)
			}
		}
	}

	private fun add(id: String, path: String) {
		settings.folders += id to path
		mutableFolders.update { it + Status(id, path) }
		val folder = open(id, path)
		running[id] = folder
		if (isOpen) folder.opened(settings.trigger) else folder.syncNow()
	}

	/** What went wrong is no longer of interest. */
	fun forgetFailure() = mutableConnecting.update { it.copy(failure = null) }

	/** Makes an invite for one more device. Takes a moment, and works while the engine syncs. */
	fun invite(folder: Status): Result<String> = answered(Native.invite(folder.folder, stateOf(folder.id).path))

	/** Not for the main thread. */
	fun here(): List<Here> = folders.value.mapNotNull {
		val (server, vault, device) = answered(Native.here(it.folder, stateOf(it.id).path)).getOrNull()?.split('\t') ?: return@mapNotNull null
		Here(server, vault, device, it.id)
	}

	/** Forgets the vaults of these folders. The files stay on the phone. Calls `then` after each. */
	fun leave(ids: List<String>, then: () -> Unit = {}) {
		val leaving = ids.mapNotNull { id -> running.remove(id)?.let { id to it } }
		settings.folders -= ids
		if (running.isEmpty()) {
			isOpen = false
			// What a new set-up says it does.
			settings.trigger = Trigger.UNLOCK
		}
		for ((id, folder) in leaving) folder.leave {
			saved.edit { remove(id) }
			mutableFolders.update { all -> all.filter { it.id != id } }
			then()
		}
	}
}
