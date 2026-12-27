package app.notetide

import android.app.Application
import android.content.Context

class NotetideApp : Application() {
	lateinit var settings: Settings
	lateinit var sync: Sync

	override fun onCreate() {
		super.onCreate()
		Native.init(this)
		settings = Settings(this)
		sync = Sync(this, settings)
	}
}

val Context.notetide: NotetideApp get() = applicationContext as NotetideApp
