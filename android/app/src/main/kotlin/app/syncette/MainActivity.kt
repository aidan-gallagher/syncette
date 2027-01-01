package app.syncette

import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color.TRANSPARENT
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.Settings.ACTION_ACCESSIBILITY_SETTINGS
import android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS
import android.provider.Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION
import android.provider.Settings.Global
import android.view.WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue

/** What Android lets the app do right now. */
data class Access(val files: Boolean, val watching: Boolean)

/** An app that the user can choose. */
data class Choice(val id: String, val name: String)

class MainActivity : ComponentActivity() {
	private var access by mutableStateOf(Access(files = false, watching = false))
	/** Scanned, pasted, or from the button on the server's page. */
	private var invite by mutableStateOf("")
	private var tab by mutableStateOf(Tab.PHONE)
	private var isAdding by mutableStateOf(false)

	override fun onCreate(savedInstanceState: Bundle?) {
		super.onCreate(savedInstanceState)
		SystemBarStyle.dark(TRANSPARENT).let { enableEdgeToEdge(it, it) }
		invite = savedInstanceState?.getString("invite") ?: intent.dataString.orEmpty()
		tab = Tab.entries[savedInstanceState?.getInt("tab") ?: 0]
		isAdding = savedInstanceState?.getBoolean("isAdding") ?: invite.isNotEmpty()
		setContent {
			val sync = syncette.sync
			val folders by sync.folders.collectAsState()
			val connecting by sync.connecting.collectAsState()
			val server by syncette.server.status.collectAsState()
			// Android can put an app to sleep once it is out of sight, and a first sync can take minutes.
			if (connecting.isBusy || folders.any { it.isBusy }) window.addFlags(FLAG_KEEP_SCREEN_ON) else window.clearFlags(FLAG_KEEP_SCREEN_ON)
			val ids = folders.map { it.id }
			var known by rememberSaveable { mutableStateOf(ids.joinToString()) }
			LaunchedEffect(ids) {
				// An invite works only once.
				if (ids.any { it !in known }) closeSetUp()
				known = ids.joinToString()
				UnlockedService.update(this@MainActivity)
			}
			SyncetteTheme {
				Sides(tab, { tab = it }) { side ->
					when {
						side == Tab.SERVER -> ServerScreen(syncette.server, server, access, ::openFileAccess, folders, connecting, ::startVault, sync::forgetFailure)
						folders.isEmpty() || isAdding -> SetUp(
							connecting, access, invite, { invite = it }, ::openFileAccess, server, syncette.server::logIn,
							connect = { folder -> webInvite(invite).let { sync.connect(folder, deviceName()) { Result.success(it) } } },
							start = ::startVault,
							forgetFailure = sync::forgetFailure,
							close = ::closeSetUp.takeIf { folders.isNotEmpty() },
						)
						else -> Home(folders, access, syncette.settings, ::apps, ::choose, sync::syncNow, ::openAccessibility, ::openAppInfo, sync::invite, { sync.leave(it.map(Status::id)) }) { isAdding = true }
					}
				}
			}
		}
	}

	override fun onNewIntent(intent: Intent) {
		super.onNewIntent(intent)
		intent.dataString?.let {
			invite = it
			isAdding = true
			tab = Tab.PHONE
		}
	}

	override fun onSaveInstanceState(outState: Bundle) {
		super.onSaveInstanceState(outState)
		outState.putString("invite", invite)
		outState.putInt("tab", tab.ordinal)
		outState.putBoolean("isAdding", isAdding)
	}

	override fun onResume() {
		super.onResume()
		access = Access(Environment.isExternalStorageManager(), isWatching())
		// The user can stop it in Android's list of active apps.
		UnlockedService.update(this)
	}

	private fun startVault(folder: String) = syncette.sync.connect(folder, deviceName(), syncette.server::newVault)

	private fun closeSetUp() {
		invite = ""
		isAdding = false
		syncette.sync.forgetFailure()
	}

	private fun choose(trigger: Trigger) {
		syncette.sync.choose(trigger)
		UnlockedService.update(this)
	}

	private fun openFileAccess() = startActivity(Intent(ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, thisApp()))
	private fun openAccessibility() = startActivity(Intent(ACTION_ACCESSIBILITY_SETTINGS))
	private fun openAppInfo() = startActivity(Intent(ACTION_APPLICATION_DETAILS_SETTINGS, thisApp()))
	private fun thisApp() = Uri.fromParts("package", packageName, null)

	private fun deviceName() = Global.getString(contentResolver, Global.DEVICE_NAME) ?: Build.MODEL

	/** Every app with an icon, apart from this one. */
	private fun apps(): List<Choice> =
		packageManager.queryIntentActivities(Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER), PackageManager.ResolveInfoFlags.of(0))
			.map { Choice(it.activityInfo.packageName, it.loadLabel(packageManager).toString()) }
			.filter { it.id != packageName }.distinctBy { it.id }.sortedBy { it.name.lowercase() }
}
