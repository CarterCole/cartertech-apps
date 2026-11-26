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
- A Docker image (about 22 MB).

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
