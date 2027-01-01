plugins {
	id("com.android.application")
	id("org.jetbrains.kotlin.plugin.compose")
}

android {
	namespace = "app.syncette"
	compileSdk {
		version = release(37) { minorApiLevel = 2 }
	}
	ndkVersion = "30.0.16248370"
	defaultConfig {
		applicationId = "app.syncette"
		minSdk = 30
		targetSdk = 37
		versionCode = 11
		versionName = "0.10.5"
	}
	// The key that releases are signed with. It is kept for good, and is not in the repository.
	val keystore = providers.environmentVariable("SYNCETTE_KEYSTORE").orNull?.takeIf { it.isNotEmpty() }
	if (keystore != null) {
		signingConfigs.create("release") {
			storeFile = file(keystore)
			storePassword = providers.environmentVariable("ANDROID_KEYSTORE_PASSWORD").get()
			keyAlias = providers.environmentVariable("ANDROID_KEY_ALIAS").get()
			keyPassword = storePassword
		}
	}
	buildTypes {
		release {
			isMinifyEnabled = true
			isShrinkResources = true
			proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "keep.pro")
			// Without that key, the debug key is good enough to install it yourself.
			signingConfig = signingConfigs.getByName(if (keystore != null) "release" else "debug")
		}
	}
	buildFeatures.compose = true
}

/** Phones, and the emulator. */
val abis = mapOf("arm64-v8a" to "aarch64-linux-android", "x86_64" to "x86_64-linux-android")

/** Compiles the engine with Cargo, which knows by itself what changed. */
abstract class BuildEngine @Inject constructor(private val runner: ExecOperations) : DefaultTask() {
	@get:Input abstract val targets: MapProperty<String, String>
	@get:Input abstract val release: Property<Boolean>
	@get:Input abstract val minSdk: Property<Int>
	@get:Internal abstract val tools: DirectoryProperty
	@get:Internal abstract val workspace: DirectoryProperty
	@get:OutputDirectory abstract val output: DirectoryProperty

	@TaskAction
	fun build() = targets.get().forEach { (abi, target) ->
		val name = target.replace('-', '_')
		val clang = tools.file("$target${minSdk.get()}-clang").get().asFile.path
		runner.exec {
			workingDir(workspace)
			environment("CC_$name", clang)
			environment("CXX_$name", "$clang++")
			environment("AR_$name", tools.file("llvm-ar").get().asFile.path)
			environment("CARGO_TARGET_${name.uppercase()}_LINKER", clang)
			commandLine(listOf("cargo", "build", "--quiet", "--package", "syncette-android", "--target", target) + if (release.get()) listOf("--release") else listOf())
		}
		val library = workspace.file("target/$target/${if (release.get()) "release" else "debug"}/libsyncette.so").get().asFile
		library.copyTo(output.file("$abi/libsyncette.so").get().asFile, overwrite = true)
	}
}

androidComponents.onVariants { variant ->
	val engine = tasks.register<BuildEngine>("build${variant.name.replaceFirstChar(Char::uppercase)}Engine") {
		targets = abis
		release = variant.buildType == "release"
		minSdk = variant.minSdk.apiLevel
		tools = androidComponents.sdkComponents.ndkDirectory.map { it.dir("toolchains/llvm/prebuilt/linux-x86_64/bin") }
		workspace = rootProject.layout.projectDirectory.dir("..")
		outputs.upToDateWhen { false }
	}
	variant.sources.jniLibs?.addGeneratedSourceDirectory(engine, BuildEngine::output)
}

val cargoLock = providers.fileContents(rootProject.layout.projectDirectory.file("../Cargo.lock")).asText.get()
val verifierVersion = Regex("""name = "rustls-platform-verifier-android"\nversion = "(.+)"""").find(cargoLock)!!.groupValues[1]

dependencies {
	implementation(platform("androidx.compose:compose-bom:2026.12.00"))
	implementation("androidx.compose.material3:material3")
	implementation("androidx.activity:activity-compose:1.13.1")
	implementation("org.rustls:rustls-platform-verifier:$verifierVersion")
	// Scans and draws QR codes, on phones without Google's services too.
	implementation("com.journeyapps:zxing-android-embedded:4.3.0")
	testImplementation("junit:junit:4.13.2")
}
