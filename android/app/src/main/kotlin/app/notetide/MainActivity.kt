package app.notetide

import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.Settings.ACTION_ACCESSIBILITY_SETTINGS
import android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS
import android.provider.Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION
import android.provider.Settings.Global
import android.provider.Settings.Secure
import android.view.WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON
import androidx.activity.ComponentActivity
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
	/** From the pairing page. */
	private var link by mutableStateOf("")

	override fun onCreate(savedInstanceState: Bundle?) {
		super.onCreate(savedInstanceState)
		enableEdgeToEdge()
		link = savedInstanceState?.getString("link") ?: intent.dataString.orEmpty()
		setContent {
			val status by notetide.sync.status.collectAsState()
			// Android can put an app to sleep once it is out of sight, and a first sync can take minutes.
			if (status.isBusy) window.addFlags(FLAG_KEEP_SCREEN_ON) else window.clearFlags(FLAG_KEEP_SCREEN_ON)
			// A link works only once.
			LaunchedEffect(status.folder) {
				if (status.folder != null) link = ""
				UnlockedService.update(this@MainActivity)
			}
			NotetideTheme {
				if (status.folder == null) SetUp(status, access, link, { link = it }, ::openFileAccess, { notetide.sync.pair(it, link, deviceName()) })
				else Home(status, access, notetide.settings, ::apps, ::choose, notetide.sync::syncNow, ::openAccessibility, ::openAppInfo, notetide.sync::leave)
			}
		}
	}

	override fun onNewIntent(intent: Intent) {
		super.onNewIntent(intent)
		intent.dataString?.let { link = it }
	}

	override fun onSaveInstanceState(outState: Bundle) {
		super.onSaveInstanceState(outState)
		outState.putString("link", link)
	}

	override fun onResume() {
		super.onResume()
		access = Access(Environment.isExternalStorageManager(), isWatching())
		// The user can stop it in Android's list of active apps.
		UnlockedService.update(this)
	}

	private fun choose(trigger: Trigger) {
		notetide.sync.choose(trigger)
		UnlockedService.update(this)
	}

	private fun isWatching(): Boolean {
		val on = Secure.getString(contentResolver, Secure.ENABLED_ACCESSIBILITY_SERVICES).orEmpty()
		return on.split(":").any { ComponentName.unflattenFromString(it) == ComponentName(this, WatcherService::class.java) }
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
