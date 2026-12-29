# How encryption works

**In short:** your devices encrypt each file and its name before they leave. The server keeps them, and never gets the key. **No cryptographer has reviewed this design,** so keep that in mind before you trust it with files that matter.

**In scope:** what is protected, how the key gets around, and the exact format, so that somebody could write another client.

**Out of scope:** the connection, which uses HTTPS as usual, and how [syncing](server.md#how-a-change-syncs) works.

## What is protected

The server cannot read the content of your files, or the names of files and folders.

**Your devices are not protected by this.** Files stay unencrypted on each device, and the vault's key is next to them:

| Device | Where the key is |
|---|---|
| Laptop | `.syncette/state.db` in the folder |
| Android phone | The app's private storage |

Somebody who takes a stolen, unlocked device can read your files. A copy of the folder that includes `.syncette/`, such as a backup, has the key in it too.

## What the server still sees

- The number of files.
- Their sizes. An encrypted file is a little larger than the file, and the file's size can be worked out from it.
- When each file changes, and which device changed it.
- Whether two files, or two versions, have the same content.
- The length of each path, only in steps of 32 bytes. A **path** is a file's folders and name, such as `Recipes/Bread.md`.
- The names of vaults and devices, which are not encrypted. A vault has the name of the first device's folder.
- Each device's IP address.

## What somebody who controls the server can do

**Somebody who controls the server** means whoever can use your Cloudflare account, or change the code that runs there.

They cannot read your files. They also cannot change, swap, rename or delete the files on your devices, because each change carries a [proof](#proofs) that one of your devices made it. A device that finds a wrong proof stops syncing and says so. If the server offers an older version than a device had already, the device leaves that file alone and says so.

They can:

- delete the server's copy, or stop your devices from syncing
- hold back edits, from all devices or only from some
- bring back a file that you deleted, because devices forget those
- give a **new** device old versions, or leave files out, because a new device does not know what there was before
- send a page that steals the key, if you [open an invite in a browser](#invites-in-a-browser)

A proof only shows that somebody had the vault's key. So somebody who controls the server **and** has the key, from a lost device for example, can do everything. That includes running code on your devices, if a synced folder holds programs, such as Obsidian's plugins.

## How a new device gets the key

The first device of a vault makes its key: 32 random bytes. A **vault** is one set of synced files. Every other device gets the key from an invite that a connected device made.

_`add-device` sends the server a locked copy of the key, and sends the secret that unlocks it to the new device in the invite._

```mermaid
sequenceDiagram
    participant A as Connected device
    participant S as Server
    participant B as New device
    Note over A: Makes a one-time secret
    A->>S: The key, locked with the secret
    S-->>A: A code that works once
    A->>B: Invite with the code and the secret
    B->>S: The code
    S-->>B: A token, and the locked key
    Note over S: Deletes the locked key
    Note over B: Unlocks the key with the secret
```

The secret is in the invite after the `#`. Browsers and Syncette never send that part to the server.

The server deletes the locked key when the invite is used, or after ten minutes. Cloudflare can restore a Durable Object's database, where the server keeps the locked key, to any point in the last 30 days. So somebody who controls your account **and** has the old invite could still get the key.

Anyone who has an unused invite can join, and read your files. Send it only privately.

An invite for a **new** vault is different: it comes from the server's page, and holds no key. Whoever uses it makes the new vault's key.

### Invites in a browser

The app and `syncette` read an invite themselves, so its secret never goes through a web page. An invite is also a web address. If you open one in a browser, your server's page explains what to do with it, and can open the app. A server that was taken over could send a page that steals the secret, so scan or paste the invite instead.

### If you lose every device

Without a connected device, nobody can read the server's copy. That includes you.

## A lost or old device

`remove-device` stops a device from fetching anything new, but the device keeps the key and the files that it has.

**You cannot change a vault's key yet,** other than by starting a new vault. If somebody else may have a device or an unused invite, start a new vault: run `syncette disconnect <folder>` on each device, then connect them again with invites for the new vault. Your files stay in your folders.

## The format

Syncette uses HMAC-SHA-256 and AES-256-GCM. `engine/src/crypt.rs` is the code, and `tests/crypt.ts` is a second implementation that the tests use.

In this section:

- `HMAC(key, message)` is HMAC-SHA-256, with 32 bytes of output.
- Text is UTF-8.
- base64url is without padding (`=`).
- Each AES-256-GCM result is the ciphertext followed by its 16-byte tag. The nonce is 12 bytes.

### Keys

Each purpose has its own key, made from the vault's key:

| Key | Value |
|---|---|
| `hashes` | `HMAC(vault key, "syncette/1/hashes")` |
| `contents` | `HMAC(vault key, "syncette/1/contents")` |
| `paths` | `HMAC(vault key, "syncette/1/paths")` |
| `path-nonces` | `HMAC(vault key, "syncette/1/path-nonces")` |
| `proofs` | `HMAC(vault key, "syncette/1/proofs")` |

### Hashes

A file's **hash** stands for its content. It is `HMAC(hashes, content)`, written as 64 lowercase hexadecimal characters. Without the key, nobody can tell what content it belongs to, not even by trying contents that they know.

### Contents

Each content has its own key: `HMAC(contents, hash)`, where `hash` is the 64 characters above.

1. Split the content into parts of 65,536 bytes. The last part can be shorter.
2. Encrypt each part with AES-256-GCM and the content's key, with no additional data. The nonce is the part's number, starting at 0, as a 12-byte big-endian number.
3. Join the results.

An empty file gives an empty result. Otherwise, the result is 16 bytes longer than the content for each part.

To decrypt, split the result into pieces of 65,552 bytes, and decrypt each with its number. Then check that the hash of the whole content is the expected one. Without that check, missing parts at the end go unnoticed.

**Check the hash before you upload.** The same key and nonces must never encrypt two different contents. If a file changes while you encrypt it, its hash no longer matches, so throw the result away without sending any of it.

**Larger contents** are encrypted in the same way, but travel in chunks. Every chunk has 256 parts, which are 16,781,312 bytes when encrypted, except the last one, which has the rest. Syncette does this with contents over 50,000,000 bytes, and the server accepts at most 50,100,000 bytes at once.

To send a chunk without encrypting the whole content first, read the whole content once, check its hash, and note a SHA-256 of each chunk. Before you encrypt a chunk, check that it still has that SHA-256.

### Paths

A path is encrypted as a whole, with `/` between folders:

1. Make the nonce: the first 12 bytes of `HMAC(path-nonces, path)`.
2. Fill the path with zero bytes, up to a multiple of 32 bytes.
3. Encrypt the filled path with AES-256-GCM, the key `paths` and that nonce, with no additional data.
4. Write the nonce followed by the result as base64url.

One path always gives the same result, so the server can see whether a path is taken. To decrypt, do the reverse, and remove the zero bytes at the end. The server sends an empty text for the path of a file that was deleted long ago.

### Proofs

Each version of a file has a proof, which the server stores and hands on. It is `HMAC(proofs, statement)`, written as base64url. The statement is this text, where the path is the encrypted one:

| What | Statement |
|---|---|
| A file that exists | `<id>:<version>:<path>:<hash>` |
| A file that was deleted | `<id>:<version>::` |

A `set` request has the version that the change starts from, and the proof is for the version after that, because the server saves it under that number.

### Invites

To lock the vault's key for a new device:

1. Make a secret of 16 random bytes.
2. Encrypt the vault's key with AES-256-GCM. The key is `HMAC(secret, "syncette/1/invite")`, the nonce is 12 zero bytes, and the additional data is the vault's ID.
3. Send the result to the server as base64url, in the `invite` request. It answers with a code.

An invite is the address `<server>/invite`, with this after the `#`:

| Invite for | Text |
|---|---|
| A new vault | `start=<code>`, with a code from the server's page |
| One more device | `join=<vault>.<code>.<secret>`, with the secret in base64url |

A code has dots of its own. The vault's ID and the secret have none.

### Requests

A new client sends these requests. `src/protocol.ts` and [the server's page](server.md#what-the-server-is-asked) describe the rest.

| Request | Sends | Gets |
|---|---|---|
| `POST /v4/vaults` | `{code, name, device}`: the invite's code, and the names of the vault and the device | `{vault, name, token}` for a new vault |
| `POST /v4/vaults/<vault>/join` | `{code, device}` | `{vault, name, token, locked}`. `name` can be `null` |
| `POST /v4/vaults/<vault>/call` | `{type, request}` | `{result}` or `{error}` |
| `PUT /v4/vaults/<vault>/files/<hash>` | The encrypted content, and its SHA-256 in hexadecimal in the header `Checksum` | `{result}` or `{error}` |
| `GET /v4/vaults/<vault>/files/<hash>` | Nothing | The encrypted content. If it is in chunks, `{error, chunks}` with status 409, where `chunks` is how many |
| `PUT /v4/vaults/<vault>/files/<hash>/<number>?of=<count>` | One encrypted chunk, counted from 0, and its SHA-256 in the header `Checksum` | `{result}` or `{error}` |
| `GET /v4/vaults/<vault>/files/<hash>/<number>` | Nothing | One encrypted chunk |

All but the first two need the header `Authorization: Bearer <token>`.

### What a client has to check

The server cannot read paths or contents, so each client has to:

- **Check every path that it decrypts.** `is_syncable` in `engine/src/rules.rs` has the rules: no empty parts, no parts that are `.`, `..` or `.syncette`, no `\` or zero bytes, and at most 1000 UTF-16 code units. Capitals make no difference for `.syncette`, and a file named like `.syncetteignore` but with other capitals does not count either.
- **Check the proof of every file,** in each answer and each message. If one is wrong, stop. Leaving out just that file would look as if it had been deleted.
- **Refuse older versions** than the device had already.
- **Check that the answer to a change is about that change:** the same ID and hash, and not an older version.
- **Check every content against its hash,** before the content reaches the folder.
- **Pick another name for its own file** if two files want one path.

### Test values

With the vault key `00 01 02 … 1f` (32 bytes):

| Input | Result |
|---|---|
| Hash of `hello` | `1b3c216ed07af6875a74155b3d3acffeb8d1007247917cd721f8fde74936119d` |
| Encrypted `hello`, in hexadecimal | `494a1eb812225514753689ac7222106afd6c6fbd6e` |
| Encrypted path `a.md` | `oH3pIwdBCc3-KxahHqw5YKq3yZ7PuuR2fjPjtgjKXfjA653AIiYGNwyXY_J4w2bBxP1tHbYJurMNTY8p` |
| Proof for ID `file`, version 1, that path and the hash of `hello` | `sEvasVtAtxMikTPKsCq8vkmfNCpdHm2pJEjtZ2me_ZU` |
| Proof that `file` was deleted in version 2 | `R02YT3X6jPAUQzUwa_0aF624mr8cq_jMeQfmBNcJXcg` |
