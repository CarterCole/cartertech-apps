# OpenWorkplace

An open-source, sealed-by-default alternative to Google Workspace, built on
[Kith](https://github.com/CarterCole/kith). Mail first; files, calendar, tasks, contacts and
notes follow.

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
- The server side of the web app: the Kith hub embedded on the app's origin (passkey
  sign-up), sign-in, browser device enrolment and a JMAP mail API that returns sealed
  mail with the signed-in device's keys only. See [docs/web-api.md](docs/web-api.md). The
  web client itself is not built yet.
- A Docker image.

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

The web app listens on `http://localhost:8080` (use that name: passkeys are bound to
it), in **trial mode**: whoever signs up at `/signup` and then signs in at `/auth/login`
gets an account and an address on `openworkplace.test`. Until the web client is in the
image, `/` serves nothing; the sign-up, sign-in and API routes work.
`OPENWORKPLACE_APP_PORT` publishes another port.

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

Without trial mode an administrator binds an account to the identity (`identity bind`
with its key log) before it can sign in.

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

Apache-2.0. See [LICENSE](LICENSE).
