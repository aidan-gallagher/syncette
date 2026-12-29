# Working on Syncette

Every device keeps all the files, and merges its edits with those of others. The server keeps the latest version of each file, [encrypted](docs/encryption.md), and tells the other devices about it.

```mermaid
flowchart LR
    L[Laptop: syncette command] <-->|HTTP and WebSocket| W[Worker + one Durable Object per vault]
    P[Phone: Android app] <-->|HTTP and WebSocket| W
    W <-->|Encrypted contents of files| R[R2 bucket]
```

| Folder | What it is |
|---|---|
| `src/` | The server: a Worker, the `FileVault` Durable Object for each vault, and one `Owner` for the server itself. `pages.ts` has its web pages. `protocol.ts` describes the requests |
| `engine/` | What the laptop and the phone share, in Rust. `sync.rs` has the main rules, `merge.rs` merges two versions of a file, and `crypt.rs` encrypts |
| `cli/` | The `syncette` command, in Rust |
| `android/` | [The Android app](android/README.md): screens in Kotlin in `app/`, and the calls into the engine in `native/` |
| `tests/` | Tests of the server, and of the real command against the real server, running locally. `tests/bin/` stands in for systemd. `tests/crypt.ts` is a second implementation of the encryption |
| `docs/` | How each part works, and what is planned |
| `site/` | The website, built with [Astro](https://astro.build). It is a separate Worker. To work on it, run `npm install` and `npm run dev` in that folder |

## Test it

You need Node.js 22.18 or later, and the current version of [Rust](https://rustup.rs).

```bash
npm install
npm run typecheck
npm test                  # the server
npm run test:client       # the command against the server, about a minute
cargo test --workspace    # merging, encryption, ignore rules and files
RANDOM_RUNS=10 npx vitest run random   # three folders where anything happens at any time. Run it after changing how files sync
```

To try the server yourself, copy `.dev.vars.example` to `.dev.vars`, set a password in it, and run `npm run dev`.

Files on servers are in [one format](docs/encryption.md#the-format). If you change it, change `tests/crypt.ts` and the docs too, and think about the files that are already stored.

### On a phone

A phone's shared storage has its own rules for file names. `npm run test:phone` tests them, by running the `syncette` command itself on a phone or emulator. It needs:

- one phone or emulator that `adb` can see
- `ANDROID_HOME` set, and [what the app needs to build](android/README.md#what-you-need)
- the command, built for the phone

To build the command for the emulator, run this. For a real phone, replace `x86_64` with `aarch64`, and `X86_64` with `AARCH64`.

```bash
TOOLS=$ANDROID_HOME/ndk/30.0.16248370/toolchains/llvm/prebuilt/linux-x86_64/bin
export CC_x86_64_linux_android=$TOOLS/x86_64-linux-android30-clang
export AR_x86_64_linux_android=$TOOLS/llvm-ar
export CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER=$CC_x86_64_linux_android
cargo build --package syncette --target x86_64-linux-android
npm run test:phone
```

The app's own tests are in [its README](android/README.md#build-and-install).

### Encrypted connections

The local server has no encrypted connections. After changing `engine/src/live.rs` or `engine/src/server.rs`, also try `syncette watch` with a server that is online. Try the Android app too, on a network that does not replace certificates, as some company networks do.

## Release it

- **Server:** push to `main`. Cloudflare then runs the type checks and server tests, and deploys if they pass. It skips changes that only touch the website, the clients or the docs. To deploy by hand, run `npm run deploy`.
- **Website:** `npm run deploy:site`. Its download buttons point at the newest release on GitHub.
- **Command and Android app:** publish a release on GitHub, as below.

### Publish a release

1. Set the new version in `Cargo.toml` (run `cargo check`, so that `Cargo.lock` follows) and in `versionName` in `android/app/build.gradle.kts`. Raise `versionCode` by one too.
2. Commit and push that to `main`.
3. Tag it and push the tag:

   ```bash
   git tag v1.2.3
   git push origin v1.2.3
   ```

[GitHub Actions](.github/workflows/release.yml) then runs the tests, builds `syncette.deb` and `syncette.apk`, and publishes them. After installing a new `.deb`, run `syncette connect <folder>` again, which puts it to use.

#### The signing key

Releases of the Android app need these secrets in the repository's settings on GitHub:

| Secret | What it is |
|---|---|
| `ANDROID_KEYSTORE` | The keystore file, as base64: `base64 -w0 syncette.keystore` |
| `ANDROID_KEYSTORE_PASSWORD` | Its password |
| `ANDROID_KEY_ALIAS` | The name of the key in it, `syncette` below |

Create the keystore once, outside the repository:

```bash
keytool -genkeypair -keystore syncette.keystore -alias syncette -keyalg RSA -keysize 4096 -validity 10000 -dname "CN=Syncette"
```

**Back up the file and its password.** Android refuses an update that is signed with another key, so without them everyone has to uninstall the app to get a new version.
