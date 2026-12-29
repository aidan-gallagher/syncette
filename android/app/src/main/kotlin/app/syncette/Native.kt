package app.syncette

import android.content.Context

/** Hears what the engine does, on the thread that called it. */
interface Listener {
	/** `kind` is connected, disconnected, finished, unfinished, problem or change. */
	fun onReport(kind: String, text: String)
}

/** The engine, in `android/native`. Calls that return a text say what went wrong, as a kind (offline, removed or other), a tab, and an explanation. */
object Native {
	init {
		System.loadLibrary("syncette")
	}

	/** Has to come before anything else. */
	external fun init(context: Context)

	external fun connect(folder: String, state: String, invite: String, device: String): String?

	/** Makes an invite for one more device. Returns it after the kind "invite" and a tab. */
	external fun invite(folder: String, state: String): String

	external fun leave(folder: String, state: String): String?

	external fun sync(folder: String, state: String, listener: Listener): String?

	/** Returns after `stop`, once the last changes are sent. */
	external fun watch(folder: String, state: String, lookEveryMs: Long, listener: Listener): String?

	external fun syncNow()

	external fun stop()
}

/** The kind of failure when Android does not let the app use the files. */
const val NO_ACCESS = "access"

/** Why a sync did not work. */
data class Failure(val kind: String, val text: String) {
	companion object {
		fun of(answer: String?): Failure? = answer?.let { Failure(it.substringBefore('\t'), it.substringAfter('\t')) }
	}
}
