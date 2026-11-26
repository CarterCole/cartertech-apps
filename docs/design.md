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
the canary nowhere in the database or the blob directory. It also shows that an unsigned or
foreign receive key is refused and that mail is deferred once the device is revoked.

Then M1b (web client, passkey sign-in, JMAP, DNS setup check, Docker image), M1c (shared
mailboxes through Kith grants, outbound mail).

## Crates

| Crate | Job | Runs in the browser |
|---|---|---|
| `openworkplace-types` | ids, the sealed message record (summary and document), the readable metadata | yes |
| `openworkplace-sanitizer` | HTML mail to a safe render tree; lists remote content, loads none | yes |
| `openworkplace-dns` | record generator, ownership proof, setup check against a resolver trait | no (resolver), records yes |
| `openworkplace-store` | Postgres rows, blob store (directory or S3), change log | no |
| `openworkplace-mail` | SMTP receive, parse, authenticate, verify recipient keys, seal, store | no |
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

## Recipient keys

An account is bound to one Kith identity (`did:kith`). `openworkplace-mail`'s `Directory`
decides, at RCPT and again at ingest, which keys its mail is sealed to, using
`kith-core`'s verification.

| Source | Accepted when |
|---|---|
| Signing device | Its newest receive-key record valid now (spec 6.3.2): signed by the device's own key, the device active in the key log, the chain whole from `n = 1`. Without a record it gets nothing, even if the log names an `xkey` for it (stricter than Kith, which uses that as key 0). |
| Receive-only device (recovery kit, org recovery reader, audit cert) | Its `xkey` in the verified key log, which the manage policy signed. Kith refuses records for these, so none is registered. |

- **Registration** (`device add`) refuses unsigned records, another signer or identity, a
  revoked, unknown or receive-only device, a rollback, a gap, a second record with one
  number, and a newest record that has expired. Registering the same record again changes
  nothing. Older links of a chain may have expired.
- **Key log** updates (a file, or `GET /v1/kel/{did}` of the configured hub) must verify to
  the bound identity and extend the log held. Shorter and forked logs are refused, so a
  log imported from a file ahead of the hub's leaves the account stale until the hub has it.
- **Revocation.** With a hub, a log is fetched again when half the bound old, and when it
  was not confirmed within `OPENWORKPLACE_KEY_LOG_MAX_AGE_SECS` (120 s) delivery answers
  `451`. With file imports only, **a revocation takes effect only when someone imports the
  newer log.**
- **No valid key**, or anything that does not verify, answers `451`. A commit fails if the
  keys changed after the message was sealed.
- **The database is not trusted.** It holds copies, verified on every use. The bindings of
  account to identity and of address to account carry an HMAC made with the key in
  `OPENWORKPLACE_BINDING_KEY_FILE`, which is not in the database, so writing rows cannot
  add a recipient or move an address to another account. A running process also remembers
  the longest log and newest records it accepted and does not go back.

What someone who can **write to the database** can still do: delete or break rows (mail is
deferred or lost), and, across a server restart, restore an earlier state of one identity:
an older key log (which brings back a device revoked since, or drops a recovery kit added
since) or a shorter record chain (an earlier key of the same device, while unexpired). A
hub closes the key-log half of this; nothing yet keeps the record numbers across restarts.

What a **compromised server** (its process, host or binding key) can do: it receives every
inbound message in plaintext before sealing it, so it can read or copy new mail, seal it
to any key, ignore these checks, alter or drop it. These keys do not let it open mail
already stored, which needs a device's private key. Whoever runs `identity bind` chooses
whose keys read an account's mail, so check the DID with its owner.

Addresses made before migration `0002` have no binding and defer mail until `address add`
is run for them again; keys registered before it are dropped.

## Kith dependency

Until Kith's `openworkplace-phase1` branch is pushed and tagged, the workspace depends on it
by path: `../../kith-openworkplace` (the local worktree). Replace this with a git
dependency on the tag before anyone else builds the project; CI and the Docker build need
it too.

## Known gaps in the first slice

- **Recipient keys** (see "Recipient keys"): revoking a device stops new wraps but does not
  yet delete its old ones; record numbers are not remembered across a restart; an
  administrator imports records (devices cannot upload them, and the Kith CLI cannot make
  them); one hub, no witnesses, and logs are fetched only when mail or a command needs
  them. The binding key cannot be rotated.
- **Grants, hub charters and DPoP** are not enforced by the server yet.
- **No outbound mail, spam filtering, JMAP, web client or STARTTLS.** The Docker image has no
  health check yet (the image has no shell, and the server needs a `healthcheck` command).
- Slow SMTP clients can hold all message slots; S3, tenant row-level security and threading
  are not built.

## Status

M1a is done: `scripts/smoke.sh` passes, and the Docker image receives and reads mail.
