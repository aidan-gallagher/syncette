# Working on Syncette

| Folder | What it is |
|---|---|
| `src/` | The server, a Cloudflare Worker |
| `engine/` | The syncing, merging and encryption that the laptop and phone share, in Rust |
| `cli/` | The `syncette` command, in Rust |
| `android/` | The Android app: Kotlin in `app/`, and its calls into the engine in `native/` |
| `site/` | The website, a separate Worker. Everything for users is there |

## Test it

You need Node.js 22.18 or later, and [Rust](https://rustup.rs).

```bash
npm install
npm run typecheck
npm test                  # the server
npm run test:client       # the command against the server
cargo test --workspace    # the engine
RANDOM_RUNS=10 npx vitest run random   # run this after changing how files sync
```

To run the server, copy `.dev.vars.example` to `.dev.vars`, set a password in it, and run `npm run dev`. For the website, run `npm install` and `npm run dev` in `site/`.

The local server has no encrypted connections. After changing `engine/src/live.rs` or `engine/src/server.rs`, also try a server that is online.

### The Android app

You need JDK 21, and an Android SDK with `platforms;android-37.2` and `ndk;30.0.16248370`. In `android/`, run:

```bash
rustup target add aarch64-linux-android x86_64-linux-android
export JAVA_HOME=~/Android/jdk ANDROID_HOME=~/Android/Sdk
./gradlew :app:testDebugUnitTest :app:assembleRelease
$ANDROID_HOME/platform-tools/adb install -r app/build/outputs/apk/release/app-release.apk
```

Your build has your computer's debug key, so Android refuses to install it over a released app. Uninstall that first.

`npm run test:phone` tests the command on a phone or emulator that `adb` can see. Build the command for it first. For a real phone, replace `x86_64` with `aarch64`, and `X86_64` with `AARCH64`:

```bash
TOOLS=$ANDROID_HOME/ndk/30.0.16248370/toolchains/llvm/prebuilt/linux-x86_64/bin
export CC_x86_64_linux_android=$TOOLS/x86_64-linux-android30-clang
export AR_x86_64_linux_android=$TOOLS/llvm-ar
export CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER=$CC_x86_64_linux_android
cargo build --package syncette --target x86_64-linux-android
```

## Release it

- **Server:** push to `main`. Cloudflare then builds and deploys it. Do not run `npm run deploy` for this: it makes a second server, called `syncette`
- **Website:** `npm run deploy:site`
- **Command and Android app:** set the new version in `Cargo.toml` and `android/app/build.gradle.kts`, and raise `versionCode` there by one. Run `cargo check`, so that `Cargo.lock` follows. Push that to `main`, then push a tag such as `v1.2.3`. GitHub Actions tests, builds and publishes them. Each push to `main` is tested and built too, but not published: the files are under **Artifacts** on that run.

### The signing key

GitHub needs these secrets to sign the Android app:

| Secret | What it is |
|---|---|
| `ANDROID_KEYSTORE` | The keystore, from `base64 -w0 syncette.keystore` |
| `ANDROID_KEYSTORE_PASSWORD` | Its password |
| `ANDROID_KEY_ALIAS` | The name of the key in it |

**Back up the keystore and its password.** Android refuses an update that is signed with another key, so without them everyone has to uninstall the app to get a new version.
