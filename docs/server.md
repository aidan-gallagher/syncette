# How the server works

**In short:** the server keeps the latest version of each whole file, and tells devices when it changes. The devices do the merging. They also [encrypt](encryption.md) each file and its path, so the server cannot read them.

This page is for people who work on the code. It goes with the pages about [the laptop client](laptop-client.md) and [the Android app](android-app.md).

## Why whole files

Some tools give every letter an ID, so that two people can type in one sentence at once. Syncette does not need that: one person uses one device at a time, and changes only move when a file is saved.

With whole files:

- Text and pictures sync in the same way.
- Encryption stays simple, because the server never has to change a file.
- Old versions are easy to keep.

**The cost:** each save sends the whole file instead of only the change. Most files are a few KB, so this hardly matters. It does for a large file that changes often.

## How a change syncs

_The server only accepts a change that starts from its latest version, so a device that is behind merges first._

```mermaid
sequenceDiagram
    participant L as Laptop
    participant S as Server
    participant P as Phone
    Note over L,P: Everyone has version 5
    L->>S: New version, based on 5
    S-->>L: Saved as version 6
    Note over P: Was offline, and also edited 5
    P->>S: New version, based on 5
    S-->>P: No, the latest is version 6
    Note over P: Merges its edit with version 6
    P->>S: Merged version, based on 6
    S-->>P: Saved as version 7
    S->>L: Version 7 is ready
```

To merge, a device compares three texts: its own, the server's, and the version that both started from. Each device keeps a copy of that last one.

| What happened | Result |
|---|---|
| Both devices changed different parts of a file | Both changes are kept |
| Both devices changed the same words | Both versions of the words are kept, and the device keeps a copy of each original file |
| Both devices changed a picture, or another file that cannot merge | One keeps its name, and the other gets "conflict" in its name |
| Both devices made a different file with the same name | One keeps its name, and the other gets "conflict" in its name |
| One device edited a file, and the other deleted it | The edit wins |
| One device edited a file, and the other moved it | Both happen |

## What the server keeps

| What | Where |
|---|---|
| The list of files: ID, encrypted path, version, the hash of the content, and a [proof](encryption.md#proofs) that a device made it | The vault's Durable Object |
| The encrypted content of every file, stored under its hash | The R2 bucket |
| Old versions from the last 30 days, or from the last day for files over 50 MB | The list in the Durable Object, the content in the bucket |
| Which chunks of an unfinished upload are there | The vault's Durable Object |
| The vault's name, devices with their names, and used invites | The vault's Durable Object |
| The key that signs access codes, the list of vaults, and used invites for new vaults | A Durable Object for the whole server |
| The vault's key, locked, for each unused invite, for at most ten minutes | The vault's Durable Object |

A **hash** stands for a file's content. Devices make it with the vault's key, so it says nothing about the content to the server. Because one content always has the same hash in a vault, moving a file, or having it twice, uploads nothing.

A device sends the SHA-256 of the encrypted content with each upload, and the bucket refuses content that does not match it. Whether the content matches its hash, only a device can check.

**Old versions:** you may save a file hundreds of times in an hour. While one device keeps saving a file, the server keeps one version about every 10 minutes. It always keeps the last version from before another device's change, because that is the one you want when something is overwritten.

### Large files

Cloudflare accepts at most 100 MB in one request. So devices send files over 50 MB in **chunks** of 16 MiB, and the bucket keeps each chunk as an object of its own. A file can have any number of chunks, so there is no largest size.

- **A file counts once all of its chunks are there.** Until then, the server answers a `set` as if it had none of it.
- **An upload can stop and go on.** The device asks with `chunks` which ones are there, and sends the others. The server forgets an upload if no chunk comes for 7 days.
- **Downloads work the same way.** If a device asks for the whole content, the server answers with the number of chunks (status 409). Each chunk then has its own address.
- **Old versions go after a day,** because a large file that changes often would fill the bucket.

## What the server is asked

`src/protocol.ts` describes each request.

| Request | What it does |
|---|---|
| `list` | Returns every file's ID, path, version, hash and proof, including deleted files |
| `set` | Creates, changes, moves or deletes a file, if the device had its latest version and no other file has the path |
| `versions` | Returns the versions of a file that the server still has |
| Upload, download | Sends or fetches encrypted content by its hash, or one chunk of it |
| `chunks` | Returns which chunks of a large content the server has |
| `invite` | Takes the locked key for one more device, and makes a code that lets that device join |
| `devices`, `removeDevice` | Lists the vault's devices, or removes one |

Devices send these over HTTP. Each device also keeps a WebSocket open, on which the server says when another device changed a file. That message has the new version and hash, and the device then downloads the content.

## Why it is built this way

| Choice | Reason |
|---|---|
| One Durable Object per vault | It handles one change at a time, so two devices cannot both save version 6. |
| Contents go straight to the bucket | The Durable Object would have to hold each file in memory. |
| Cloudflare answers the pings | They find dead connections without waking the vault's code. A device that is quiet for 45 seconds shows as offline. |
| A removed device's connection closes with code 4001 | The client then knows not to reconnect. |
| Devices check paths | The server only sees them encrypted. Each device makes sure that no file lands outside the vault or in Syncette's own `.syncette` folder. |
| Devices pick new names | If a path is taken, the server refuses the change. The device then gives its own file a "conflict" name. |
| Deleted files stay for 30 days | A device that was offline may still need them. |

## Who can do what

_Everything starts with an invite. Only the server's owner can make one for a new vault, and only a connected device can make one for its own vault._

```mermaid
flowchart LR
    O[Owner, with the password] -->|New vault| A["Invite for a new vault (one day)"]
    A --> D[First device]
    D -->|add-device| B["Invite for this vault (ten minutes)"]
    B --> E[Next device]
    E -->|add-device| B
    classDef focus stroke:#f66,stroke-width:3px
    class A,B focus
```

| Who | Can | Cannot |
|---|---|---|
| The server's owner | See each vault's name, devices and size, and make invites for new vaults | Read files, or add a device to somebody else's vault |
| A connected device | Read the vault, invite devices to it, and remove devices | See other vaults |

The server cannot invite devices to a vault itself, because it does not have [the vault's key](encryption.md#how-a-new-device-gets-the-key).

### The password

The password is a Cloudflare secret called `ADMIN_PASSWORD`. Cloudflare stores it encrypted, and does not show it again.

- **Without a password,** the server starts no vaults. Its page explains how to set one. Connected devices keep syncing.
- **If you forget it,** set a new one in the server's settings at Cloudflare. That signs out every browser, and devices stay connected.
- **Guessing is slow:** each address gets 10 tries a minute in each Cloudflare location.
- **Signing in** lasts an hour.

Everything else in the server's code can be public.

### Servers from before there was a password

Devices and vaults keep working after an update. To start another vault, set `ADMIN_PASSWORD`. An older vault shows up on the page once one of its devices syncs, as "Unnamed vault".

Some of these servers have a secret called `SERVER_KEY`. It no longer starts vaults, but it still signs the devices' access codes. **Leave it as it is:** changing or removing it disconnects every device.
