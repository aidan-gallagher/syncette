# The Android app

This folder builds the app. [The main README](../README.md#android) explains how to set it up, and [how the app works](../docs/android-app.md) explains the design.

| Folder | What is in it |
|---|---|
| `app/` | Kotlin: the screens, the permissions, and noticing Obsidian |
| `native/` | Rust: the few functions that Kotlin calls to use [the engine](../engine) |

## What you need

- A Linux computer
- JDK 21
- An Android SDK with `platforms;android-37.2` and `ndk;30.0.16248370`
- [Rust](https://rustup.rs), with the targets for phones and the emulator:

```bash
rustup target add aarch64-linux-android x86_64-linux-android
```

## Build and install

Run these in this folder, with your own paths to the JDK and SDK:

```bash
export JAVA_HOME=~/Android/jdk ANDROID_HOME=~/Android/Sdk
./gradlew :app:testDebugUnitTest :app:assembleRelease
$ANDROID_HOME/platform-tools/adb install -r app/build/outputs/apk/release/app-release.apk
```

Your own build is signed with your computer's debug key. Android only accepts an update that is signed with the same key, so build updates on the same computer. It also refuses to install your build over [a release from GitHub](../CONTRIBUTING.md#the-signing-key), or the other way round: uninstall the app first.

To sign with another key, set `SYNCETTE_KEYSTORE` to the full path of the keystore, and `ANDROID_KEYSTORE_PASSWORD` and `ANDROID_KEY_ALIAS`.

## See its log

With the app open on a connected phone:

```bash
$ANDROID_HOME/platform-tools/adb logcat --pid=$($ANDROID_HOME/platform-tools/adb shell pidof -s app.syncette)
```

The app writes no log messages of its own, so use this to find crashes. To see what synced, look under **Recent** in the app.
