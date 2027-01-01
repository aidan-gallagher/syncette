package app.syncette

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE
import android.os.Build

private const val CHANNEL = "unlocked"

/** Stays connected whenever the phone is unlocked, if the user chose that. While the phone is locked, it only waits. */
class UnlockedService : Service() {
	private val unlocking = Unlocking(this, ::changed)

	override fun onCreate() {
		super.onCreate()
		unlocking.start()
		changed(unlocking.isUnlocked())
	}

	override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
		try {
			if (Build.VERSION.SDK_INT >= 34) startForeground(1, notification(), FOREGROUND_SERVICE_TYPE_SPECIAL_USE) else startForeground(1, notification())
		} catch (_: IllegalStateException) {
			// Android does not allow it right now. Opening the app tries again.
			stopSelf()
			return START_NOT_STICKY
		}
		return START_STICKY
	}

	override fun onDestroy() {
		unlocking.stop()
		changed(false)
		super.onDestroy()
	}

	override fun onBind(intent: Intent?) = null

	private fun changed(isUnlocked: Boolean) = syncette.sync.run { if (isUnlocked) opened(Trigger.UNLOCK) else closed(Trigger.UNLOCK) }

	/** Android asks for one from an app that keeps running. The user can hide it. */
	private fun notification(): Notification {
		getSystemService(NotificationManager::class.java).createNotificationChannel(NotificationChannel(CHANNEL, "Syncing in the background", NotificationManager.IMPORTANCE_LOW))
		return Notification.Builder(this, CHANNEL)
			.setSmallIcon(R.drawable.sync)
			.setContentTitle("Files sync while the phone is unlocked")
			.setContentIntent(PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE))
			.setOngoing(true)
			.build()
	}

	companion object {
		/** Starts or stops it, to match what the user chose. */
		fun update(context: Context) {
			val service = Intent(context, UnlockedService::class.java)
			val settings = context.syncette.settings
			if (settings.folders.isEmpty() || settings.trigger != Trigger.UNLOCK) {
				context.stopService(service)
				return
			}
			try {
				context.startForegroundService(service)
			} catch (_: IllegalStateException) {
				// The app is not on the screen any more. Opening it tries again.
			}
		}
	}
}

/** Android stops the service when the phone restarts, and when the app is updated. */
class Restarted : BroadcastReceiver() {
	override fun onReceive(context: Context, intent: Intent) = UnlockedService.update(context)
}
