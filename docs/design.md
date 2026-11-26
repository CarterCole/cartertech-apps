# OpenWorkplace design (first slice)

This records how the research in `docs/research/` and the owner's decisions in
[requirements.md](requirements.md) turn into code. Where an older report disagrees with a
later decision, the decision wins.

## First slice (milestone M1a)

> Run the server, create a tenant, an account and a device, send it mail over SMTP, then
> list and open that mail from the device. The server and its storage hold no readable
> content. Remote content in the message is never fetched.

Done when `scripts/smoke.sh` passes: it sends a message with a tracking pixel and a unique
canary string, reads it back with the device's key, shows the pixel as blocked, and finds
the canary nowhere in the database or the blob directory.

Then M1b (web client, passkey sign-in, JMAP, DNS setup check, Docker image), M1c (shared
mailboxes through Kith grants, outbound mail).

## Crates

| Crate | Job | Runs in the browser |
|---|---|---|
| `openworkplace-types` | ids, the sealed message record (summary and document), the readable metadata | yes |
| `openworkplace-sanitizer` | HTML mail to a safe render tree; lists remote content, loads none | yes |
| `openworkplace-dns` | record generator, ownership proof, setup check against a resolver trait | no (resolver), records yes |
| `openworkplace-store` | Postgres rows, blob store (directory or S3), change log | no |
| `openworkplace-mail` | SMTP receive, parse, authenticate, seal to recipients, store | no |
| `openworkplace-server` | the `openworkplace` binary: HTTP API, SMTP listener, admin CLI | no |
| `openworkplace-web` (M1b) | Leptos client | yes |

## Decisions that shape the code

| Topic | Decision |
|---|---|
| Identity and permissions | Kith (`openworkplace-phase1`): tokens carry `dev`; grants live in Kith; the server follows chartered hubs through `kith_core::hubs`. M1a authorizes only the account's own identity; shared containers use Kith grants in M1c. |
| Sealing | Kith vault v1 (`kith_core::vault`): each object sealed once under its own content key, the key wrapped with HPKE to every recipient key (devices, recovery kit, org recovery reader, audit certs). No account root key. Sender and subject are sealed. |
| Ingest | Authenticate, parse, seal and store before answering `250`. Plaintext exists only in memory. An account with no recipient key gets `451`, never unreadable or unsealed mail. |
| Stored message | Three sealed objects: `raw` (the RFC 5322 bytes, the truth), `doc` and `summary` (deterministic CBOR, JMAP property names). |
| Readable metadata | account, mailboxes, received time, size, keywords, envelope recipient, sender authentication results, object ids, wraps. Nothing from headers or body. |
| Folder = address | Each delivery address has a mailbox; mail is filed there and in Inbox. The envelope recipient is kept. |
| API | JMAP. Sealed accounts use a vendor capability (`https://apps.cartercole.net/ns/jmap/sealed`) rather than `urn:ietf:params:jmap:mail`. |
| Remote content | Never loaded by the server or by rendering. Approval and a proxy come with the web client. |
| Storage | Postgres 17 or later; blobs in a directory by default, S3-compatible as an option. |
| Naming | Crates `openworkplace-*`, settings `OPENWORKPLACE_*`, DNS labels `_openworkplace-challenge` and `openworkplace-r1`, `-r2`, `-e1`, `-e2` DKIM selectors. |
| Style | Rust 2024, `unsafe` forbidden, no `unwrap`, `expect`, indexing or `panic` outside tests, errors are enums with stable codes, settings from the environment with `*_FILE` secrets. |

## Kith dependency

Until Kith's `openworkplace-phase1` branch is pushed and tagged, the workspace depends on it
by path: `../../kith-openworkplace` (the local worktree). Replace this with a git
dependency on the tag before anyone else builds the project; CI and the Docker build need
it too.

## Known gaps in the first slice

- **Recipient keys are not yet verified against the identity's key log.** The server accepts
  a device's public key from an authenticated caller. Kith's signed receive-key records
  (spec §6) close this in M1b, before any real account.
- **Grants, hub charters and DPoP** are not enforced by the server yet.
- **No outbound mail, spam filtering, JMAP, web client or STARTTLS.** The Docker image has no
  health check yet (the image has no shell, and the server needs a `healthcheck` command).
- Slow SMTP clients can hold all message slots; S3, tenant row-level security and threading
  are not built.

## Status

M1a is done: `scripts/smoke.sh` passes, and the Docker image receives and reads mail.
