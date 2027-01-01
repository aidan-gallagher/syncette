package app.syncette

import android.content.Context
import android.os.Handler
import android.os.Looper
import androidx.core.content.edit
import java.util.concurrent.Executors
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import org.json.JSONArray
import org.json.JSONObject

/** Works until the server's password changes. */
data class Login(val server: String, val token: String)

/** A device as the server knows it. Times are in milliseconds since 1970. */
data class Device(
	val id: String,
	val name: String,
	/** What it looks like: phone, laptop, desktop or server. */
	val kind: String? = null,
	val isOnline: Boolean = false,
	/** Whether it has everything, by its own account. */
	val isComplete: Boolean? = null,
	/** Some of its files cannot sync. */
	val isStuck: Boolean = false,
	val synced: Long? = null,
	val seen: Long? = null,
	/** Which folder of this phone it is, if it is this phone. */
	val folder: String? = null,
) {
	val isThis get() = folder != null
}

data class VaultInfo(val id: String, val name: String, val devices: List<Device>, val bytes: Long)

data class ServerStatus(
	/** The server to log in to, or that this phone is logged in to. */
	val address: String = "",
	val isLoggedIn: Boolean = false,
	val isBusy: Boolean = false,
	/** Nothing until the server has said. */
	val vaults: List<VaultInfo>? = null,
	val failure: Failure? = null,
)

/** What the owner of the server can do from here. Syncing does not need it. Call it on the main thread. */
class Server(context: Context, private val sync: Sync) {
	private val saved = context.getSharedPreferences("server", Context.MODE_PRIVATE)
	private val worker = Executors.newSingleThreadExecutor()
	private val main = Handler(Looper.getMainLooper())
	private var login = saved.getString("token", null)?.let { Login(saved.getString("address", null).orEmpty(), it) }

	private val mutableStatus = MutableStateFlow(ServerStatus(saved.getString("address", null).orEmpty(), login != null))
	val status: StateFlow<ServerStatus> = mutableStatus.asStateFlow()

	fun logIn(address: String, password: String) {
		mutableStatus.update { it.copy(address = address, isBusy = true, failure = null) }
		worker.execute {
			val answer = answered(Native.logIn(address.trim(), password))
			main.post {
				answer.onSuccess {
					val (server, token) = it.split('\t')
					login = Login(server, token)
					saved.edit { putString("address", server).putString("token", token) }
					mutableStatus.value = ServerStatus(server, isLoggedIn = true)
					refresh()
				}.onFailure { problem -> mutableStatus.update { it.copy(isBusy = false, failure = failureOf(problem)) } }
			}
		}
	}

	/** The address stays, for the next time. */
	fun logOut(why: Failure? = null) {
		login = null
		saved.edit { remove("token") }
		mutableStatus.update { ServerStatus(it.address, failure = why) }
	}

	/** Gets the vaults. Without a login, this only looks up which server this phone syncs with. */
	fun refresh() {
		val login = login
		worker.execute {
			val here = sync.here()
			if (login == null) {
				main.post { mutableStatus.update { if (it.address.isEmpty() && here.isNotEmpty()) it.copy(address = here.first().server) else it } }
				return@execute
			}
			val answer = answered(Native.vaults(login.server, login.token)).map { vaultsIn(it, here) }
			main.post {
				if (login != this.login) return@post
				answer.onSuccess { vaults -> mutableStatus.update { it.copy(vaults = vaults, failure = null) } }.onFailure { failed(failureOf(it)) }
			}
		}
	}

	/** Makes an invite that starts a vault. Takes a moment, so not on the main thread. */
	fun newVault(): Result<String> {
		val login = login ?: return Result.failure(Problem(LoggedOut))
		return answered(Native.newVault(login.server, login.token)).onFailure { problem ->
			main.post { if (failureOf(problem).kind == LoggedOut.kind) failed(failureOf(problem)) }
		}
	}

	fun disconnect(vault: VaultInfo, device: Device) {
		if (device.folder != null) sync.leave(listOf(device.folder), ::refresh) else change { Native.disconnect(it.server, it.token, vault.id, device.id) }
	}

	/** This phone then has nothing to sync with, so it forgets the vault too. */
	fun delete(vault: VaultInfo) = change({
		sync.leave(vault.devices.mapNotNull { it.folder }, ::refresh)
		refresh()
	}) { Native.delete(it.server, it.token, vault.id) }

	private fun change(then: () -> Unit = ::refresh, work: (Login) -> String?) {
		val login = login ?: return
		mutableStatus.update { it.copy(isBusy = true, failure = null) }
		worker.execute {
			val failure = Failure.of(work(login))
			main.post {
				mutableStatus.update { it.copy(isBusy = false) }
				if (failure == null) then() else failed(failure)
			}
		}
	}

	private fun failed(failure: Failure) = if (failure.kind == LoggedOut.kind) logOut(LoggedOut) else mutableStatus.update { it.copy(failure = failure) }
}

private val LoggedOut = Failure("logged_out", "The server's password changed. Log in again.")

private fun vaultsIn(json: String, here: List<Here>): List<VaultInfo> = JSONArray(json).objects().map { vault ->
	val devices = vault.getJSONArray("devices").objects().map {
		Device(
			it.getString("id"), it.getString("name"), it.text("kind"), it.getBoolean("online"),
			if (it.isNull("complete")) null else it.getBoolean("complete"), it.getBoolean("stuck"), it.time("synced"), it.time("seen"),
			folder = here.find { here -> here.vault == vault.getString("id") && here.device == it.getString("id") }?.folder,
		)
	}
	VaultInfo(vault.getString("id"), vault.text("name") ?: "Unnamed vault", devices, vault.getLong("bytes"))
}

private fun JSONArray.objects(): List<JSONObject> = (0 until length()).map(::getJSONObject)
private fun JSONObject.text(name: String): String? = if (isNull(name)) null else getString(name)
private fun JSONObject.time(name: String): Long? = if (isNull(name)) null else getLong(name)
