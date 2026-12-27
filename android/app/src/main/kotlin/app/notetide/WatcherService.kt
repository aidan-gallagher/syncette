package app.notetide

import android.accessibilityservice.AccessibilityService
import android.app.KeyguardManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.Handler
import android.os.Looper
import android.provider.Settings.Secure
import android.view.accessibility.AccessibilityEvent

/** While Android switches screens, another app can show up for a moment. */
private const val SURE_AFTER_MS = 1000L

/** Notices when one of the chosen apps opens and closes. Android keeps this running, and starts it again if needed. */
class WatcherService : AccessibilityService() {
	private val front = Front()
	private val main = Handler(Looper.getMainLooper())
	private var isOpen = false
	private val close = Runnable {
		isOpen = false
		notetide.sync.closed()
	}

	private val screen = object : BroadcastReceiver() {
		override fun onReceive(context: Context, intent: Intent) {
			when (intent.action) {
				Intent.ACTION_SCREEN_OFF -> front.screenOff()
				Intent.ACTION_USER_PRESENT -> front.unlocked()
				// A phone without a lock says nothing about unlocking.
				Intent.ACTION_SCREEN_ON -> if (!getSystemService(KeyguardManager::class.java).isKeyguardLocked) front.unlocked()
			}
			update()
		}
	}

	override fun onServiceConnected() {
		registerReceiver(screen, IntentFilter().apply {
			addAction(Intent.ACTION_SCREEN_OFF)
			addAction(Intent.ACTION_SCREEN_ON)
			addAction(Intent.ACTION_USER_PRESENT)
		})
		// Nothing says whether one of the apps is open already.
		notetide.sync.syncNow()
	}

	override fun onAccessibilityEvent(event: AccessibilityEvent) {
		val shown = event.packageName?.toString() ?: return
		val keyboard = Secure.getString(contentResolver, Secure.DEFAULT_INPUT_METHOD)?.substringBefore("/")
		front.windowChanged(shown, setOfNotNull("android", "com.android.systemui", keyboard))
		update()
	}

	override fun onInterrupt() {}

	override fun onUnbind(intent: Intent?): Boolean {
		unregisterReceiver(screen)
		main.removeCallbacks(close)
		notetide.sync.closed()
		return false
	}

	private fun update() {
		if (front.isOpen(notetide.settings.apps)) {
			main.removeCallbacks(close)
			if (!isOpen) notetide.sync.opened()
			isOpen = true
		} else if (isOpen && !main.hasCallbacks(close)) {
			main.postDelayed(close, SURE_AFTER_MS)
		}
	}
}
