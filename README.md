<img src="site/public/logo.svg" alt="" width="96">

# Syncette

**Keep a folder in sync, through a server you own.** Syncette works with [Obsidian](https://obsidian.md), and with any other app that saves ordinary files.

- **Quick:** a file that you save on one device reaches the others in a second or two.
- **Works offline:** edit the same file on two devices, and Syncette merges both edits when you're back online.
- **Still your files:** they stay ordinary files on every device. Any type syncs, up to 50 MB each.
- **Encrypted:** your devices encrypt files and their names before they leave, so the server cannot read them. [What that protects, and what it does not](docs/encryption.md)
- **Your own server:** it runs in your Cloudflare account, and Syncette talks to nothing else.
- **Light:** the background program uses about 12 MB of memory, and next to no processor time while nothing changes.

| Part | State |
|---|---|
| Server | Works |
| Linux laptop | Works |
| Android phone | [Works](#android), first tried on a Pixel 9 |

Syncette is an early version, and no cryptographer has reviewed its encryption. Try it on test notes first, and keep a backup.

## Set it up

[The website](https://syncette-site.aidangallagher.workers.dev/setup/) has the same steps with pictures, commands that you can copy, and the Android app to download.

### Start the server

You need [Node.js](https://nodejs.org) 22.18 or later, and a Cloudflare account with [R2 turned on](https://dash.cloudflare.com/?to=/:account/r2/overview).

```bash
git clone https://github.com/aidan-gallagher/syncette
cd syncette
npm install
npm run deploy
```

The last command prints your server's address. **Connect your first folder straight away,** because the server accepts the first device that asks. After that, it only accepts devices that you invite.

### Install

On Debian or Ubuntu (64-bit Intel or AMD), download [syncette.deb](https://github.com/aidan-gallagher/syncette/releases/latest/download/syncette.deb) and install it:

```bash
sudo apt install ./syncette.deb
```

On other Linux computers, build it from source with [Rust](https://rustup.rs). In the folder that you cloned, run:

```bash
cargo install --path cli
```

### Connect your first folder

```bash
syncette connect ~/my-folder https://syncette.<your subdomain>.workers.dev
```

This sends the files that are in the folder. From then on, the folder stays in sync in the background, also after you log in again.

**Save the recovery code that it shows,** in a password manager or on paper, and not in the synced folder. If you lose every device, only this code brings your files back. Anyone who has it can read them. [More about the code](docs/encryption.md#the-recovery-code)

### Add another computer

1. Run `syncette add-device` on a computer that is connected. It shows a link, which works once, within ten minutes.
2. Install the `syncette` command on the other computer.
3. Run `syncette connect ~/my-folder '<link>'` there.

### Android

The app keeps a folder on your phone in sync. It needs a 64-bit phone with Android 11 or later.

1. On your phone, download [syncette.apk](https://github.com/aidan-gallagher/syncette/releases/latest/download/syncette.apk).
2. Open the file, and press **Install**. Android may first ask you to allow this. Or [build the app yourself](android/README.md#build-and-install).
3. Open **Syncette**, press **Allow**, and allow all files access.
4. Press **Choose**, and pick your folder. It has to be in the phone's shared storage, such as `Documents`, because Syncette cannot see Obsidian's private storage.
5. Run `syncette add-device` on your computer, and scan the QR code with the phone's camera. Press **Open the Syncette app** on the page, then **Connect**. You can also paste the link into the app.
The app now syncs whenever the phone is unlocked. Android shows a notification for this, which you can hide.

**To use less battery,** choose **Only while I use Obsidian** in the app. This takes a few more steps:

1. Press **Open Accessibility**, and turn on **Syncette**.
2. If Android refuses, press **Open app info**, then the three dots at the top, then **Allow restricted settings**. Then do step 1 again.

To sync at any other time, press **Sync now** in the app, or the **Sync files** tile in Android's quick settings. [How the app works](docs/android-app.md)

## Use it

| Command | What it does |
|---|---|
| `syncette connect <folder> <address or link>` | Keeps a folder in sync, from now on. To use a recovery code, leave out the address, and paste the code when it asks |
| `syncette disconnect <folder>` | Stops syncing a folder on this computer. Your files stay in it |
| `syncette add-device` | Shows a code for a phone, or a link for a computer |
| `syncette remove-device <name>` | Cuts off a lost or old device |
| `syncette recovery-code` | Shows the code that brings your files back if you lose every device |
| `syncette status` | Shows whether your folders are in sync, and which devices they are on |

If you have several folders, add the folder at the end of `add-device`, `remove-device` and `recovery-code`, or run them in that folder.

**In a script, or from an AI agent:** add `--json` to any command. [What it prints](docs/laptop-client.md#for-scripts-and-agents)

**Leave files out:** list them in a file called `.syncetteignore` in the folder, with the same rules as `.gitignore`. That file syncs, so it counts on every device. Everything else syncs, hidden files too, except Syncette's own `.syncette` folder, links, and files larger than 50 MB.

Some hidden files are better left out:

```gitignore
# Which notes are open in Obsidian. It changes all the time, and differs on each device
.obsidian/workspace*.json
# Git repositories. Syncing one while Git uses it can damage the copies
.git/
# Vim's temporary files
.*.sw?
```

**Find a lost file:** Syncette moves files that another device deleted to `.syncette/trash` in the folder, and keeps them for 30 days.

**See what it did:** `journalctl --user -u 'syncette@*'`

**Let an AI agent edit your files:** give the agent a folder of its own, and [sync before and after its work](docs/laptop-client.md#if-an-agent-and-you-edit-the-same-file).

## More

- [How the laptop client works](docs/laptop-client.md)
- [How the Android app works](docs/android-app.md)
- [How the server works](docs/server.md)
- [How encryption works](docs/encryption.md)
- [How to work on the code](CONTRIBUTING.md)

[MIT licence](LICENSE). Syncette is an independent project, not made or endorsed by Obsidian, Cloudflare or Google.
