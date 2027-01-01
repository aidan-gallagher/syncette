package app.syncette

import android.content.Context

/** Hears what the engine does, on the thread that called it. */
interface Listener {
	/** `kind` is connected, disconnected, finished, unfinished, problem or change. */
	fun onReport(kind: String, text: String)
}

/** The engine, in `android/native`. Calls that return a text say what went wrong, as a kind (offline, removed, logged_out or other), a tab, and an explanation. Those that are asked for something return it after the kind "ok" and a tab. */
object Native {
	init {
		System.loadLibrary("syncette")
	}

	/** Has to come before anything else. */
	external fun init(context: Context)

	external fun connect(folder: String, state: String, invite: String, device: String): String?

	/** Makes an invite for one more device. */
	external fun invite(folder: String, state: String): String

	/** Returns the server's address, and the IDs of the vault and of this device, with tabs in between. */
	external fun here(folder: String, state: String): String

	/** Returns the server's address and a token, with a tab in between. */
	external fun logIn(server: String, password: String): String

	/** Returns every vault with its devices, as JSON. */
	external fun vaults(server: String, token: String): String

	/** Returns an invite that starts a vault. */
	external fun newVault(server: String, token: String): String

	external fun disconnect(server: String, token: String, vault: String, device: String): String?

	external fun delete(server: String, token: String, vault: String): String?

	external fun leave(folder: String, state: String): String?

	external fun sync(folder: String, state: String, listener: Listener): String?

	/** Returns after `stop`, once the last changes are sent. */
	external fun watch(folder: String, state: String, lookEveryMs: Long, listener: Listener): String?

	/** Asks the `watch` with this state. Folders are watched at the same time. */
	external fun syncNow(state: String)

	external fun stop(state: String)
}

/** The kind of failure when Android does not let the app use the files. */
const val NO_ACCESS = "access"

/** Why a sync did not work. */
data class Failure(val kind: String, val text: String) {
	companion object {
		fun of(answer: String?): Failure? = answer?.let { Failure(it.substringBefore('\t'), it.substringAfter('\t')) }
	}
}

class Problem(val failure: Failure) : Exception(failure.text)

/** What was asked for, or why there is none. */
fun answered(answer: String): Result<String> =
	if (answer.startsWith("ok\t")) Result.success(answer.substringAfter('\t')) else Result.failure(Problem(Failure.of(answer)!!))

fun failureOf(problem: Throwable): Failure = (problem as? Problem)?.failure ?: Failure("other", problem.message.orEmpty())
