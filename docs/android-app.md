# How the Android app works

**In short:** a small app keeps a folder on an Android phone in sync. It syncs whenever the phone is unlocked or, if you prefer, only while Obsidian is open. It also syncs when you press **Sync now**. It uses the same Rust engine as [the laptop client](laptop-client.md). [The README](../README.md#android) explains how to set it up.

The app works on a Pixel 9 and in the emulator. [What is tested](#what-is-tested) lists what is not known yet.

**In scope:** the app, and what is different about the engine on a phone.

**Out of scope:** reading or editing files in the app, and iPhones.

## Decisions

| Decision | Reason |
|---|---|
| The app only syncs. | You read and edit in Obsidian, or any other app that opens files. |
| The app syncs whenever the phone is unlocked, unless you choose otherwise. | This works without more setup, and files are usually current before you open them. |
| You can choose to sync only while Obsidian is open. | This uses less battery, but needs the accessibility permission, which takes a few steps to turn on. |
| The app never stays connected while the phone is locked. | It would have to keep the phone awake, for files that nobody is looking at. |
| The screens are in Kotlin, and the syncing is in Rust. | Android offers its features to Kotlin. One engine means the laptop and phone merge edits in the same way. |
| Kotlin calls Rust through a small hand-written layer, not [UniFFI](https://github.com/mozilla/uniffi-rs). | Kotlin needs only eight functions, so generating the code is not worth it. |
| The app is not on Google Play. | Play is strict about the permissions that the app needs. |
| The app needs Android 11 or later. | That version introduced the "all files access" permission. |

## How it works

_Kotlin decides when to sync, and Rust does the syncing._

```mermaid
flowchart LR
    O[Obsidian] <-->|Files| F[Folder]
    subgraph App
        K["Kotlin: screens, permissions, noticing Obsidian"] -->|"JNI (Java Native Interface)"| R["Rust: the sync engine"]
    end
    F <--> R
    R <-->|WebSocket and HTTP| S[Your server]
    classDef focus stroke:#f66,stroke-width:3px
    class R focus
```

The layer between Kotlin and Rust is in `android/native`. It can connect a folder, make an invite, leave, sync once, stay connected, sync now and stop, and the engine reports back what it does.

The app uses [the server](server.md) in the same way as the laptop. It reads an invite's QR code with the camera itself, so [the invite never goes through a web page](encryption.md#invites-in-a-browser). **Add a device** in the app shows an invite for another phone or computer.

If you open an invite in the phone's browser, the server's page shows a button with a `syncette://` address, which opens the app.

## When it syncs

You choose one of two options in the app:

| Option | Connected | Needs | Costs |
|---|---|---|---|
| Whenever the phone is unlocked | From unlocking until the screen turns off | Nothing more | More battery, and a notification that you can hide |
| Only while you use Obsidian, or other apps that you choose | While one of those apps is open | The accessibility permission | The least battery |

The first option is the default. A phone that already had the accessibility permission before the app offered a choice keeps the second. **Sync now** works with both.

### Only while you use Obsidian

_Opening Obsidian connects the app, and leaving Obsidian sends your last edits before the app disconnects._

```mermaid
stateDiagram-v2
    Idle --> Connected: You open Obsidian
    Connected --> Connected: Changes go both ways
    Connected --> Finishing: You leave Obsidian, or the screen turns off
    Finishing --> Connected: You come back
    Finishing --> Idle: Last edits are sent
    Idle --> Idle: Sync now
    classDef focus stroke:#f66,stroke-width:3px
    class Connected focus
```

- **When you open Obsidian,** the app connects and fetches changes. Obsidian may show old text for about a second.
- **While Obsidian stays open,** other devices' edits arrive as they are made. The app looks for your edits every 3 seconds, because Android does not reliably say when another app saves a file.
- **When you leave Obsidian,** the app waits a few seconds for Obsidian to save, sends your edits, and disconnects. It keeps the phone awake for this, for at most a minute.
- **When Android starts the accessibility service,** for example after a restart, the app syncs once. It cannot tell whether Obsidian is already open.
- **When you press Sync now,** the app syncs once. The button is in the app and in Android's quick settings.
- **When the phone is offline,** your edits wait in the folder until the next sync.

Another app can show up for a moment while Android switches screens, so leaving only counts after a second. The keyboard and the notification shade appear on top of Obsidian, and do not count as leaving it.

You choose which apps count, so another editor can take Obsidian's place.

### Whenever the phone is unlocked

- **When you unlock the phone,** the app connects and fetches changes. Turning on the screen is not enough, unless the phone has no lock.
- **While the phone is unlocked,** changes go both ways, whichever app you use. The app looks for your edits every 3 seconds, as with the other option.
- **When the screen turns off,** the app sends your last edits and disconnects, in the same way as when you leave Obsidian.
- **When the phone restarts, or the app is updated,** the app starts again by itself. After a restart, it waits until you unlock the phone.
- **When you stop the app** in Android's list of active apps, or with **Force stop**, it stays off until you open it.

Android only lets an app keep running like this as a foreground service, which has a notification. If you do not allow the notification, or hide it, syncing goes on. The service has the type `specialUse`, because Android stops the type `dataSync` after six hours a day, and does not let it start after a restart.

The accessibility service can still be on with this option, but the app then ignores what it says. You can turn it off.

## Keeping files safe

The [rules of the laptop client](laptop-client.md#keeping-files-safe) apply on a phone too, because the engine is the same. A phone adds these:

- **Keep the records private.** Other apps can read the phone's shared storage, so the device's token, the vault's key and the sync records are in the app's private storage. The trash stays in `.syncette/` in the folder.
- **Leave out names that the phone cannot hold.** Shared storage refuses characters such as `" * : < > ? |`, and treats `Notes.md` and `notes.md` as one file. The app lists a file that it leaves out, and never treats that file as deleted.
- **Never sync without permission.** Without all files access, Android can hide files instead of refusing them, which looks as if they were deleted. The app checks the permission before each sync.
- **Stop at any moment.** Android can end the app without warning. The next sync compares again and carries on.
- **Sync only once at a time.** Android's shared storage has no file locks, so the app does this itself.
- **Back nothing up.** A backup of the app would hold the token and the key, which give access to your files.

The engine checks the server's certificate in Android's way, so certificates that you added to the phone count too. Android also fetches the public list of revoked certificates. If it cannot, the app says that the certificate is revoked, and tries again later.

## Permissions

| Permission | What it is for | Without it |
|---|---|---|
| All files access | Reads and writes the folder | The app cannot sync |
| Accessibility | Tells the app which app is in front | The app can only sync whenever the phone is unlocked |
| Camera | Scans an invite. Android asks for it when you press **Scan an invite** | You paste the invite instead |
| Notifications | Shows that the app keeps running, if it syncs whenever the phone is unlocked | Syncing works, without the notification |

With the accessibility permission, the app asks Android only for the name of the app in front. It does not ask to read what is on the screen.

Android blocks the accessibility permission for apps from outside a store, until you choose **Allow restricted settings** in the app's info screen. The app explains this step.

If you press **Force stop** in the app's info screen, Android also turns the accessibility permission off.

## What is tested

The emulator ran Android 17 and Obsidian 1.16.2. The times are for the release build with a server that is online.

| What | In the emulator | On a phone |
|---|---|---|
| Noticing that Obsidian opened | 24 out of 24 times | To confirm over several days |
| A file changed elsewhere, after you open Obsidian | Arrives in about 1.5 seconds | To confirm that Obsidian shows it the same way |
| A computer's edit, while Obsidian is open | Arrives in about 1 second | To confirm |
| An edit in Obsidian | Reaches the computer in about 3.5 seconds | To confirm |
| An edit just before you leave Obsidian | Sent within 4 seconds | To confirm |
| An edit just before the screen turns off | Sent after 2 seconds | To confirm |
| An edit made and left with no network | Sent the next time Obsidian opens | To confirm |
| Android ends the app, or the phone restarts | The app recovers, without being opened | To confirm |
| Work while Obsidian is open | About 1% of one processor core, and 56 MB of memory, with 1,500 notes | To measure the battery use |
| Unlocking the phone, if the app syncs then | Connects, and a file changed while it was locked arrives in about 1 second | To confirm |
| Turning the screen on without unlocking | Stays disconnected | To confirm |
| Restarting the phone, updating the app, or Android ending it, with that choice | The app connects again, without being opened | To confirm |
| Changing the choice while connected | Only the new choice counts | To confirm |
| Work whenever the phone is unlocked | About 0.5% of one processor core with 1,500 notes, and none while locked | To measure the battery use |
| Fetching 1,500 small notes | 16 seconds | To measure with a real vault |

**If the app misses too many openings on a phone,** choose to sync whenever the phone is unlocked.

Until a phone has confirmed these results, use the app with a test folder.

## Installing and sharing

| Who | How |
|---|---|
| You | Build the app, and install it [as the README shows](../README.md#android). No registration needed. |
| You and friends | Google's free hobbyist account, for up to 50 devices |
| Anyone | Google's full account, with ID and a one-off $25. The app can then be on GitHub. |

Google is [extending its registration rules worldwide during 2027](https://developer.android.com/developer-verification), so an app that is not registered will become harder to install.

**Back up the app's signing key from the first release.** Android only accepts updates signed with the same key, and Google needs the key to register the app. Releases are signed with that key, and [your own builds](../android/README.md#build-and-install) with your computer's debug key.

## Later

- **A sync every so often in the background** could help if files are often old when you open them.
