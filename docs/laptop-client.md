# How the laptop client works

**In short:** a small Rust program, `notetide`, runs in the background on a laptop and keeps a folder of notes in sync. It works with any editor. [The README](../README.md#set-it-up) explains how to use it.

**In scope:** the laptop client, and the Rust engine that the Android app shares with it.

**Out of scope:** [the server](server.md) and [the Android app](android-app.md).

## Decisions

| Decision | Reason |
|---|---|
| Notetide is not an Obsidian plugin. | Obsidian is just one of the editors you can use. |
| The client only reads and writes files. | You use one device at a time, so changes can appear when a file is saved. Nobody needs live cursors. |
| The client is always on. | An edit has to leave the laptop before you close the lid, or your phone shows old notes. |
| The client is written in Rust. | It is one small program that needs little memory. The Android app uses the same engine. |
| Devices merge whole versions of a file, not single letters. | Nobody types in one note on two devices at once. [The server's page](server.md#how-a-change-syncs) explains how it works. |
| End-to-end encryption comes later. | The engine has to prove itself first. |
| The server stays in TypeScript. | Pairing, devices and file storage already work. |
| The code stays in this repository. | The client and server have to agree on their messages, and the tests need both. |

## How it works

_The client watches the folder for your edits, and the server pushes other devices' edits to the client._

```mermaid
flowchart LR
    E[Any editor] <-->|Files| F[Notes folder]
    F <-->|Watches and writes| C[notetide watch]
    C <-->|WebSocket: what changed| S[Worker + one Durable Object per vault]
    C <-->|HTTP: contents of files| S
    S <--> P[Other devices]
    classDef focus stroke:#f66,stroke-width:3px
    class C focus
```

1. **When it starts,** the client compares the whole folder with the server, and syncs whatever changed while it was off.
2. **When you save a file,** Linux tells the client. The client waits until the folder has been quiet for 0.1 seconds, then sends the edit.
3. **When another device changes a file,** the server says so, and the client downloads the new version into the folder.
4. **When the connection drops,** the client reconnects and compares everything again.

The client sends `ping` over the WebSocket every 20 seconds. If it hears nothing for 30 seconds, it opens a new connection. The pings also stop a home router from forgetting a quiet connection. Cloudflare answers them without waking the vault's code.

The laptop may have slept, so the client also checks the clock every few seconds. If the time has jumped, it reconnects at once.

## How a sync works

Every event leads to the same sync of the whole folder, so the client has no separate code for each kind of event:

1. **Look through the folder.** The client only reads files whose size or times changed.
2. **Compare three things for each file:** the folder, the server, and what both had when they last agreed.
3. **Act on the difference,** as [this table](server.md#how-a-change-syncs) shows.
4. **Repeat until nothing is left.** After merging a note, for example, the client still has to send the merged version.

The client can stop at any moment, even in a power cut. The next sync compares again and carries on.

`.notetide/` in the folder holds the client's records, its access token and the trash. The records include the text of each note as last agreed, because a merge starts from that text.

## Keeping notes safe

A bug here can lose notes, so the client follows these rules:

- **Keep a copy when edits overlap.** If two devices changed the same words, the client keeps both originals in `.notetide/trash`, because the merged text may need tidying.
- **Keep both versions when a file cannot be merged.** Pictures, JSON files and canvases could break. The version from the server keeps the name, and the other one gets "conflict" and the time in its name.
- **Keep a copy when an old version is saved over a new one.** An editor can hold old text and save it over another device's edit. To the client, that looks like you deleted the edit. The deletion still syncs, but the client first keeps the replaced version in `.notetide/trash`.
- **Let an edit win over a deletion.** Files that another device deleted go to `.notetide/trash` for 30 days.
- **Do not trust a sudden loss.** If at least 10 files, and more than half of them, vanish at once, the client fetches them again instead of deleting them everywhere. To delete that many on purpose, delete them in smaller groups.
- **Never write half a file.** The client finishes a file elsewhere, then moves it into place in one step.
- **Never leave the folder.** Links do not sync, and the client does not write through them.
- **Let one program sync a folder at a time.** `sync` refuses to run while `watch` has the folder.
- **Ignore the same files on every device.** The client reads `.notetideignore` first, and makes no difference between `Private/` and `private/`. If two devices made different rules, both sets count.

## Sharing a vault with an AI agent

An agent often reads a note, works for a minute, and then writes the whole note back. If your edit reaches its folder in that minute, the agent overwrites it, and that looks like a deletion.

To avoid this, give the agent a folder of its own, and do not run `watch` there. Sync before and after its work instead:

```bash
notetide sync ~/agent-notes
# the agent works here
notetide sync ~/agent-notes
```

The agent's changes are then compared with the version it started from, so your edits and its edits both survive.

## What it costs

Measured on Linux against a server on the internet, with 500 notes:

| What | Result |
|---|---|
| Memory while inactive | 12 MB |
| Processor time in a minute of inactivity | Less than 0.01 seconds |
| Time for an edit to reach another folder | 1.1 to 1.5 seconds |
| First sync, sending all 500 notes | 11.5 seconds |
| First sync, receiving all 500 notes | 6.5 seconds |

Every 10 minutes, the client also looks through the folder without being told to, in case Linux missed a change.

**Not tested yet:** a folder with thousands of notes, a laptop that really sleeps, and days of normal use.

## Later: end-to-end encryption

The server does not need to read notes, so most of the work is in the engine:

- **The key travels in the pairing link,** after the `#`, which browsers do not send to the server.
- **Devices move to a new, encrypted vault.** They already have every file, so nothing has to be converted.

## Later: smaller things

- **A command to see and restore old versions.** The server already keeps them.
- **Ready-made programs to download,** so that installing does not need Rust.

## Not planned

- **Mac and Windows.** The engine and `watch` should work there, but they need their own testing and their own way to start at login.
- **Replacing backups.** The server keeps old versions for 30 days, but a mistake on one device still reaches the others.
