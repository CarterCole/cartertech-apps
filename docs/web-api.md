# Web API

What the web client calls. Everything is on one origin, `OPENWORKPLACE_PUBLIC_URL`
(default `http://localhost:8080`). Sign-in and the API exist only in a server built with
the cargo feature `embedded-hub` and given `OPENWORKPLACE_HUB_DATA_DIR`. The integration
test `crates/openworkplace-server/tests/web.rs` does everything below.

Open the app at exactly the public URL. Passkeys, cookies and the origin checks are tied
to it: `http://127.0.0.1:8080` is another origin than `http://localhost:8080`.

## Conventions

### Encodings and ids

| Thing | Form |
|---|---|
| "b64u" | base64url without padding |
| account id | `a` and 26 base32 characters |
| email id, mailbox id, thread id | a letter (`m`, `f`, `t`) and base32 |
| object id | 32 lower-case hex digits |
| blob id | a CIDv1 string (`b…`) |
| device id | as the key log has it (the hub makes `dev_xxxxxxxx`) |

Treat all ids as opaque strings.

### Cookies

All are set by the server; page scripts cannot read them. `fetch` sends them by default
on the same origin.

| Cookie | Set by | Attributes |
|---|---|---|
| `ow_session` (`__Host-ow_session` over https) | `/auth/callback`, `/api/session/device` | `HttpOnly; SameSite=Strict; Path=/; Max-Age=43200`; `Secure` over https |
| `ow_login` | `/auth/login` (cleared by `/auth/callback`) | `HttpOnly; SameSite=Lax; Path=/auth; Max-Age=600`; `Secure` over https |
| `kith_session` | the hub, at sign-in | the hub's own: `HttpOnly; SameSite=Lax; Path=/` |

A session lasts 12 hours from sign-in. Binding it to a device changes its value, not its
end.

### Every `POST` to `/api`, `/jmap` and `/auth`

| Header | Value |
|---|---|
| `X-OpenWorkplace-Request` | `1` (required) |
| `Content-Type` | `application/json` where there is a body |

The browser adds `Sec-Fetch-Site` and `Origin`; if present they must be `same-origin` and
the public URL. Otherwise `403` `csrf`. Hub routes (`/v1/…`, `/oauth/…`) do not need the
header.

### Errors

Every refusal outside a JMAP method response is `application/problem+json`:

```json
{"type": "about:blank", "status": 403, "code": "device_not_bound", "detail": "…"}
```

`code` is stable; `detail` is for people.

| Status | Code | When |
|---|---|---|
| 400 | `invalid_request` | The body is not of the documented shape. |
| 400 | `refused` | A receive-key record or key log was refused; `detail` says why. |
| 401 | `no_session` | No session cookie, or it ended or expired. Sign in again. |
| 403 | `csrf` | The header is missing or the request is not from this origin. |
| 403 | `device_not_bound` | The session has no device yet. Bind it. |
| 403 | `device_not_active` | The session's device was revoked. |
| 403 | `unknown_device` | Binding: the key log has no such software or hardware device. |
| 403 | `bad_signature` | Binding: the signature does not verify. |
| 404 | `not_found` | No such route or blob, not trial mode, or the server sends no mail. |
| 409 | `no_nonce` | Binding without a fresh nonce. |
| 409 | `no_recipient_key` | The sample cannot be sealed: no valid receive key. |
| 409 | `no_address` | The account has no delivery address. |
| 413 | `too_large` | An upload over `maxSizeUpload`. |
| 429 | `too_many_uploads` | The server is reading as many uploads as it takes at once; retry. |
| 500 | `server_error` | Failed here. |
| 503 | `stale_key_log` | The key log could not be refreshed; retry. |

API responses carry `Cache-Control: no-store`.

## First sign-in, in order

| # | Who | Call |
|---|---|---|
| 1 | client | `GET /api/session`. `401`: show "Sign in". `200`: go to the step its state calls for. |
| 2 | browser navigates | `GET /auth/login` → hub pages → `GET /auth/callback` → `/` |
| 3 | client | `GET /api/session`: `deviceId` is null until step 7. |
| 4 | client | Make the keys (once per browser and account), keep them in IndexedDB. |
| 5 | client and person | Join the device through the hub. |
| 6 | client | `GET /api/keys/receive`, then `POST /api/keys/receive`. |
| 7 | client | `POST /api/session/nonce`, sign, `POST /api/session/device`. |
| 8 | client | `GET /.well-known/jmap`, then JMAP. In trial mode, `POST /api/trial/sample` for a first message. |

On a later visit with a live session and `deviceId` equal to the stored device, go to 8.
After a new sign-in (a new session), the stored device only needs steps 6 (if its record
is expiring) and 7. If step 7 answers `unknown_device`, the stored device was revoked or
belongs to another identity: make new keys.

## Sign-in

### `GET /auth/login`

A page navigation (`location.assign("/auth/login")`), not `fetch`. Answers `303` to the
hub's `/oauth/authorize` with PKCE, `state` and `nonce`, and sets `ow_login`.

The hub shows its sign-in page, or returns at once if the browser is already signed in
there. A person without an account follows "Create one" to `/signup` (the passkey is
made there), comes back to the sign-in page and signs in with it. The client calls no
hub route for this.

### `GET /auth/callback`

The hub sends the browser here. The server exchanges the code, verifies the ID token
(EdDSA signature against the hub's JWKS, issuer, audience, expiry, nonce), finds or (in
trial mode) creates the account of the identity, sets `ow_session` and answers `303` to
`/`. On failure it answers `303` to `/?signin_error=CODE` without a session:

| `signin_error` | Meaning |
|---|---|
| `state_mismatch` | Not the answer to a sign-in this browser started, or it took over 10 minutes. |
| `wrong_issuer`, `refused_by_hub`, `token_exchange`, `invalid_id_token` | The hub's answer was not accepted. |
| `no_account` | Not trial mode, and no administrator made an account for the identity. |
| `server_error` | Failed here. |

### `GET /api/session`

```json
{
  "accountId": "a…",
  "did": "did:kith:…",
  "address": "u1a2b3c4d5e6f@openworkplace.test",
  "deviceId": null,
  "trial": true
}
```

`address` is the account's first delivery address, or null. `deviceId` is the device the
session is bound to; it is reported even if that device has since been revoked (the mail
routes then answer `device_not_active`).

### `POST /auth/logout`

No body. Ends the session, clears the cookie and answers
`{"hubLogoutUrl": "…/oauth/logout?client_id=…&post_logout_redirect_uri=…"}`. Navigate
there to end the hub's own sign-in too; the hub returns to `/`. Without that step the next
`/auth/login` signs in again without asking.

## Keys of this browser

| Key | Type | `did:key` form |
|---|---|---|
| Signing key | Ed25519 (or P-256) | the device's `key` |
| Receive key | X25519 | `kith_core::vault::encode_xkey` |

A **signature** (`Sig`) is JSON:

```json
{"signer": "did:key:z6Mk…", "alg": "Ed25519", "sig": "<b64u of the raw signature>"}
```

`alg` is `Ed25519`, or `ES256` for P-256 (64 bytes `r‖s`). `kith_core::keys::LocalSigner`
makes this from the message bytes.

## Joining the device (hub, Kith spec 7.13)

Same origin; the `kith_session` cookie goes along.

### 1. Open a request: `POST /v1/join`

```json
{"device": {
  "key": "did:key:z6Mk…",
  "xkey": "did:key:z6LS…",
  "name": "Firefox on Mac",
  "kind": "software",
  "aal": 1
}}
```

`name` is public (it goes into the key log): at most 40 characters, no control
characters. `kind` must be `software` with `aal` 1. Answer:
`{"id": "…", "url": "…/join/…", "expires_in": 900}`. At most 20 per client address an
hour.

### 2. The person claims and approves it

Open `url` (`/join/{id}`) in a new tab and keep this page polling. There the person
presses "Add it to my identity" (the hub calls `POST /v1/join/{id}/claim`), compares the
code with the one the client shows, and presses "Approve with your passkey"
(`POST /v1/join/{id}/approve`). If they are not signed in at the hub, the page asks for
the passkey first.

The code to show is the key's fingerprint: the first 6 bytes of
`SHA-256(the device's did:key string)` in hex, as `xxxx-xxxx-xxxx`
(`kith_core::util::key_fingerprint`; the request also reports it as `device.fingerprint`,
but compute it from your own key).

(A client may instead make these two calls itself: `claim` with body `{}`, then
`approve` with `{"webauthn": {"authenticator_data", "client_data_json", "signature"}}`
(each b64u) from `navigator.credentials.get` with challenge `SHA-256(message)`, `rpId` the
public URL's host and empty `allowCredentials`.)

### 3. Prove possession: poll, check, sign

Poll `GET /v1/join/{id}` about once a second:

```json
{
  "id": "…", "url": "…",
  "state": "waiting_for_identity",
  "did": null,
  "device": {"id": "dev_1a2b3c4d", "key": "…", "xkey": "…", "name": "…", "kind": "software",
             "aal": 1, "caps": ["session", "alias"], "fingerprint": "…"},
  "event": null, "message": null, "manage": null,
  "approvals": [], "approved": false, "pop": false,
  "expires_at": 0, "error": null
}
```

`state`: `waiting_for_identity` → (claimed) `waiting_for_approval` → `done`, or `failed`
(`error` says why). `404` means the request expired.

Once `state` is `waiting_for_approval` and `pop` is false, **check before signing**:

1. `did` equals the `did` of `GET /api/session`. Otherwise someone else claimed the
   request: stop.
2. `event` parses as a `kith_core::kel::Event` with that `did`, an `add_device` body, and
   exactly the device asked for (`key`, `xkey`, `name`, `kind`, `aal`).
3. `message` equals `event.signing_message()`. Sign that.

Then `POST /v1/join/{id}/pop` with `{"sig": Sig}`. The proof and the approval may arrive
in either order; with both, the hub appends the event and `state` becomes `done`. The
device id is `device.id`. Keep it with the keys.

## Receive keys

### `GET /api/keys/receive`

Needs a session. `{"records": [ReceiveKey, …]}`, every record of the account, by device
and number.

### `POST /api/keys/receive`

Needs a session (not yet a bound one: a record proves itself by its signature).

```json
{"records": [{
  "v": 1,
  "did": "did:kith:…",
  "device": "dev_1a2b3c4d",
  "n": 1,
  "xkey": "did:key:z6LS…",
  "nbf": 1795000000,
  "exp": 1797592000,
  "window": "all",
  "sig": {"signer": "<the device's key>", "alg": "Ed25519", "sig": "…"}
}]}
```

Build and sign with `kith_core::vault::rkey::ReceiveKey::next(did, device, previous,
xkey, nbf, exp, Window::All)?.sign(&signer)`; the signed message is
`signing_message()`. Times are Unix seconds. The first record has `n = 1` and no `prev`;
a later one has the next number and `prev` the digest of the one before. Answer:
`{"added": 1}` (0 if already registered). Refused (`400` `refused`) if unsigned, signed by
another key, for another identity, for an unknown or revoked device, out of sequence, or
expired.

**Mail is sealed only to registered, unexpired keys.** Register one right after joining
(30 days is a sensible life), and the next record before it expires; keep old private
keys to read old mail. An account with no valid key gets SMTP `451`.

## Binding the session to the device

### `POST /api/session/nonce`

No body. `{"nonce": "<b64u>", "expiresIn": 300}`. A new nonce replaces the old one.

### `POST /api/session/device`

Sign these UTF-8 bytes with the device's signing key. Lines are joined by `\n`, with none
at the end:

```text
openworkplace device binding v1
origin: http://localhost:8080
account: a…
did: did:kith:…
device: dev_1a2b3c4d
nonce: <the nonce string as received>
```

`origin` is the page's `location.origin`. Build the message in the client; sign nothing
the server hands over whole.

```json
{"deviceId": "dev_1a2b3c4d", "signature": {"signer": "…", "alg": "Ed25519", "sig": "…"}}
```

The server refreshes the key log from the hub, so a device that just joined is found. A
nonce serves one attempt. Success answers the same JSON as `GET /api/session` with
`deviceId` set, and **a new session cookie**.

## Trial sample

### `POST /api/trial/sample`

No body; bound session; trial mode only. Delivers a message with a remote image
(`images.sample.example`) and a tracking pixel (`pixel.tracker.example`) to the account's
address through the same ingest path as SMTP. `{"emailId": "m…"}`.

## JMAP

Every route here needs a bound session whose device is active.

### `GET /.well-known/jmap`

An RFC 8620 session object:

- `capabilities`: `urn:ietf:params:jmap:core` (`maxSizeRequest` 1048576,
  `maxCallsInRequest` 16, `maxObjectsInGet` 100, `maxSizeUpload`) and
  `https://apps.cartercole.net/ns/jmap/sealed` (`{}`).
- `accounts`: one, `{name: address, isPersonal: true, isReadOnly,
  accountCapabilities: {core: {}, sealed: {deviceId}}}`.
- Where the server sends mail, also the capability
  `…/ns/jmap/sealed/submission` ([Sending mail](#sending-mail)), `isReadOnly: false`,
  `maxSizeUpload` (default 37748736), `maxConcurrentUpload` 4, `maxObjectsInSet` 10.
  Otherwise `isReadOnly: true` and `maxSizeUpload` 0.
- `primaryAccounts` (sealed), `username`, `state`.
- `apiUrl`, `downloadUrl` (`…/jmap/download/{accountId}/{blobId}/{name}?type={type}`).
- `uploadUrl` (`…/jmap/upload/{accountId}/`). `eventSourceUrl` is listed because JMAP
  requires it; it does not exist.

### `POST /jmap/api`

An RFC 8620 `Request`, with the headers above:

```json
{
  "using": ["urn:ietf:params:jmap:core", "https://apps.cartercole.net/ns/jmap/sealed"],
  "methodCalls": [
    ["Email/query", {"accountId": "a…", "filter": {"inMailbox": "f…"},
      "sort": [{"property": "receivedAt", "isAscending": false}],
      "position": 0, "limit": 50, "calculateTotal": true}, "q"],
    ["Email/get", {"accountId": "a…",
      "#ids": {"resultOf": "q", "name": "Email/query", "path": "/ids"}}, "g"]
  ]
}
```

Answer: `{"methodResponses": [[name, arguments, callId], …], "sessionState": "…"}`
(`createdIds` echoed if sent).

Request errors (`400`, problem details, `type`
`urn:ietf:params:jmap:error:` + `notJSON`, `notRequest`, `unknownCapability` or `limit`
with `limit`). Method errors (`["error", {"type": …, "description"?: …}, callId]`):
`unknownMethod` (also when the method's capability is not in `using`),
`invalidArguments` (also unknown arguments and properties), `invalidResultReference`,
`accountNotFound`, `requestTooLarge` (also more than 4 MiB copied by result references),
`unsupportedFilter`, `unsupportedSort`, `serverFail`.

| Method | Capability | Notes |
|---|---|---|
| `Core/echo` | core | Returns its arguments. |
| `Mailbox/get` | sealed | `ids` null or a list; `properties`. |
| `Email/query` | sealed | `filter`: null or `{"inMailbox": id}`. `sort`: null or newest first as above (`isAscending: false` must be written). `position` (negative counts from the end), `limit` (capped at 100, echoed when the server set it), `calculateTotal`, `collapseThreads`. No `anchor`. |
| `Email/get` | sealed | `ids` required, at most 100; `properties`. |
| `Identity/get` | submission | [Sending mail](#sending-mail). |
| `EmailSubmission/get`, `/set` | submission | [Sending mail](#sending-mail). |

**Mailbox**: `id`, `name`, `parentId`, `role` (`inbox`, `junk`, `trash`, `sent`,
`drafts` or null), `sortOrder`, `totalEmails`, `unreadEmails`, `totalThreads`,
`unreadThreads`, `myRights` (read only), `isSubscribed`, `deliveryAddress` (set on the
mailbox of an address).

**Email**: only what the server can read, and the sealed content. There is no `from`,
`subject` or body property.

```json
{
  "id": "m…",
  "blobId": "b…",
  "threadId": "t…",
  "mailboxIds": {"f…": true},
  "keywords": {},
  "size": 1234,
  "receivedAt": "2026-11-27T10:00:00Z",
  "deliveredTo": "u…@openworkplace.test",
  "auth": {"spf": "none", "dkim": "none", "dmarc": "none"},
  "sealed": {
    "raw": {"objectId": "…", "size": 2345},
    "summary": {"objectId": "…", "data": "<b64u>"},
    "document": {"objectId": "…", "data": "<b64u>"},
    "wraps": [{"objectId": "…", "wrap": "<b64u, 95 bytes>"}]
  }
}
```

`wraps` holds only the wraps for receive keys of the session's device: normally three,
one per object. **It is empty for mail that arrived before the device had a key**; show
that the message cannot be read on this device.

### `GET /jmap/download/{accountId}/{blobId}/{name}`

The sealed raw object of a message (`blobId` of the email). Always
`application/octet-stream`, `Content-Disposition: attachment`, whatever `name` and `type`
say, since the bytes are ciphertext. `404` for another account's. Fetch it with `fetch`.

### Opening a message (in the client)

```rust
use openworkplace_types::seal::{self, PartKind};
// device: a kith_core::vault::ExchangeKey (the receive key the wraps are for)
let cbor = seal::open(&device, account_id, PartKind::Summary,
    summary_object_id, &summary_data, &wraps)?;
let summary = openworkplace_types::mail::Summary::decode(&cbor)?;
```

`wraps` are `openworkplace_types::meta::ObjectWrap` (decode the b64u). The document is
`PartKind::Document` with `Document::decode(&bytes, &blob_id)` (it may be compressed;
`decode` handles that). The raw message is `PartKind::Raw` over the downloaded bytes with
`sealed.raw.objectId`; check `BlobId::of(&bytes)` equals `blobId` first. Bodies are in the
raw message: the document's parts give their offsets and transfer encoding. With several
receive keys, try the one whose wrap is present (`seal::open` returns `NoWrap`
otherwise).

## Sending mail

Offered when the session resource has the capability
`https://apps.cartercole.net/ns/jmap/sealed/submission` (below, "submission"); put it in
`using`. Everything needs a bound session whose device is active, like the rest of JMAP.

It follows RFC 8620 section 6.1 and RFC 8621 sections 6 and 7. **The one difference:** the
server cannot read a sealed `Email`, so a submission is made from an **uploaded message**
(`blobId`), not an `emailId`. The server sees what you send in plaintext, as SMTP needs;
it keeps it encrypted with its own key and deletes it once every recipient is final.

The account capability (`accounts[id].accountCapabilities[submission]`):

```json
{
  "maxDelayedSend": 0,
  "submissionExtensions": {},
  "mailMode": "sandbox",
  "maxRecipients": 100,
  "maxRecipientsPerHour": 100,
  "maxRecipientsPerDay": 500
}
```

`mailMode` is `sandbox` (nothing leaves the server; say so on the compose screen), `relay`
or `direct`.

### To send or reply

1. `Identity/get`: choose who to send as.
2. Build the RFC 5322 message in the client.
3. `POST` it to the upload URL.
4. `EmailSubmission/set` with `identityId` and `blobId`.
5. Poll `EmailSubmission/get` (there is no push yet) and show `deliveryStatus`.

### `Identity/get`

`ids` null or a list; `properties`. One identity per delivery address of the account:

```json
{"id": "i…", "name": "", "email": "u1a2b3c4d5e6f@openworkplace.test", "replyTo": null,
 "bcc": null, "textSignature": "", "htmlSignature": "", "mayDelete": false}
```

There is no `Identity/set`: names and signatures belong to the client.

### The message

| Rule | Detail |
|---|---|
| Line endings | CRLF only; no NUL; no line over 998 octets. Bodies may hold 8-bit text (declare it); use base64 or quoted-printable to be safe with any relay. |
| Header fields | ASCII, without control characters. Encode other text by RFC 2047; use A-labels for domain names. |
| `From` | Exactly one field with one mailbox: `local@domain` or `Name <local@domain>` (the name atoms or a quoted string; no comments, groups or lists). It must be the identity's address, or it with a `+tag`. |
| `Sender` | If present, one mailbox the account may send as. |
| Once at most | `Date`, `Sender`, `Reply-To`, `To`, `Cc`, `Bcc`, `Message-ID`, `Subject`, `In-Reply-To`, `References`, `MIME-Version`, `Content-Type`, `Content-Transfer-Encoding`. |
| Refused | Any `Resent-` field. |
| Added | `Date` and `Message-ID`, when missing. |
| Removed | `Bcc` from what is sent (the sender's copy keeps it); `Return-Path`, `Received`, `Delivered-To`, `DKIM-Signature`, `ARC-*`, `Authentication-Results`, `X-OpenWorkplace-*` and the like, which only servers write. |
| Replying | Set `In-Reply-To` to the original's `Message-ID` and `References` to its `References` followed by that id (RFC 5322 section 3.6.4); both are in the decrypted document. They are sent and DKIM-signed as written. Marking the original `$answered` is not possible yet (no `Email/set`). |

### `POST /jmap/upload/{accountId}/`

The headers of every `POST` (`X-OpenWorkplace-Request: 1`, same origin), with the message
as the body and `Content-Type: message/rfc822`. Answers `201`:

```json
{"accountId": "a…", "blobId": "u…", "type": "message/rfc822", "size": 1234}
```

Errors: `401`, `403` (`csrf`, `device_not_bound`, `device_not_active`), `404` (another
account, or no submission here), `413` `too_large`, `429` `too_many_uploads`.

An upload is private to the account, is kept encrypted for an hour, is consumed by the
submission that uses it and cannot be downloaded. An account holds at most 20 uploads and
three times `maxSizeUpload`; the oldest go first.

### `EmailSubmission/set`

```json
["EmailSubmission/set", {
  "accountId": "a…",
  "create": {"c1": {
    "identityId": "i…",
    "blobId": "u…",
    "envelope": null
  }}
}, "s"]
```

| Property of `create` | Rule |
|---|---|
| `identityId`, `blobId` | Required. No other property but `envelope`; `emailId` is refused. |
| `envelope` | Null or left out: sender is `From`, recipients every address of `To`, `Cc` and `Bcc`, once each. Otherwise `{"mailFrom": {"email"}, "rcptTo": [{"email"}, …]}`; `mailFrom` must be the `From` address; no `parameters`. |

`created.c1` is the whole object below. `emailId` is the **Sent copy**, which the server
sealed to the account's devices (keyword `$seen`, in the `sent` mailbox, with `Bcc`) in
the same transaction that queued the message. If the request's outcome is unknown, send it
again: an upload sends only once (the second try answers `invalidProperties` on
`blobId`), and `EmailSubmission/get` shows what was queued.

SetErrors of `notCreated` (all have `description`):

| `type` | Extra | When |
|---|---|---|
| `invalidProperties` | `properties` | Unknown identity (`identityId`); the upload expired or was used (`blobId`); a malformed object or envelope. |
| `invalidEmail` | `properties` (the field) | The message breaks a rule above. |
| `forbiddenFrom` | | `From` or `Sender` is not an address the identity or account may send as. |
| `forbiddenMailFrom` | | `envelope.mailFrom` is not the author. |
| `forbiddenToSend` | | No device of the account has a valid receive key; in `direct` mode, the domain has no DKIM key. |
| `noRecipients` | | |
| `invalidRecipients` | `invalidRecipients` | Not ASCII `local@domain` with a dot in the domain. |
| `tooManyRecipients` | `maxRecipients` | Over 100. |
| `tooLarge` | `maxSize` | |
| `rateLimit` | | The hourly or daily recipient limit. The upload is kept. |
| `serverFail` | | |

`update` takes only `{"undoStatus": "canceled"}`: it withdraws the recipients still
waiting. `cannotUnsend` if a worker holds one, any has been delivered, or none waits. The
Sent copy stays. `destroy` answers `forbidden` (the server removes a finished submission
after 30 days). `ifInState` works. `onSuccessUpdateEmail` and `onSuccessDestroyEmail`
must be absent (`invalidArguments`). At most 10 creations and changes per call
(`requestTooLarge`).

### `EmailSubmission/get`

`ids` null (the newest 100) or at most 100; `properties`. There is no `/query` or
`/changes`.

```json
{
  "id": "s…",
  "identityId": "i…",
  "emailId": "m…",
  "threadId": "t…",
  "envelope": {"mailFrom": {"email": "ada@example.com", "parameters": null},
               "rcptTo": [{"email": "bob@remote.example", "parameters": null}]},
  "sendAt": "2026-11-27T10:00:00Z",
  "undoStatus": "final",
  "deliveryStatus": {
    "bob@remote.example": {
      "smtpReply": "250 2.0.0 Captured by sandbox mode: nothing left this server",
      "delivered": "unknown",
      "displayed": "unknown"
    }
  },
  "dsnBlobIds": [],
  "mdnBlobIds": [],
  "sealedDelivery": {
    "bob@remote.example": {
      "state": "captured",
      "attempts": 1,
      "nextAttempt": null,
      "mx": null,
      "tls": null,
      "dkimSelectors": ["openworkplace-r1", "openworkplace-e1"]
    }
  }
}
```

`undoStatus`: `pending` while recipients wait and none has gone (cancelling works),
`canceled`, or `final`.

`sealedDelivery` is the vendor detail to show people:

| `state` | `delivered` | Say |
|---|---|---|
| `queued`, `leased` | `queued` | Sending; after a failed attempt, `smtpReply` says why and `nextAttempt` when. |
| `frozen` | `queued` | Stuck; it will expire unless an operator acts. |
| `delivered` | `yes` | In a mailbox on this server. |
| `relayed` | `unknown` | Accepted by the next server. |
| `captured` | `unknown` | Sandbox: **not sent**. |
| `failed` | `no` | Refused. A bounce is in the Inbox. |
| `expired` | `no` | Not delivered in five days. A bounce is in the Inbox. |
| `canceled` | `no` | Withdrawn. |

`tls` is `none` (**sent in cleartext: show it**), `unverified` (encrypted, certificate not
verified), `verified` or null.

**Bounces** are ordinary sealed mail in the Inbox (`multipart/report`, RFC 3464, from
`mailer-daemon@` the sender's domain). `dsnBlobIds` are their `Email.blobId`s. A delivery
still waiting after 4 and after 24 hours is also reported (`Action: delayed`).

## Static files and headers

`OPENWORKPLACE_WEB_DIR` is served at `/`. A path without a `.` in its last segment that
names no file gets `index.html`. These paths are taken and cannot be files or client
routes: `/auth/`, `/api/`, `/jmap/`, `/.well-known/`, `/livez`, `/readyz`, and the hub's
`/oauth/`, `/join/`, `/enroll/`, `/handoff/`, `/v1/…`, `/whoami`, `/login`, `/signup`.

Every file and API response carries:

```text
Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval';
  style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self';
  font-src 'self'; manifest-src 'self'; worker-src 'self'; frame-src 'self';
  object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'
X-Content-Type-Options: nosniff
Referrer-Policy: no-referrer
X-Frame-Options: DENY
Cross-Origin-Opener-Policy: same-origin-allow-popups
Cross-Origin-Resource-Policy: same-origin
Strict-Transport-Security: max-age=31536000   (https only)
```

For the client: **no inline `<script>`** (load the `wasm-bindgen` glue from a file), no
`eval`, no outside hosts. A message goes into an `iframe` with `srcdoc` and a `sandbox`
without `allow-scripts`; it inherits this policy, so inline styles work and nothing remote
loads. The hub's pages carry the hub's own policy.

## The hub's routes served

Only sign-up, sign-in, the account page, key logs and device joining are served:
`/.well-known/openid-configuration`, `/.well-known/oauth-authorization-server`,
`/.well-known/jwks.json`, `/oauth/…`, `/signup`, `/login`, `/whoami`, `/join/…`,
`/enroll/…`, `/handoff/…`, `/v1/{signup,join,enroll,handoff,kel,profile,whoami,auth,account,work}`.
The hub's admin, directory, contact, domain, grant and policy routes are not. Sign-up is
limited to 5 attempts per client address an hour.
