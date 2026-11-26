# OpenWorkplace

An open-source, sealed-by-default alternative to Google Workspace, built on
[Kith](https://github.com/CarterCole/kith). Mail first; files, calendar, tasks, contacts and
notes follow.

> **Status: early development. Do not use it for real mail.** SMTP has no STARTTLS yet, and
> device keys are not yet checked against the identity's key log.

## What works today

- Mail received over SMTP is parsed, sealed to each device key with Kith's vault and only
  then accepted. The database and blob store hold no message text, subject or sender.
- A device decrypts a message locally; the sanitizer shows it with every remote reference
  (including tracking pixels) blocked and listed.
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

SMTP listens on `127.0.0.1:2525`. Create a tenant, an account, an address and a device with
`tenant create`, `account create`, `address add`, `device new` and `device add`, send a
message to the address, then run `mail list` and `mail show`.

## Develop

```bash
scripts/check.sh
```

That formats, lints, tests, builds the browser crates for wasm32 and runs
`scripts/smoke.sh`, which needs Docker for a throwaway Postgres.

Apache-2.0. See [LICENSE](LICENSE).
