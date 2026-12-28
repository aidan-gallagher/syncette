pluginManagement {
	repositories {
		google()
		mavenCentral()
	}
}
dependencyResolutionManagement {
	repositories {
		google()
		mavenCentral()
		// The part of Rust's certificate checks that is written in Kotlin. Only published here.
		exclusiveContent {
			forRepository {
				maven("https://raw.githubusercontent.com/rustls/rustls-platform-verifier/maven-archive/android-release-support/maven/")
			}
			filter { includeGroup("org.rustls") }
		}
	}
}
rootProject.name = "syncette"
include(":app")
