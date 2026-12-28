package app.syncette

import android.accessibilityservice.AccessibilityService
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.os.Handler
import android.os.Looper
import android.provider.Settings.Secure
import android.view.accessibility.AccessibilityEvent

/** While Android switches screens, another app can show up for a moment. */
private const val SURE_AFTER_MS = 1000L

/** Whether the user turned on [WatcherService] in Android's settings. */
fun Context.isWatching(): Boolean {
	val on = Secure.getString(contentResolver, Secure.ENABLED_ACCESSIBILITY_SERVICES).orEmpty()
	return on.split(":").any { ComponentName.unflattenFromString(it) == ComponentName(this, WatcherService::class.java) }
}

/**
 * Notices when one of the chosen apps opens and closes. Android keeps this running, and starts it again if needed.
 * If the user chose to sync whenever the phone is unlocked, [Connection] ignores what this says.
 */
class WatcherService : AccessibilityService() {
	private val front = Front()
	private val main = Handler(Looper.getMainLooper())
	private var isOpen = false
	private val close = Runnable {
		isOpen = false
		syncette.sync.closed(Trigger.APP)
	}

	private val unlocking = Unlocking(this) { isUnlocked ->
		if (isUnlocked) front.unlocked() else front.screenOff()
		update()
	}

	override fun onServiceConnected() {
		unlocking.start()
		// Nothing says whether one of the apps is open already.
		if (syncette.settings.trigger == Trigger.APP) syncette.sync.syncNow()
	}

	override fun onAccessibilityEvent(event: AccessibilityEvent) {
		val shown = event.packageName?.toString() ?: return
		val keyboard = Secure.getString(contentResolver, Secure.DEFAULT_INPUT_METHOD)?.substringBefore("/")
		front.windowChanged(shown, setOfNotNull("android", "com.android.systemui", keyboard))
		update()
	}

	override fun onInterrupt() {}

	override fun onUnbind(intent: Intent?): Boolean {
		unlocking.stop()
		main.removeCallbacks(close)
		syncette.sync.closed(Trigger.APP)
		return false
	}

	private fun update() {
		if (front.isOpen(syncette.settings.apps)) {
			main.removeCallbacks(close)
			if (!isOpen) syncette.sync.opened(Trigger.APP)
			isOpen = true
		} else if (isOpen && !main.hasCallbacks(close)) {
			main.postDelayed(close, SURE_AFTER_MS)
		}
	}
}
