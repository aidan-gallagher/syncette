# How the laptop client works

**In short:** a small Rust program, `syncette`, runs in the background on a laptop and keeps a folder in sync. It works with any editor. [The README](../README.md#set-it-up) explains how to use it.

**In scope:** the laptop client, and the Rust engine that the Android app shares with it.

**Out of scope:** [the server](server.md), [the format of the encryption](encryption.md) and [the Android app](android-app.md).

## Decisions

| Decision | Reason |
|---|---|
| Syncette is not an Obsidian plugin. | Obsidian is just one of the editors you can use. |
| The client only reads and writes files. | You use one device at a time, so changes can appear when a file is saved. Nobody needs live cursors. |
| The client is always on. | An edit has to leave the laptop before you close the lid, or your phone shows old files. |
| The client is written in Rust. | It is one small program that needs little memory. The Android app uses the same engine. |
| Devices merge whole versions of a file, not single letters. | Nobody types in one file on two devices at once. [The server's page](server.md#how-a-change-syncs) explains how it works. |
| Devices [encrypt](encryption.md) files and paths before sending them. | The server only has to keep them, so it never needs to read them. |
| The code stays in this repository. | The client and server have to agree on their messages, and the tests need both. |

## How it works

_The client watches the folder for your edits, and the server pushes other devices' edits to the client._

```mermaid
flowchart LR
    E[Any editor] <-->|Files| F[Folder]
    F <-->|Watches and writes| C[syncette watch]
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
4. **Repeat until nothing is left.** After merging a file, for example, the client still has to send the merged version.

The client can stop at any moment, even in a power cut. The next sync compares again and carries on.

`.syncette/` in the folder holds the client's records, its access token, the vault's key and the trash. The records include the text of each file as last agreed, because a merge starts from that text.

### Large files

Files over 50 MB travel in the background, up to three at once, so notes never wait for them. [The server's page](server.md#large-files) explains the chunks.

1. A sync that finds a large file starts its transfer, and leaves the file alone until that ends.
2. The end of a transfer leads to another sync, which saves the new version on the server or puts the file in the folder.
3. If the file changes or goes away in the meantime, the next sync stops the transfer.

What was fetched stays in `.syncette/partial` until it is complete. After a restart, uploads and downloads go on from the last whole chunk. The client only fetches a file if it leaves at least 100 MB of the disk free.

`syncette sync` and the first sync of `connect` wait for large files, but keep syncing the others every 30 seconds.

## Keeping files safe

A bug here can lose files, so the client follows these rules:

- **Keep a copy when edits overlap.** If two devices changed the same words, the client keeps both originals in `.syncette/trash`, because the merged text may need tidying.
- **Keep both versions when a file cannot be merged.** Pictures, JSON files and canvases could break. The version from the server keeps the name, and the other one gets "conflict" and the time in its name.
- **Keep a copy when an old version is saved over a new one.** An editor can hold old text and save it over another device's edit. To the client, that looks like you deleted the edit. The deletion still syncs, but the client first keeps the replaced version in `.syncette/trash`.
- **Let an edit win over a deletion.** Files that another device deleted go to `.syncette/trash` for 30 days.
- **Do not trust a sudden loss.** If at least 10 files, and more than half of them, vanish at once, the client fetches them again instead of deleting them everywhere. To delete that many on purpose, delete them in smaller groups.
- **Never write half a file.** The client finishes a file elsewhere, then moves it into place in one step.
- **Never leave the folder.** The client checks every path from the server, because the server cannot. Links do not sync, and the client does not write through them.
- **Never overwrite a file that has the same name.** If another device made a file at the same path first, the client gives its own file a "conflict" name.
- **Check what arrives.** The client only puts content in the folder if it decrypts and matches its hash. It also checks that one of your devices made each change, and [never goes back to an older version](encryption.md#what-somebody-who-controls-the-server-can-do).
- **Let one program sync a folder at a time.** `sync` refuses to run while `watch` has the folder.
- **Never sync its own folder.** `.syncette/` holds the key. Every other file syncs, hidden or not, unless `.syncetteignore` covers it.
- **Ignore the same files on every device.** The client reads `.syncetteignore` first, and makes no difference between `Private/` and `private/`. If two devices made different rules, both sets count.

## The command

Five commands cover everything: `connect`, `disconnect`, `add-device`, `remove-device` and `status`. [The README](../README.md#use-it) lists them.

| Decision | Reason |
|---|---|
| One command connects any computer. | The invite says whether it starts a vault or joins one, so you do not have to know whether this computer is the first. |
| The invite is part of the command. | You can copy one line and run it. It stays in the shell's history, but an invite works only once. If you leave it out, `connect` asks for it. |
| `connect` also starts the background service. | When these were two commands, it was easy to forget the second and think that the files were syncing. |
| No command to sync now. | A connected folder always syncs. `syncette sync` exists for folders without the background service, but the help leaves it out. |
| No command to pause. | Syncing costs next to nothing while nothing changes. |
| Every error says what to do next. | Most mistakes come from running a command on the wrong computer, which no name can prevent. |

**After a logout:** systemd normally stops a user's programs when the user logs out, and starts them at the next login. That is no use on a server. So `connect` also turns on **lingering**, which keeps them running and starts them with the computer. If the system does not allow that, `connect` shows the command to run. `disconnect` leaves lingering on, because your other programs may need it.

systemd keeps the list of folders, as one service for each. `status` reads it from there. While a folder syncs, the client writes how it is going to `.syncette/status.json`, so that `status` can tell. `status` also looks through the folder itself, because an edit from a moment ago may not have been noticed yet.

## For scripts and agents

An agent that works in a connected folder only has to edit the files. To check on them, it can add `--json` to any command:

```bash
syncette status --json
```

- **Results and errors** are both one JSON object on standard output. The exit code is 0 only if the command worked. `status` also works when a folder is not in sync, so look at its `state`.
- **An error** has a code in `error` that stays the same between versions, a `message`, and what to do about it in `next`.
- **Fields** can be added in later versions, but not renamed or removed.
- **An invite** is in the field `invite` of `add-device --json`, and `command` has the whole command for the other computer.
- **Questions** are only for people at a terminal. Otherwise, a command that lacks something fails and says what.
- **What programs print** is often kept, or sent to an AI provider. An invite from `add-device` gives access to your files until it is used, or for ten minutes.

`state` in `status` is one of these:

| State | Meaning |
|---|---|
| `synced` | Everything is in sync |
| `syncing` | Changes are on their way. `waiting` counts those that are not sent yet |
| `problems` | Everything is in sync except the files in `problems` |
| `offline` | The server cannot be reached. It is tried again |
| `stopped` | The folder is connected, but does not sync in the background |
| `removed` | Another device removed this one |
| `not_connected` | The folder syncs in the background, but has no vault |
| `missing` | The folder is gone |

### If an agent and you edit the same file

An agent often reads a file, works for a minute, and then writes the whole file back. If your edit reaches its folder in that minute, the agent overwrites it, and that looks like a deletion. The client keeps the overwritten version in `.syncette/trash`.

If this happens often, give the agent a folder of its own that only syncs before and after its work:

```bash
syncette connect --no-background ~/agent-folder <invite>  # once, with an invite from "syncette add-device"

syncette sync ~/agent-folder
# the agent works here
syncette sync ~/agent-folder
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

**Not tested yet:** a folder with thousands of files, a laptop that really sleeps, and days of normal use.

## Later

- **A command to see and restore old versions.** The server already keeps them.
- **Ready-made programs to download,** so that installing does not need Rust.

## Not planned

- **Mac and Windows.** The engine and `watch` should work there, but they need their own testing and their own way to start at login.
- **Replacing backups.** The server keeps old versions for 30 days, but a mistake on one device still reaches the others.
