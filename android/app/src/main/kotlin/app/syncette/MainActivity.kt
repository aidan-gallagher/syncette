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

	override fun onCreate(savedInstanceState: Bundle?) {
		super.onCreate(savedInstanceState)
		SystemBarStyle.dark(TRANSPARENT).let { enableEdgeToEdge(it, it) }
		invite = savedInstanceState?.getString("invite") ?: intent.dataString.orEmpty()
		tab = Tab.entries[savedInstanceState?.getInt("tab") ?: 0]
		setContent {
			val status by syncette.sync.status.collectAsState()
			val server by syncette.server.status.collectAsState()
			// Android can put an app to sleep once it is out of sight, and a first sync can take minutes.
			if (status.isBusy) window.addFlags(FLAG_KEEP_SCREEN_ON) else window.clearFlags(FLAG_KEEP_SCREEN_ON)
			// An invite works only once.
			LaunchedEffect(status.folder) {
				if (status.folder != null) invite = ""
				UnlockedService.update(this@MainActivity)
			}
			SyncetteTheme {
				Sides(tab, { tab = it }) { side ->
					when {
						side == Tab.SERVER -> ServerScreen(syncette.server, server)
						status.folder == null -> SetUp(
							status, access, invite, { invite = it }, ::openFileAccess, server, syncette.server::logIn,
							connect = { folder -> syncette.sync.connect(folder, deviceName()) { Result.success(webInvite(invite)) } },
							start = { folder -> syncette.sync.connect(folder, deviceName(), syncette.server::newVault) },
						)
						else -> Home(status, access, syncette.settings, ::apps, ::choose, syncette.sync::syncNow, ::openAccessibility, ::openAppInfo, syncette.sync::invite, { syncette.sync.leave() })
					}
				}
			}
		}
	}

	override fun onNewIntent(intent: Intent) {
		super.onNewIntent(intent)
		intent.dataString?.let {
			invite = it
			tab = Tab.PHONE
		}
	}

	override fun onSaveInstanceState(outState: Bundle) {
		super.onSaveInstanceState(outState)
		outState.putString("invite", invite)
		outState.putInt("tab", tab.ordinal)
	}

	override fun onResume() {
		super.onResume()
		access = Access(Environment.isExternalStorageManager(), isWatching())
		// The user can stop it in Android's list of active apps.
		UnlockedService.update(this)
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
