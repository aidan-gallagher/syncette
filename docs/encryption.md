# How encryption works

**In short:** your devices encrypt each note and its name before they leave. The server keeps them, and never gets the key. **No cryptographer has reviewed this design,** so keep that in mind before you trust it with notes that matter.

**In scope:** what is protected, how the key gets around, and the exact format, so that somebody could write another client.

**Out of scope:** the connection, which uses HTTPS as usual, and how [syncing](server.md#how-a-change-syncs) works.

## What is protected

The server cannot read the content of your files, or the names of files and folders.

**Your devices are not protected by this.** Notes stay ordinary, unencrypted files on each device, and the vault's key is next to them:

| Device | Where the key is |
|---|---|
| Laptop | `.notetide/state.db` in the notes folder |
| Android phone | The app's private storage |

Somebody who takes a stolen, unlocked device can read your notes. A copy of the notes folder that includes `.notetide/`, such as a backup, has the key in it too.

## What the server still sees

- The number of files.
- Their sizes. An encrypted file is a little larger than the file, and the file's size can be worked out from it.
- When each file changes, and which device changed it.
- Whether two files, or two versions, have the same content.
- The length of each path, only in steps of 32 bytes. A **path** is a file's folders and name, such as `Recipes/Bread.md`.
- Device names, which are not encrypted.
- Each device's IP address.

## What somebody who controls the server can do

**Somebody who controls the server** means whoever can use your Cloudflare account, or change the code that runs there.

They cannot read your notes. They also cannot change, swap, rename or delete the notes on your devices, because each change carries a [proof](#proofs) that one of your devices made it. A device that finds a wrong proof stops syncing and says so. If the server offers an older version than a device had already, the device leaves that file alone and says so.

They can:

- delete the server's copy, or stop your devices from syncing
- hold back edits, from all devices or only from some
- bring back a file that you deleted, because devices forget those
- give a **new** device old versions, or leave files out, because a new device does not know what there was before
- send a page that steals the key, if you [open a link in a browser](#the-phones-qr-code)

A proof only shows that somebody had the vault's key. So somebody who controls the server **and** has the key, from a lost device for example, can do everything. That includes running code on your devices, if a synced folder holds programs, such as Obsidian's plugins.

## How a new device gets the key

The first device of a vault makes its key: 32 random bytes. A **vault** is one set of synced notes. Every other device gets the key from a pairing link or a recovery code.

_`add-device` sends the server a locked copy of the key, and sends the secret that unlocks it to the new device in the link._

```mermaid
sequenceDiagram
    participant A as Connected device
    participant S as Server
    participant B as New device
    Note over A: Makes a one-time secret
    A->>S: The key, locked with the secret
    S-->>A: A code that works once
    A->>B: Link with the code and the secret
    B->>S: The code
    S-->>B: A token, and the locked key
    Note over S: Deletes the locked key
    Note over B: Unlocks the key with the secret
```

The secret is in the link after the `#`. Browsers and Notetide never send that part to the server.

The server deletes the locked key when the link is used, or after ten minutes. Cloudflare can restore a Durable Object's database, where the server keeps the locked key, to any point in the last 30 days. So somebody who controls your account **and** has the old link could still get the key.

Anyone who has an unused link can join, and read your notes. Send it only privately.

### The phone's QR code

The QR code opens a page from your server, which hands the link to the app. The page reads the secret in your browser. A server that was taken over could send a page that steals it.

To avoid that page, paste the link into the app, or into the terminal. Sending the link to your phone is then up to you, so send it privately.

## The recovery code

The recovery code brings your notes back if you lose every device. `notetide` shows it when you connect the first folder, and again whenever you run:

```bash
notetide recovery-code
```

To use it, run this, and paste the code when `notetide` asks:

```bash
notetide connect ~/notes
```

You can also add the code to the end of the command, like a link. But then it ends up in your shell's history, and other users of the computer can see it while the command runs.

- **Save it straight away,** in a password manager or on paper, and not in your notes.
- **It holds the key itself.** Anyone who has it can read your notes.
- **It works at any time, however often.** `remove-device` does not cancel it.
- **Without it, and without any device, nobody can read the server's copy.** That includes you.
- **It needs your server.** It stops working if you delete the server, or change its [key](server.md#who-can-start-a-vault).
- **Do not open it in a browser.** It looks like a web address, but it is only for `notetide`.

## A lost or old device

`remove-device` stops a device from fetching anything new, but the device keeps the key and the notes that it has.

The device could also have saved the recovery code while it was still connected, because every connected device can ask for it. With that code, it can join again. **There is no way yet to change a vault's key,** other than starting a new vault. If somebody else may have a device, a link or the code, start afresh: delete the server's data (the stored vaults and the bucket's files), and connect your devices again as if they were new. Your notes stay in your folders.

## The format

Notetide uses HMAC-SHA-256 and AES-256-GCM. `engine/src/crypt.rs` is the code, and `tests/crypt.ts` is a second implementation that the tests use.

In this section:

- `HMAC(key, message)` is HMAC-SHA-256, with 32 bytes of output.
- Text is UTF-8.
- base64url is without padding (`=`).
- Each AES-256-GCM result is the ciphertext followed by its 16-byte tag. The nonce is 12 bytes.

### Keys

Each purpose has its own key, made from the vault's key:

| Key | Value |
|---|---|
| `hashes` | `HMAC(vault key, "notetide/1/hashes")` |
| `contents` | `HMAC(vault key, "notetide/1/contents")` |
| `paths` | `HMAC(vault key, "notetide/1/paths")` |
| `path-nonces` | `HMAC(vault key, "notetide/1/path-nonces")` |
| `proofs` | `HMAC(vault key, "notetide/1/proofs")` |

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

### Links

To lock the vault's key for a new device:

1. Make a secret of 16 random bytes.
2. Encrypt the vault's key with AES-256-GCM. The key is `HMAC(secret, "notetide/1/invite")`, the nonce is 12 zero bytes, and the additional data is the vault's ID.
3. Send the result to the server as base64url, in the `invite` request. It answers with a code.

Each link has its values after the `#`, encoded like a form (`application/x-www-form-urlencoded`):

| Link | Address | Values |
|---|---|---|
| Pairing link | `<server>/pair` | `vault`, `code`, `secret` in base64url |
| Recovery code | `<server>/recover` | `vault`, `code`, `key`: the vault's key and a check, together in base64url |

The check is the first 4 bytes of `HMAC(vault key, "notetide/1/check")`. **Refuse a key whose check is wrong, before you send anything.** The server cannot tell that a key is wrong, and one file that was sent with a wrong key stops every other device from reading the vault.

The `code` of a recovery code comes from the `recovery` request.

### Requests

A new client sends these requests. `src/protocol.ts` and [the server's page](server.md#what-the-server-is-asked) describe the rest.

| Request | Sends | Gets |
|---|---|---|
| `POST /v4/vaults` | `{code, device}`: the server's key if it has one, and the device's name | `{vault, token}` for a new vault |
| `POST /v4/vaults/<vault>/join` | `{code, device}` | `{vault, token}`, and `locked` for a pairing link |
| `POST /v4/vaults/<vault>/call` | `{type, request}` | `{result}` or `{error}` |
| `PUT /v4/vaults/<vault>/files/<hash>` | The encrypted content, and its SHA-256 in hexadecimal in the header `Checksum` | `{result}` or `{error}` |
| `GET /v4/vaults/<vault>/files/<hash>` | Nothing | The encrypted content |

All but the first two need the header `Authorization: Bearer <token>`.

### What a client has to check

The server cannot read paths or contents, so each client has to:

- **Check every path that it decrypts.** `is_syncable` in `engine/src/rules.rs` has the rules: no empty parts, no parts that are `.`, `..` or `.notetide`, no `\` or zero bytes, and at most 1000 UTF-16 code units. Capitals make no difference for `.notetide`, and a file named like `.notetideignore` but with other capitals does not count either.
- **Check the proof of every file,** in each answer and each message. If one is wrong, stop. Leaving out just that file would look as if it had been deleted.
- **Refuse older versions** than the device had already.
- **Check that the answer to a change is about that change:** the same ID and hash, and not an older version.
- **Check every content against its hash,** before the content reaches the notes folder.
- **Pick another name for its own file** if two files want one path.

### Test values

With the vault key `00 01 02 … 1f` (32 bytes):

| Input | Result |
|---|---|
| Hash of `hello` | `05f734d40e09af5923981a828dc65862c492f1330277bd4aa8abc3c44671925d` |
| Encrypted `hello`, in hexadecimal | `c49af572f9914fd905033af51d008924e98498baca` |
| Encrypted path `a.md` | `deW-fFI6LuxDTfOXciEG8aMPlUEvVRUgYVZwMXc0TFbpZmT0CjOiwj32sKAQO4HFTrSPp-MEgybPYKw8` |
| Proof for ID `file`, version 1, that path and the hash of `hello` | `veJ4qql587KFgLvTiD5zKzeX2Y1_XaCXIpm4yBrHL7E` |
| Proof that `file` was deleted in version 2 | `G842znwKXgQSaB2I9vJt5K3ODkKKONENSIbKAGNWx0A` |
