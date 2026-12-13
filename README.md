![OpenWorkplace](.github/banner.png)

# OpenWorkplace

An open-source, sealed-by-default alternative to Google Workspace, built on
[Kith](https://github.com/CarterCole/kith). Mail first, then files; calendar, tasks, contacts
and notes follow.

> **Status: early development. Do not use it for real mail.**

## What works today

- SMTP with STARTTLS (TLS 1.2 and 1.3), and limits on time, data rate, connections,
  recipients, errors and commands.
- Mail received over SMTP is parsed, sealed to each device key with Kith's vault and only
  then accepted. The database and blob store hold no message text, subject or sender.
- Keys come only from the account's Kith identity: signed receive-key records and
  receive-only devices, checked against its key log on every delivery. With none valid,
  mail is deferred (`451`).
- A device decrypts a message locally; the sanitizer shows it with every remote reference
  (including tracking pixels) blocked and listed.
- Multi-tenant: Postgres row-level security limits every transaction to one tenant, and
  the server refuses to run as a database role that could get around it.
- A setup check for a domain's mail DNS records, with a fix for each failure.
- A web app: the Kith hub embedded on the app's origin (passkey sign-up), sign-in,
  adding the browser as a device, and reading mail that is decrypted and sanitized in the
  browser (Rust compiled to WebAssembly), with remote content listed and never loaded. The
  API is in [docs/web-api.md](docs/web-api.md).
- Writing in the web app: compose, reply, reply all and forward in plain text, quoting only
  the sanitized text; delivery states and bounces; keyboard shortcuts that can be turned
  off. Attachments, sent and downloaded, and drafts saved sealed, which another of your
  browsers can take up ([docs/drafts.md](docs/drafts.md)).
- Sending, on the server side: JMAP upload and `EmailSubmission`, a Postgres queue with
  retries and bounces, DKIM (RSA and Ed25519), a sealed Sent copy, and three
  [mail modes](#sending-mail). The default, `sandbox`, sends nothing off the machine.
- Shared mailboxes and delegated sending, on the server and in the web app: rights as Kith
  grants, one key ring per shared mailbox so mail is sealed once however many read it,
  members with a role and a choice of history, removal with a new key, keys for a new
  device, send-as and send-on-behalf. All signing and sealing happens in the browser. See
  [Shared mailboxes](#shared-mailboxes).
- Hardening: the browser stores its keys only sealed; rate, connection and time limits on
  the web app and SMTP; sign-up by invitation outside trial mode; only the hub routes the
  app uses; a database put back cannot revive a revoked device, whose wraps are deleted; a
  container health check.
- Files in the web app: folders and documents, upload by button or drag and drop (large
  files sealed and sent in parts), download, rename, move, trash, version history with
  restore, previews of images and text that load nothing and of PDFs with PDF.js in a
  sandboxed frame, and folders shared with other people through Kith grants, with a new
  key when someone is removed. See [Files](#files).
- A Docker image (about 58 MB) with the web client and a health check.

Design: [docs/design.md](docs/design.md). Requirements and decisions:
[docs/requirements.md](docs/requirements.md).

## Try it with Docker

Until Kith's `openworkplace-phase1` branch is published, building needs its worktree at
`../../kith-openworkplace`.

```bash
docker compose up --build -d
```

```bash
docker compose exec openworkplace openworkplace --help
```

Compose starts Postgres, creates the restricted database role the server runs as, migrates
the schema as its owner (the `migrate` service), then starts the server, which is given no
owner credential. A volume from an earlier version is upgraded in place by the same steps.

The image checks its own health (`openworkplace healthcheck`, which asks `/readyz`), so
`docker compose ps` shows whether the server is ready.

The web app listens on `http://localhost:8080`; `OPENWORKPLACE_APP_PORT` publishes
another port. See [Try it in a browser](#try-it-in-a-browser).

SMTP listens on `127.0.0.1:2525` and offers STARTTLS with a self-signed certificate made
at each start (`OPENWORKPLACE_TLS_SELF_SIGNED=true`, for trials: a client can encrypt but
not verify who it reached).

Create a tenant, an account and an address, using the
ids each command prints:

```bash
ow() { docker compose exec openworkplace openworkplace "$@"; }
ow tenant create
ow account create --tenant TENANT
ow address add --account ACCOUNT bob@example.com
```

Then give the account a **throwaway identity, for trials only**: a software device whose
secrets are plain files in the container, with a receive key valid for 30 days.

```bash
ow trial new /var/lib/openworkplace/trial
ow identity bind --account ACCOUNT --did DID --log /var/lib/openworkplace/trial/log.json
ow device add --account ACCOUNT /var/lib/openworkplace/trial/record.json
```

Send a message to the address, then read it:

```bash
ow mail list --account ACCOUNT --device /var/lib/openworkplace/trial/device.key
ow mail show MESSAGE --account ACCOUNT --device /var/lib/openworkplace/trial/device.key
```

## Try it in a browser

With Compose running, or [without Docker](#without-docker-for-the-server):

1. Open `http://localhost:8080`. Use that name, not `127.0.0.1`: passkeys are bound to it.
2. Choose **Sign in or create an account**, then **Create one**. Save the recovery key the
   page offers, make a passkey, continue, and sign in with it. In **trial mode** this makes
   an account with an address on `openworkplace.test`.
3. **Open the approval page** (a new tab). Add the device to your identity, check that the
   code matches, and approve with your passkey. The first tab then shows your mail.
4. Choose **Send me a sample message** and open it. Its remote image and tracking pixel are
   listed as blocked; nothing is loaded. To send mail of your own, use SMTP on
   `127.0.0.1:2525` to the address shown at the top, then choose **Refresh**.
5. Choose **Compose** (or press `c`), or **Reply** on an open message. Ctrl or ⌘ + Enter
   sends; **Shortcuts** lists the keys and turns them off. Attach files with the button or
   by dropping them on the message. What you write is saved as you go, and the **Drafts**
   mailbox lists it. **Sent** shows what became of
   each recipient: with the default sandbox mode, mail for other servers is captured, not
   sent, while addresses on this server receive it. A Docker image built before this step
   existed needs `docker compose up --build -d`.

The browser keeps its keys in its own storage, sealed under a key that cannot be exported
(what that does and does not protect: [docs/design.md](docs/design.md#keys-in-the-browser)).
A browser set up with an earlier version is upgraded on its next visit. Clearing site data, or a private window,
makes the next visit a new device, which cannot read earlier mail.

### Without Docker for the server

Needs Rust with the `wasm32-unknown-unknown` target, the `wasm-bindgen` command of the
version in `Cargo.lock` (`scripts/build-web.sh` says which) and a database prepared as in
[Database](#database).

```bash
scripts/build-web.sh dist/web
cargo build --release -p openworkplace-server --features embedded-hub
```

Run `openworkplace migrate`, then `openworkplace serve` with the settings under
[Web app](#web-app), `OPENWORKPLACE_WEB_DIR=dist/web`, `OPENWORKPLACE_TRIAL=true`,
`OPENWORKPLACE_BINDING_KEY_FILE`, and for SMTP on this machine only
`OPENWORKPLACE_SMTP_AUTH=none`. `scripts/web-smoke.mjs` does all of this, with a throwaway
database and a headless Chrome.

## Real identities

| Step | Command |
|---|---|
| Make the server's binding secret, once (Compose does this) | `openworkplace binding-key new FILE`, then set `OPENWORKPLACE_BINDING_KEY_FILE` |
| Bind an account to its owner's identity (permanent; check the DID with them) | `identity bind --account A --did did:kith:… [--log kel.json]` |
| Register a device's signed receive-key records (Kith spec 6.3.2) | `device add --account A record.json` |
| Take a newer key log, for example after a revocation | `identity update --account A [--log kel.json]` |
| List the keys new mail is sealed to | `identity show --account A` |

A key log file is the JSON array `kith kel` prints. Set `OPENWORKPLACE_KITH_HUB_URL` to
fetch logs from a Kith hub; mail is then deferred when a log has not been fetched within
`OPENWORKPLACE_KEY_LOG_MAX_AGE_SECS` (120). **Without a hub, a revocation has no effect
until you import the newer log.** The Kith CLI cannot make receive-key records yet.

## Database

Use two Postgres roles. The server must not run as the one that owns the tables.

```sql
CREATE ROLE ow_owner LOGIN;      -- then set both passwords, for example with \password
CREATE ROLE ow_app LOGIN;        -- no SUPERUSER, BYPASSRLS, CREATEROLE or membership in ow_owner
CREATE DATABASE openworkplace OWNER ow_owner;
```

| Setting | Meaning |
|---|---|
| `OPENWORKPLACE_DATABASE_URL_FILE` | URL of the runtime role (`serve` and every admin command). |
| `OPENWORKPLACE_DATABASE_OWNER_URL_FILE` | URL of the owner (`migrate` only), direct to the database, not through a transaction pooler. |
| `OPENWORKPLACE_DATABASE_RUNTIME_ROLE` | The role `migrate` grants to. Unset: whoever the runtime URL connects as. |

`OPENWORKPLACE_KEY_STATE_DIR` (default `key-state` in the blob directory) remembers outside
the database how far each key log, receive-key chain and shared key has been seen, so that
a database put back does not revive a revoked device. Do not restore it together with the
database ([docs/design.md](docs/design.md#key-state)). Revoking a device also deletes the
copies of message keys that were sealed to it.

Run `openworkplace migrate` before the first `serve` and after every upgrade. `serve` and
the other commands stop with `unsafe_database` if the schema is behind or the role could
cross tenants, and `/readyz` answers `503` with `"isolation": false` if that changes while
running. Before backing up or writing data migrations, read
[docs/design.md](docs/design.md#tenant-isolation).

## Web app

Build with the hub: `cargo build -p openworkplace-server --features embedded-hub`.

| Setting | Meaning |
|---|---|
| `OPENWORKPLACE_APP_LISTEN` | Web app, API, `/livez` and `/readyz` (`127.0.0.1:8080`). |
| `OPENWORKPLACE_PUBLIC_URL` | The origin browsers use, and the hub's issuer (`http://localhost:8080`). Choose it before the first passkey. |
| `OPENWORKPLACE_APP_ALLOW_INSECURE_PUBLIC` | `true` binds beyond loopback with an http public URL. Otherwise that needs https (from a TLS proxy). |
| `OPENWORKPLACE_WEB_DIR` | The web client's built files. |
| `OPENWORKPLACE_HUB_DATA_DIR` | Turns on the embedded hub and with it sign-in and the API. Back it up: it holds the hub's keys and the key logs. Not with `OPENWORKPLACE_KITH_HUB_URL`. |
| `OPENWORKPLACE_TRIAL`, `OPENWORKPLACE_TRIAL_DOMAIN` | `true`: a first sign-in makes an account and an address on the domain (`openworkplace.test`). |
| `OPENWORKPLACE_HTTP_LISTEN` | A further loopback listener for `/livez` and `/readyz` only (none). |

| `OPENWORKPLACE_SIGNUP` | Who may sign up on the hub: `open` or `invite` (`open` in trial mode, otherwise `invite`). |
| `OPENWORKPLACE_APP_BEHIND_PROXY` | `true` behind one reverse proxy, which names the client last in `X-Forwarded-For`. |
| `OPENWORKPLACE_APP_LIMITS` | Changes to the rate, connection and time limits ([defaults](docs/design.md#web-listener-limits)). |

Without trial mode a person signs up with an invitation (`openworkplace invite create`,
which prints a link that works once), and an administrator then binds an account to the
identity (`identity bind` with its key log, from `GET /v1/kel/DID`) before it can sign in.

## Sending mail

The server sends once it has an outbound secret, which encrypts queued messages and DKIM
private keys and is never stored in the database (Compose makes it):

```bash
openworkplace outbound-key new FILE    # then set OPENWORKPLACE_OUTBOUND_KEY_FILE
```

`OPENWORKPLACE_MAIL_MODE` chooses what leaves the machine. Recipients on this server are
always delivered locally, sealed to their devices.

| Mode | Mail for other servers |
|---|---|
| `sandbox` (default) | Nothing leaves. It is recorded as captured, and the sender sees that. |
| `relay` | All to one smart host over verified TLS. |
| `direct` | MX lookup and SMTP to each destination, STARTTLS when offered. Needs outbound port 25, a matching PTR record and DKIM keys. |

| Setting | Meaning |
|---|---|
| `OPENWORKPLACE_RELAY_HOST`, `_PORT` | The smart host (port 587, or 465 with implicit TLS). |
| `OPENWORKPLACE_RELAY_TLS` | `starttls` (default) or `implicit`. TLS is always required and the certificate verified. |
| `OPENWORKPLACE_RELAY_CA_FILE` | PEM authorities trusted besides the public ones. |
| `OPENWORKPLACE_RELAY_USERNAME_FILE`, `_PASSWORD_FILE` | `AUTH PLAIN` account; both or neither. |
| `OPENWORKPLACE_OUTBOUND_REQUIRE_TLS` | `true`: `direct` never sends in cleartext. |
| `OPENWORKPLACE_OUTBOUND_RECIPIENTS_PER_HOUR`, `_PER_DAY` | Per account (100, 500). |
| `OPENWORKPLACE_OUTBOUND_MAX_SIZE` | Largest message in octets (37748736, 36 MiB). |

DKIM keys are made per domain and published with the other records (trial mode makes the
trial domain's at start):

```bash
openworkplace dkim generate --tenant TENANT example.com
openworkplace dns records example.com     # with the database settings, includes the keys
```

A relay may sign for you; `direct` refuses to send for a domain without keys. Losing the
outbound secret loses queued mail and the DKIM keys. Limits of this version are in
[docs/design.md](docs/design.md#outbound-mail).

## Shared mailboxes

Needs the web app (the embedded hub, which keeps each organisation's grant log). The API a
client uses is in [docs/web-api.md](docs/web-api.md#shared-mailboxes-and-send-as); the
design in [docs/shared-mailboxes.md](docs/shared-mailboxes.md).

In the web app, with two accounts (two browser profiles):

1. Both open **Shared mailboxes**. The first creates the organisation (choose who can
   recover its keys, and accept the warning), then a shared mailbox such as
   `support@openworkplace.test`. Its key is made in that browser.
2. Under **Add a member**, look the second address up and compare the identity fingerprint
   with the one the second person sees at the top of their screen. Choose a role, how much
   earlier mail they get (none, the last 7, 30 or 90 days, or all) and whether they may
   send as the address.
3. Both pick the mailbox at the top left to read it. In **Compose**, **From** lists every
   address one may send from, and whether it is sent as it or on its behalf.
4. **Remove** a member to replace the key in the same step. "Remove access only" ends
   their access and leaves mail waiting until a manager chooses **Replace the key now**,
   which the app also offers when a key is due for another reason.
5. A member's other browser says it is waiting for the key. Their first browser, or a
   manager, sends it from **Devices waiting for keys**.

Delegating a person's own address has no screen yet (the API does it).

**Who holds the organisation's keys.** For now the server does (trial custody): one file
per tenant, readable by the server only, in `org-keys` under
`OPENWORKPLACE_HUB_DATA_DIR`. Whoever can read it can grant rights, and could grant
themselves keys to new mail of shared mailboxes; they cannot open stored mail. Back it up
with the hub's data. At setup an administrator chooses, with a warning, how the keys will
be kept once administrators can hold them (company administrators only, or also a
CarterTech recovery share). That choice is only recorded.

| Command | Does |
|---|---|
| `openworkplace org admin --account A` | List the account's identity as an administrator of its tenant. In trial mode the first person to set up an organisation becomes one without it. |
| `openworkplace org show --tenant T` | The organisation, its custody and the recorded choice. |
| `openworkplace org recovery --tenant T --choice admins_only\|cartertech_share [--accept-warning]` | Change the choice. Without the flag it prints the warning and changes nothing. |

Mail to a shared mailbox is deferred (`451`) while its sharing log was not confirmed in
the last 120 seconds, while it has no key, and after a reader or one of their devices is
removed, until a manager's device makes a new key.

## Files

In the web app choose **Files**. Names and contents are sealed in the browser: the server
sees the shape of the tree, padded sizes and times, and who wrote what. The design is
[docs/files.md](docs/files.md), the API [docs/web-api.md](docs/web-api.md#files).

1. **Make folder**, then **Upload files** or drop files on the list. A file of the same
   name becomes its next version. Choose a file to preview or download it, see and restore
   **Versions**, rename it, move it or put it in the **Trash**.
2. To share, open a folder's **Details**, then **Sharing**. This needs your organisation,
   which the first administrator sets up there (the same one as for shared mailboxes).
3. **Share this folder**, look someone up by address, compare their fingerprint and choose
   whether they may only view or also change. They see it under **Shared by** your address,
   earlier versions included. **Remove** takes their access away and replaces the folder's
   key in one step.

A PDF preview shows one page at a time, with page and zoom controls (Page Up, Page Down,
`+`, `-`, `0`). It runs [PDF.js](crates/openworkplace-web/vendor/pdfjs/README.md) in a
frame that can reach only its own files: nothing in a PDF runs, and its links cannot be
followed ([how](docs/files.md#pdf-preview)).

A browser sees the files of your own account that were uploaded after it was added (and
everything in folders whose keys it was sent). Limits: 2 GiB a file, 10 GiB an account.
What is not built is listed in [docs/files.md](docs/files.md#9-left-out).

## TLS and limits

| Setting | Meaning |
|---|---|
| `OPENWORKPLACE_TLS_CERT_FILE`, `OPENWORKPLACE_TLS_KEY_FILE` | PEM certificate chain (the server's first) and private key. Set both or neither. |
| `OPENWORKPLACE_TLS_SELF_SIGNED` | `true` makes a throwaway certificate at start, for trials. Not with the files. |
| `OPENWORKPLACE_SMTP_ALLOW_PLAINTEXT_PUBLIC` | `true` allows a non-loopback SMTP address without a certificate. |

A non-loopback SMTP address needs a certificate or the plaintext override. STARTTLS is offered, never required (RFC
3207 forbids requiring it of an MX), so a sender that does not ask for it still delivers in
cleartext, and the message's `Received` field says which happened (`ESMTP` or `ESMTPS`).
The certificate files are read again on `SIGHUP`, and within a minute of changing; a pair
that does not load is logged and the previous one stays.

The limits are fixed for now; see [docs/design.md](docs/design.md#smtp-listener).

## Develop

```bash
scripts/check.sh
```

That formats, lints, tests, builds the browser crates for wasm32 and runs
`scripts/smoke.sh`, which needs Docker for a throwaway Postgres, `python3` and `openssl`.
With Google Chrome and Node 22 or later it also runs `scripts/web-smoke.mjs`: the web client
in headless Chrome with virtual passkeys, two accounts sending to each other, sharing a
mailbox (with a second browser for one of them), previewing PDFs and sharing a folder of
files. The database tests run when
`OPENWORKPLACE_TEST_DATABASE_URL` is set (`scripts/test-db.sh`).

Apache-2.0. See [LICENSE](LICENSE).
