<img src="site/public/logo.svg" alt="" width="96">

# Notetide

**Keep a folder of notes in sync, through a server you own.** Notetide works with [Obsidian](https://obsidian.md), and with any other editor that saves ordinary files.

- **Quick:** a note that you save on one device reaches the others in a second or two.
- **Works offline:** edit the same note on two devices, and Notetide merges both edits when you're back online.
- **Still your files:** notes stay as ordinary files on every device. Pictures, PDFs and other files up to 50 MB sync too.
- **Your own server:** it runs in your Cloudflare account, and Notetide talks to nothing else.
- **Light:** the background program uses about 12 MB of memory, and next to no processor time while nothing changes.

| Part | State |
|---|---|
| Server | Works |
| Linux laptop | Works |
| Android phone | [Works](#android), first tried on a Pixel 9 |

Notetide is an early version, without end-to-end encryption. Try it on test notes first, and keep a backup.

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
notetide create ~/notes https://notetide.<your subdomain>.workers.dev
notetide install ~/notes
```

`create` sends the files that are in the folder. `install` keeps the folder in sync in the background, from now on and after every login.

### Add another computer

1. Run `notetide invite ~/notes` on a computer that is connected. It shows a link, which works once, within ten minutes.
2. Install the `notetide` command on the other computer, and run the `notetide pair` command that `invite` showed.
3. Run `notetide install ~/notes` on the other computer.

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
5. Run `notetide invite ~/notes` on your computer, and scan the QR code with the phone's camera. Press **Open the Notetide app** on the page, then **Connect**. You can also paste the link into the app. If the page has no such button, update your server with `npm run deploy`.
6. Press **Open Accessibility**, and turn on **Notetide**. If it is greyed out:
   1. Try to turn it on once.
   2. Open the app info, press the three dots at the top, and choose **Allow restricted settings**.

The app then syncs while Obsidian is open, and once more after you leave. To sync at any other time, press **Sync now** in the app, or the **Sync notes** tile in Android's quick settings. [How the app works](docs/android-app.md)

## Use it

| Command | What it does |
|---|---|
| `notetide create <folder> <server>` | Starts a new vault on your server, with this folder in it |
| `notetide pair <folder> <link>` | Connects a folder to a vault that you already have |
| `notetide invite <folder>` | Shows a link and QR code that connect one more device |
| `notetide devices <folder>` | Lists the vault's devices. Add `--remove <ID>` to remove one |
| `notetide sync <folder>` | Syncs once |
| `notetide watch <folder>` | Keeps the folder in sync until you stop it |
| `notetide install <folder>` | Runs `watch` in the background, with systemd |
| `notetide uninstall <folder>` | Undoes `install`. The folder stays connected |

**Leave files out:** list them in a file called `.notetideignore` in the folder, with the same rules as `.gitignore`. That file syncs, so it counts on every device. Hidden files, such as Obsidian's settings, never sync.

**Find a lost note:** Notetide moves files that another device deleted to `.notetide/trash` in the folder, and keeps them for 30 days.

**See what it did:** `journalctl --user -u 'notetide@*'`

**Let an AI agent edit your notes:** give the agent a folder of its own, and [sync before and after its work](docs/laptop-client.md#sharing-a-vault-with-an-ai-agent).

## More

- [How the laptop client works](docs/laptop-client.md)
- [How the Android app works](docs/android-app.md)
- [How the server works](docs/server.md)
- [How to work on the code](CONTRIBUTING.md)

[MIT licence](LICENSE). Notetide is an independent project, not made or endorsed by Obsidian, Cloudflare or Google.
