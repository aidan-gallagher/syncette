<img src="site/public/logo.svg" alt="" width="96">

# Notetide

**Keep a folder of notes in sync, through a server you own.** Notetide works with [Obsidian](https://obsidian.md), and with any other editor that saves ordinary files.

- **Quick:** a note that you save on one device reaches the others in a second or two.
- **Works offline:** edit the same note on two devices, and Notetide merges both edits when you're back online.
- **Still your files:** notes stay as ordinary files on every device. Pictures, PDFs and other files up to 50 MB sync too.
- **Encrypted:** your devices encrypt notes and their names before they leave, so the server cannot read them. [What that protects, and what it does not](docs/encryption.md)
- **Your own server:** it runs in your Cloudflare account, and Notetide talks to nothing else.
- **Light:** the background program uses about 12 MB of memory, and next to no processor time while nothing changes.

| Part | State |
|---|---|
| Server | Works |
| Linux laptop | Works |
| Android phone | [Works](#android), first tried on a Pixel 9 |

Notetide is an early version, and no cryptographer has reviewed its encryption. Try it on test notes first, and keep a backup.

## Set it up

[The website](https://notetide-site.aidangallagher.workers.dev/setup/) has the same steps with pictures, commands that you can copy, and the Android app to download.

### Start the server

You need [Node.js](https://nodejs.org) 22.18 or later, and a Cloudflare account with [R2 turned on](https://dash.cloudflare.com/?to=/:account/r2/overview).

```bash
git clone https://github.com/aidan-gallagher/notetide
cd notetide
npm install
npm run deploy
```

The last command prints your server's address. **Connect your first folder straight away,** because the server accepts the first device that asks. After that, it only accepts devices that you invite.

### Install

The `notetide` command needs [Rust](https://rustup.rs). In the folder that you cloned, run:

```bash
cargo install --path cli
```

### Connect your first folder

```bash
notetide connect ~/notes https://notetide.<your subdomain>.workers.dev
```

This sends the files that are in the folder. From then on, the folder stays in sync in the background, also after you log in again.

**Save the recovery code that it shows,** in a password manager or on paper, and not in your notes. If you lose every device, only this code brings your notes back. Anyone who has it can read them. [More about the code](docs/encryption.md#the-recovery-code)

### Add another computer

1. Run `notetide add-device` on a computer that is connected. It shows a link, which works once, within ten minutes.
2. Install the `notetide` command on the other computer.
3. Run `notetide connect ~/notes '<link>'` there.

### Android

The app keeps a folder on your phone in sync. It needs a 64-bit phone with Android 11 or later.

1. Build the app, after [installing what it needs](android/README.md#what-you-need):

   ```bash
   cd android
   ./gradlew :app:assembleRelease
   ```

2. Install it. With the phone connected to the computer, run `adb install -r app/build/outputs/apk/release/app-release.apk`. Or send that file to the phone, and open it there.
3. Open **Notetide**, press **Allow**, and allow all files access.
4. Press **Choose**, and pick your notes folder. It has to be in the phone's shared storage, such as `Documents`, because Notetide cannot see Obsidian's private storage.
5. Run `notetide add-device` on your computer, and scan the QR code with the phone's camera. Press **Open the Notetide app** on the page, then **Connect**. You can also paste the link into the app.
The app now syncs whenever the phone is unlocked. Android shows a notification for this, which you can hide.

**To use less battery,** choose **Only while I use Obsidian** in the app. This takes a few more steps:

1. Press **Open Accessibility**, and turn on **Notetide**.
2. If Android refuses, press **Open app info**, then the three dots at the top, then **Allow restricted settings**. Then do step 1 again.

To sync at any other time, press **Sync now** in the app, or the **Sync notes** tile in Android's quick settings. [How the app works](docs/android-app.md)

## Use it

| Command | What it does |
|---|---|
| `notetide connect <folder> <address or link>` | Keeps a folder in sync, from now on. To use a recovery code, leave out the address, and paste the code when it asks |
| `notetide disconnect <folder>` | Stops syncing a folder on this computer. Your notes stay in it |
| `notetide add-device` | Shows a code for a phone, or a link for a computer |
| `notetide remove-device <name>` | Cuts off a lost or old device |
| `notetide recovery-code` | Shows the code that brings your notes back if you lose every device |
| `notetide status` | Shows whether your folders are in sync, and which devices they are on |

If you have several folders, add the folder at the end of `add-device`, `remove-device` and `recovery-code`, or run them in that folder.

**In a script, or from an AI agent:** add `--json` to any command. [What it prints](docs/laptop-client.md#for-scripts-and-agents)

**Leave files out:** list them in a file called `.notetideignore` in the folder, with the same rules as `.gitignore`. That file syncs, so it counts on every device. Everything else syncs, hidden files too, except Notetide's own `.notetide` folder, links, and files larger than 50 MB.

Some hidden files are better left out:

```gitignore
# Which notes are open in Obsidian. It changes all the time, and differs on each device
.obsidian/workspace*.json
# Git repositories. Syncing one while Git uses it can damage the copies
.git/
# Vim's temporary files
.*.sw?
```

**Find a lost note:** Notetide moves files that another device deleted to `.notetide/trash` in the folder, and keeps them for 30 days.

**See what it did:** `journalctl --user -u 'notetide@*'`

**Let an AI agent edit your notes:** give the agent a folder of its own, and [sync before and after its work](docs/laptop-client.md#if-an-agent-and-you-edit-the-same-note).

## More

- [How the laptop client works](docs/laptop-client.md)
- [How the Android app works](docs/android-app.md)
- [How the server works](docs/server.md)
- [How encryption works](docs/encryption.md)
- [How to work on the code](CONTRIBUTING.md)

[MIT licence](LICENSE). Notetide is an independent project, not made or endorsed by Obsidian, Cloudflare or Google.
