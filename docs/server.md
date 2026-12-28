# How the server works

**In short:** the server keeps the latest version of each whole file, and tells devices when it changes. The devices do the merging. They also [encrypt](encryption.md) each file and its path, so the server cannot read them.

This page is for people who work on the code. It goes with the pages about [the laptop client](laptop-client.md) and [the Android app](android-app.md).

## Why whole files

Some tools give every letter an ID, so that two people can type in one sentence at once. Notetide does not need that: one person uses one device at a time, and changes only move when a file is saved.

With whole files:

- Notes and pictures sync in the same way.
- Encryption stays simple, because the server never has to change a file.
- Old versions are easy to keep.

**The cost:** each save sends the whole file instead of only the change. Most notes are a few KB, so this hardly matters.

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
| Both devices changed different parts of a note | Both changes are kept |
| Both devices changed the same words | Both versions of the words are kept, and the device keeps a copy of each original note |
| Both devices changed a picture, or another file that cannot merge | One keeps its name, and the other gets "conflict" in its name |
| Both devices made a different file with the same name | One keeps its name, and the other gets "conflict" in its name |
| One device edited a file, and the other deleted it | The edit wins |
| One device edited a file, and the other moved it | Both happen |

## What the server keeps

| What | Where |
|---|---|
| The list of files: ID, encrypted path, version, the hash of the content, and a [proof](encryption.md#proofs) that a device made it | The vault's Durable Object |
| The encrypted content of every file, stored under its hash | The R2 bucket |
| Old versions from the last 30 days | The list in the Durable Object, the content in the bucket |
| Devices with their names, and used pairing links | The Durable Object |
| The key that signs access codes, unless you set one, and which device came first | A Durable Object for the whole server |
| The vault's key, locked, for each unused pairing link, for at most ten minutes | The Durable Object |

A **hash** stands for a file's content. Devices make it with the vault's key, so it says nothing about the content to the server. Because one content always has the same hash in a vault, moving a file, or having it twice, uploads nothing.

A device sends the SHA-256 of the encrypted content with each upload, and the bucket refuses content that does not match it. Whether the content matches its hash, only a device can check.

**Old versions:** you may save a note hundreds of times in an hour. While one device keeps saving a file, the server keeps one version about every 10 minutes. It always keeps the last version from before another device's change, because that is the one you want when something is overwritten.

## What the server is asked

`src/protocol.ts` describes each request.

| Request | What it does |
|---|---|
| `list` | Returns every file's ID, path, version, hash and proof, including deleted files |
| `set` | Creates, changes, moves or deletes a file, if the device had its latest version and no other file has the path |
| `versions` | Returns the versions of a file that the server still has |
| Upload, download | Sends or fetches encrypted content by its hash |
| `invite` | Takes the locked key for one more device, and makes a code that lets that device join |
| `recovery` | Returns the code that goes in the vault's [recovery code](encryption.md#the-recovery-code). It is always the same |
| `devices`, `removeDevice` | Lists the vault's devices, or removes one |

Devices send these over HTTP. Each device also keeps a WebSocket open, on which the server says when another device changed a file. That message has the new version and hash, and the device then downloads the content.

## Why it is built this way

| Choice | Reason |
|---|---|
| One Durable Object per vault | It handles one change at a time, so two devices cannot both save version 6. |
| Contents go straight to the bucket | The Durable Object would have to hold each file in memory. |
| Cloudflare answers the pings | They find dead connections without waking the vault's code. A device that is quiet for 45 seconds shows as offline. |
| A removed device's connection closes with code 4001 | The client then knows not to reconnect. |
| Devices check paths | The server only sees them encrypted. Each device makes sure that no file lands outside the vault or in Notetide's own `.notetide` folder. |
| Devices pick new names | If a path is taken, the server refuses the change. The device then gives its own file a "conflict" name. |
| Deleted files stay for 30 days | A device that was offline may still need them. |

## Who can start a vault

- **Without a key,** the first device that asks starts the server's vault. After that, the server only accepts devices with an invitation.
- **With a key,** anyone who knows the key can start a vault. To set one, run `npm run key`, which explains the rest.

The server's key lets devices in, and does not decrypt anything. Changing it locks out every connected device, and cancels every recovery code.
