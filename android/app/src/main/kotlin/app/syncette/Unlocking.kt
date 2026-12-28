package app.syncette

import android.app.KeyguardManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.PowerManager

/** Notices when the user unlocks the phone, and when the screen turns off. */
class Unlocking(private val context: Context, private val changed: (isUnlocked: Boolean) -> Unit) : BroadcastReceiver() {
	// Not before it is needed, because a service cannot ask for this while it is being made.
	private val keyguard by lazy { context.getSystemService(KeyguardManager::class.java) }

	fun isUnlocked() = context.getSystemService(PowerManager::class.java).isInteractive && !keyguard.isKeyguardLocked

	fun start() {
		context.registerReceiver(this, IntentFilter().apply {
			addAction(Intent.ACTION_SCREEN_OFF)
			addAction(Intent.ACTION_SCREEN_ON)
			addAction(Intent.ACTION_USER_PRESENT)
		})
	}

	fun stop() = context.unregisterReceiver(this)

	override fun onReceive(context: Context, intent: Intent) {
		when (intent.action) {
			Intent.ACTION_SCREEN_OFF -> changed(false)
			Intent.ACTION_USER_PRESENT -> changed(true)
			// A phone without a lock says nothing about unlocking.
			Intent.ACTION_SCREEN_ON -> if (!keyguard.isKeyguardLocked) changed(true)
		}
	}
}
