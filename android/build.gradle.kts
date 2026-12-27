buildscript {
	dependencies {
		// Newer than the one that comes with Android's plugin, because the screens need it.
		classpath("org.jetbrains.kotlin:kotlin-gradle-plugin:2.5.0")
	}
}
plugins {
	id("com.android.application") version "9.5.3" apply false
	id("org.jetbrains.kotlin.plugin.compose") version "2.5.0" apply false
}
