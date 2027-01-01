package app.syncette

import android.app.Application
import android.content.Context

class SyncetteApp : Application() {
	lateinit var settings: Settings
	lateinit var sync: Sync
	lateinit var server: Server

	override fun onCreate() {
		super.onCreate()
		Native.init(this)
		settings = Settings(this)
		settings.keepOldWay(isWatching())
		sync = Sync(this, settings)
		server = Server(this, sync)
	}
}

val Context.syncette: SyncetteApp get() = applicationContext as SyncetteApp
