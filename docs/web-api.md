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
| `ow_invite` | `/invite/{code}` | `HttpOnly; SameSite=Lax; Path=/; Max-Age=3600`; `Secure` over https |
| `kith_session` | the hub, at sign-in | the hub's own: `HttpOnly; SameSite=Lax; Path=/` |

A session lasts 12 hours from sign-in. Binding it to a device changes its value, not its
end.

### Every `POST` and `PUT` to `/api`, `/jmap` and `/auth`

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
| 403 | `invitation_required` | Sign-up without an open invitation. |
| 403 | `unknown_identity` | A key log of an identity nobody here knows. |
| 408 | `request_timeout` | The request took too long. |
| 429 | `rate_limited` | Too many of these from this client or account; `Retry-After` says when. A sign-in redirects to `/?signin_error=rate_limited`. A send over the account's rate is a `rateLimit` set error. |
| 429 | `too_many_uploads` | The server is reading as many uploads as it takes at once; retry. |
| 500 | `server_error` | Failed here. |
| | | Shared mailboxes and delegation have [their own codes](#errors-of-these-routes). |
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
- `accounts`: the session's own, `{name: address, isPersonal: true, isReadOnly,
  accountCapabilities: {core: {}, sealed: {deviceId}}}`, and any others it may use
  ([Accounts](#accounts)).
- Where the server sends mail, also the capability
  `…/ns/jmap/sealed/submission` ([Sending mail](#sending-mail)), `isReadOnly: false`,
  `maxSizeUpload` (default 37748736), `maxConcurrentUpload` 4, `maxObjectsInSet` 10.
  Otherwise `maxSizeUpload` 0.
- The capability `…/ns/jmap/sealed/files` and the accounts that have files
  ([Files](#files)). One's own account is then `isReadOnly: false`.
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
`accountNotFound`, `accountNotSupportedByMethod` (mail methods on an account the
session may only send from), `requestTooLarge` (also more than 4 MiB copied by result references),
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
`unreadThreads`, `myRights`, `shareWith`, `isSubscribed`, `deliveryAddress` (set on the
mailbox of an address). In a person's own account `myRights` is read only and `shareWith`
null. In a shared mailbox every mailbox has the rights the grant log gives on the
account's one node, and who may share also gets `shareWith`: other grantees' rights, keyed
by their DID. No method writes yet, whatever the rights say.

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

In a shared mailbox, `sealed` also has `"ring": {"lineage": 0, "epoch": 2}`, and `wraps`
holds the one wrap per object, to that epoch's inbound key
([Reading](#reading-shared-mail)).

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
 "bcc": null, "textSignature": "", "htmlSignature": "", "mayDelete": false,
 "sealedRights": ["maySendAs"]}
```

`sealedRights` (vendor) says how the address may be sent as: `maySendAs` for one's own;
for another account's, whichever of `maySendAs` and `maySendOnBehalf` is granted.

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
| `identityId`, `blobId` | Required. No other property but `envelope` and `sealedDraft`; `emailId` is refused. |
| `sealedDraft` | Null or left out, or `{"id", "revision"}`: the [draft](#drafts) the message was written as, removed when it is accepted. |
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

## Shared mailboxes and send-as

The design is [shared-mailboxes.md](shared-mailboxes.md); this is what the server
implements. The client side is `openworkplace_types::sharing`, used by the web client and by
`crates/openworkplace-server/tests/shared/mod.rs`.

A shared mailbox is an account without an identity. **Rights** are Kith object grants in
the tenant organisation's grant log (Kith spec 11). **Keys** are one Kith group ring per
mailbox (`kith_core::vault::ring`, `share`). The client signs its own operations, shares
and records with the **session's device key**; the server grants nothing by itself. All
types build for wasm32: `kith_core::grants`, `openworkplace_types::shared`,
`openworkplace_types::vault`.

Every route needs a bound session with an active device; `POST` and `PUT` need the CSRF
header. Something the caller has no grant on answers `404`, as if it did not exist.

### Ids and nodes

| Thing | Value |
|---|---|
| org | the tenant's `did:kith` |
| `Account::"shared"` | holds every shared mailbox and its identity |
| mailbox node | `{"type": "Mailbox", "id": <account id>}`; the ring's name (`group`) is the same id |
| identity node | `{"type": "Identity", "id": "i" + first 26 of lower-case base32(SHA-256(address))}` (`shared::identity_node`). Not the JMAP identity id. Check it names the address before signing. |
| person container | `{"type": "Account", "id": <account id>}`, owned by the person |
| DIDs | grants and shares name identities, never sets |

Roles: mailbox `viewer` (`Mailbox.mayReadItems`), `editor`, `manager`; identity
`Identity.maySendAs`, `Identity.maySendOnBehalf`. Who has `mayShare` is a **steward**.

### Signed objects

| Object | JSON | Signed |
|---|---|---|
| Operation | `kith_core::grants::SignedOp`: `{v: 1, org, id, iat, by, op, node, …, sigs}` | `SignedOp::sign` (`kith grant op v1`), exactly one signature, by the session's device; `by` is the session's DID; no `via` |
| Inbound record | `{v: 1, org, node, lineage, epoch, key, by: {did, device}, iat, sig}`; `key` is the did:key of the ring's `inbound_key(epoch)` | `InboundRecord::sign`: `openworkplace inbound key v1\norg: …\nnode: …\nlineage: …\nepoch: …\ndigest: <b64u SHA-256 of the canonical JSON without sig>` |
| Key share | Kith spec 6.3.1 bytes | `seal_share` |
| History grant | `kith_core::vault::share::HistoryGrant` | the session's device |
| Device scope | `DeviceScope` | the identity's **manage policy** (the passkey, a WebAuthn assertion over `signing_message()`) |

Make operation ids random (1 to 64 of `A-Za-z0-9_-`). **Send the same request again after
a failure**: operations already sequenced are recognised, and shares already stored are
skipped. A request with the same ids and other content is `409` `conflict`.

A **share upload**:

```json
{"did": "did:kith:…", "device": "dev_…", "keyId": "<16 hex>", "purpose": "join",
 "lineage": 0, "fromEpoch": 0, "since": null, "grantVersion": "<op id>",
 "share": "<b64u>"}
```

`purpose` is `join` or `lineage` (the current lineage) or `history` (this or an earlier
one; `since` in Unix seconds for a recent history, absent for all). `grantVersion` is the
id of the `grant.put` that gives the recipient the mailbox; required when the recipient is
another identity (`ShareOpts::with_grant`). `lineage` and `fromEpoch` repeat what the
statement inside says. At most 1000 per request, 4096 bytes each.

The server checks that the uploader may share (a steward, or the recipient's own
identity), that the recipient has a grant, an active device whose scope allows the
mailbox, and the registered receive key `keyId`, that the bytes are sealed to that key,
that the share was never stored before, and that a `history` share reaches no further than
the history grant of the uploading device, if it has one. **It cannot see inside**: the
recipient must check the statement with `open_share`.

### The organisation

`GET /api/org`:

```json
{"org": null, "isAdmin": false, "mayCreate": true,
 "custodyNotice": "Not in effect yet: this server holds the organisation keys itself …",
 "choices": [{"value": "admins_only", "warning": "…"},
             {"value": "cartertech_share", "warning": "…"}]}
```

With an org, `org` is `{did, custody: "server", keyRecovery, warning}`.

`POST /api/org` `{"keyRecovery": "admins_only", "acceptWarning": true}`: show the warning
of the choice **and the custody notice**, then send it. Answers as `GET`. In trial mode,
the first person of a tenant with no administrator becomes one; otherwise an
administrator is listed with `openworkplace org admin --account A`. Without
`acceptWarning`: `400` `warning_not_accepted`.

**Custody today.** The server makes the org and holds its keys (one file per tenant, mode
0600, under the hub's data directory). It can therefore grant rights, and could grant
itself keys to *new* mail; it cannot open stored mail. `keyRecovery` is recorded, bound to
the org row and changeable with `openworkplace org recovery`, and **has no effect yet**:
administrator-held keys, the offline recovery key and CarterTech's recovery share are not
built.

Being an administrator lets one create shared mailboxes and have the org sign their
managers, from a device with no scope. It gives no access to any mailbox by itself, though
an administrator may have the org sign them a manager, which the log shows.

### Create a shared mailbox

1. `POST /api/shared` `{"address": "support@example.com"}` (administrator). The domain
   must be the trial domain, or in other modes that of the administrator's own address.
   The org creates the two nodes and makes the caller `manager` of both.

   ```json
   {"accountId": "a…", "address": "…", "org": "did:kith:…",
    "node": {"type": "Mailbox", "id": "a…"}, "identityNode": {"type": "Identity", "id": "i…"},
    "grantVersion": "<id of the caller's manager grant>", "lineage": null}
   ```

   Mail to the address is deferred (`451`) until step 2.
2. In the client: `GroupKeyring::new(accountId)`, `temporal_key()`; seal a `join` share to
   each receive key of your own identity (`GET /api/directory?address=<yours>`); sign
   `node.rekeyed {node, ring: accountId, lineage: 0, reason: "shared"}` and
   `keys.attach {node, subject: you, version: grantVersion, lineage: 0}`; sign the inbound
   record of `temporal_key()`.
3. `POST /api/shared/{a}/ring` `{ops, shares, inbound}`. Answers the state.

Keep the ring (or at least the keys you hold) in IndexedDB: the server never has them.

### Change routes

`{ops: [], shares: [], inbound: null}`; each answers the state. All or nothing.

| Route | Operations taken | Also |
|---|---|---|
| `…/ring` | `node.rekeyed` (lineage 0), `grant.put`, `keys.attach` | `inbound` and at least one share required; only while there is no ring |
| `…/members` | `grant.put`, `keys.attach` | `inbound` optional (a new epoch of the current lineage); refused while a new key is due |
| `…/rekey` | `grant.revoke`, exactly one `node.rekeyed` (a later lineage), `grant.put`, `keys.attach` | `inbound` and at least one share of the new lineage; shares of those who may no longer read are deleted |
| `POST /api/grants` `{ops}` | `grant.put` on an `Identity` (send rights only); `grant.revoke` on an `Identity` or `Mailbox` | no keys |

A `grant.put` giving `mayShare` is refused: `POST /api/shared/{a}/managers` `{"did"}`
(administrator of the mailbox's tenant) has the org sign a manager of the mailbox and its
identity, and answers `{grantVersion}`; that manager still needs a share. Reading is not
narrowed by a `grant.put`: revoke and grant again.

**Add a member** (`…/members`). Look them up (`GET /api/directory`), verify their key log,
and have the person confirm the DID: the address-to-DID mapping is the server's word. By
the history chosen:

| History | Ring | Shares to each of their receive keys |
|---|---|---|
| none | `advance()`, publish its inbound record | `join` of the new epoch |
| since T | advance first if no epoch was published since T | `join` of the current key; `history` (`History::recent(T)`) of, per lineage, `at(first epoch published at or after T)` |
| all | none | `join` of the current key; `history` (`History::ALL`) of each lineage's earliest held key (`lineage_start()`) |

Operations: `grant.put` on the mailbox (role `viewer`) and `keys.attach` naming its id.

**Remove a member** (`…/rekey`): `grant.revoke` on the mailbox (and on the identity),
`node.rekeyed {lineage: l + 1, reason: "revoked"}`, a new ring
(`GroupKeyring::new(a)`, then `rekey()` l + 1 times), `lineage` or `join` shares to every
remaining reader's devices, the inbound record of (l + 1, 0). Access ends when the request
answers. The removed person keeps what they downloaded and the old keys.

**A new key is due** when the log says so (any revoked grant on the mailbox), a grant
expired, a device holding a current key was revoked or its scope no longer allows the
mailbox, or the publisher of a current inbound record lost either. Mail is deferred, and
`members` and `shares` answer `409` `rekey_required`, until any steward calls `…/rekey`
(no revocation needed, `reason: "device"`, `"revoked"` or `"cert"`). Leaving is
`grant.revoke` of one's own grant through `POST /api/grants`.

Also, a steward's client should publish a new epoch weekly (`…/members` with only
`inbound`) and rekey every 30 days.

### State

`GET /api/shared/{a}/state`, for whoever may read the mailbox:

```json
{
  "accountId": "a…", "address": "support@…", "org": "did:kith:…",
  "node": {…}, "grants": [{"node": {…}, "subject": {"did": "…"}, "rights": ["…"],
    "role": "viewer", "by": "…", "version": "…", "seq": 4, "keys": "attached"}],
  "identityNodes": [{"node": {…}, "identityId": "i…", "grants": [ … ]}],
  "lineage": 0,
  "ring": {"lineage": 0, "epoch": 2, "revision": 3, "rekeyDue": false, "reason": null},
  "inbound": [{"record": {…}, "publishedAt": 1795000000}],
  "currentKeyHolders": [{"did": "…", "device": "…"}],
  "keysStatus": "ok", "steward": true
}
```

`ring` is null before the first. `keys` is `pending` until a `keys.attach`. Warn while
fewer than two people or recovery kits are in `currentKeyHolders`.

### People, shares and new devices

| Route | Answer |
|---|---|
| `GET /api/directory?address=` | `{did, address, accountId, keyLog, receiveKeys, deviceScopes}` of a person. For an administrator or someone who may share something (`403` otherwise). |
| `GET /api/directory?did=` | The same, of an identity named on a node the caller may share (`404` otherwise): how a steward finds the remaining readers' keys. |
| `GET /api/shares` | `{shares: [{n, accountId, org, node, lineage, fromEpoch, purpose, since, grantVersion, keyId, share, uploader: {did, device}, uploaderScope}], deviceScope}`, those sealed to the session's device, with the newest scope record (or null) of each uploading device and of this one |
| `GET /api/shares/pending` | `{pending: [{accountId, did, device, keyId, lineage, epoch, grantVersion, own} or {accountId, rekeyDue: true}], identities: {did: {keyLog, receiveKeys, deviceScopes, …}}}`: readers' devices with no share of the current lineage that this session may serve (its own identity's; for a steward, everyone's) |
| `POST /api/shares` | `{accountId, shares, historyGrant?}` answers `{added}` |
| `POST /api/shares/{n}/reject` | `{accountId}`: delete a share this device could not accept, so that it is pending again |

A member's **new device** needs no grant operation. Another device of theirs seals it a
`join` share (and `history` shares, with a `HistoryGrant`, if the person chooses), or a
steward does.

**Open a share** with `open_share`: the sharer's key state from `GET /v1/kel/{did}`; as
`stewards`, those **you** compute from the verified grant log; both device scopes; your
`ShareLedger`, kept in IndexedDB since a share is accepted once. Open them in lineage
order. Check each inbound record against your key (`InboundRecord::matches`). Refuse and
`reject` anything that fails.

`GET /api/grant-log/{org}`: `{org, entries, heartbeat, keyLogs: {did: [events]}}`, the
whole log, to anyone a grant in it names and to the tenant's administrators. Follow it
with `kith_core::grants::Replica::apply_entry(&keyLogs, &NoDirectory, entry)` with
`policy.require_beacon = false`, and keep your newest `(seq, digest)` so that a shorter
log is refused. **Open question for the owner:** every grantee sees the whole log
(the design's recommendation, implemented here).

### Reading shared mail

Take a key you hold for `sealed.ring.lineage` whose revision is at or before
`sealed.ring.epoch`, derive `inbound_key(epoch)`, and open the parts as
[a person's message](#opening-a-message-in-the-client), with the shared account's id.
No such key: the mail is older than this device's access, or no share has arrived.

### Accounts

The JMAP session lists, besides one's own:

- **each shared mailbox one may read**: `isPersonal: false`, `isReadOnly` unless rights or
  an identity grant allow more, `accountCapabilities.sealed`:
  `{deviceId, node, org, keysStatus}`;
- **each account whose address one may send as**: with the submission capability, and no
  sealed capability unless also readable.

`keysStatus`: `ok` (this device has a share of the current lineage), `waiting` (none yet,
or no ring), `lost` (no active device of anyone holds a share: old mail is unrecoverable;
a steward may start a new lineage). A message in a lineage you hold no key for was sent
before your access.

A device with a **scope** (a list of containers) is not shown the person's own account at
all, `primaryAccounts` is then empty, and its own mail is no longer sealed to it. It sees
the shared mailboxes its list names (by mailbox id, or `shared` for all).

`PUT /api/device-scopes` `{"record": DeviceScope}`: the next number `n` for that device,
signed by the manage policy. Temporary devices (a scope signed by a device) are refused.

### Delegation: send-as and send-on-behalf

To delegate one's own address (the tenant must have an org, and one's account be in it):

1. `POST /api/identities` `{}`. The org creates your person container and answers
   `{identities: [{org, node, parent, address, identityId, created}]}`.
2. For each not `created`, sign `node.create {node, parent}` (no owner) and
   `POST /api/identities` `{"ops": [ … ]}`. The org's key cannot create or grant anything
   under your container.
3. `POST /api/grants` with `grant.put` on the identity node, subject the delegate,
   `rights: ["Identity.maySendAs"]` or `["Identity.maySendOnBehalf"]`, optional
   `cond: {exp, min_aal}`. Withdraw with `grant.revoke`.

For a shared identity, a manager does step 3.

The delegate finds the other account in the session. `Identity/get` on it lists the
identities granted; upload to its upload URL and `EmailSubmission/set` there. **Send-as**:
`From` is the identity's address (a `+tag` allowed) and no other `Sender`.
**On behalf**: `From` the identity, `Sender` one of the delegate's own addresses. A
message that does not match a right held is `forbiddenFrom`; `forbiddenToSend` while the
sharing log cannot be confirmed. The Sent copy, bounces and sending limits belong to the
identity's account. `EmailSubmission/get` and cancel on another's account cover only what
you submitted. Permission is checked again before each attempt to deliver: withdrawn (or
the device revoked), the message fails with `550 5.7.1`.

Reading or filing another person's mail is not offered.

### Errors of these routes

| Status | Code | When |
|---|---|---|
| 400 | `invalid_request` | Shape, or an operation, share or record that does not fit the state. |
| 400 | `warning_not_accepted` | `POST /api/org` without `acceptWarning`. |
| 400 | `refused` | A device scope record was refused. |
| 403 | `forbidden` | The grant log does not allow it, or a signature is not the session device's. |
| 403 | `device_scope` | This device's scope excludes it. |
| 403 | `domain_not_allowed` | A shared address on a domain the tenant may not use. |
| 404 | `not_found` | No such thing, for this caller. |
| 409 | `conflict` | The state changed, an id or epoch is used with other content: read the state and try again. |
| 409 | `share_exists` | The share is stored already. |
| 409 | `rekey_required` | A new lineage is due first. |
| 409 | `no_org` | The tenant has no organisation. |
| 409 | `address_taken` | The address belongs to someone else. |
| 429 | `rate_limited` | More than 300 changes or 4 MiB of shares an hour for one identity. |
| 503 | `stale_grants` | The sharing log was not confirmed within 120 s: retry. |

Not offered: restricting cross-tenant sharing (grants to people of other tenants are
allowed), administrator-held org keys, hubs other than the embedded one, `Email/set`.

## Files

The design is [files.md](files.md). Capability `https://apps.cartercole.net/ns/jmap/sealed/files`:
`{maxFileSize, maxPartSize, maxParts, maxSizeFileNodeName, maxNodes}`.

### Accounts

| Account | Under the capability | What it shows |
|---|---|---|
| one's own (`primaryAccounts`); none for a device limited to some containers | `{deviceId}` | all of one's files |
| each folder shared **with** the identity | `{deviceId, node, org, root, ownerDid, keysStatus}` | the folder `root` and what is in it; `root` has `parentId` null |

A folder one shares oneself is not a second account: it stays among one's own files.

### `FileNode/get`

`{accountId, ids?, properties?}`; `ids` null or left out gives every node (5,000 at most).
`state` is the owner's file state.

| Property | |
|---|---|
| `id`, `parentId` | `n…`; parent null at the top |
| `nodeType` | `file` or `directory` |
| `created`, `modified`, `trashed` | UTC dates; `trashed` null unless this node was put in the trash (what is under it is in the trash too) |
| `version`, `size` | a file's current version and the sealed length of its content |
| `sharedAs` | on one's own shared folder: `{accountId, active}` |
| `sealedTo` | the container account whose ring covers the node, or null: where writes under it are wrapped to |
| `myRights` | `{mayRead, mayWrite, mayShare, mayDestroy}` |
| `sealed` | below |

```json
{"account": "a… (the owner; part of every sealing context)",
 "name": {"objectId": "…", "data": "b64u"},
 "info": {"objectId": "…", "data": "b64u"},
 "content": {"objectId": "…", "parts": [4194304, 1203]},
 "wraps": [{"objectId": "…", "wrap": "b64u",
            "ring": {"account": "a…", "lineage": 0, "epoch": 0}}]}
```

`wraps` holds those to a ring (with `ring`) and, in one's own account, those to receive
keys of the session's device. Opening is `openworkplace_types::files`.

### `FileVersion/get`

`{accountId, ids}` (node ids of files, at most 100): every version, oldest first, as
`{nodeId, version, current, created, by: {did, device}, restoredFrom, size, sealed:
{account, info, content, wraps}}`.

### `FileNode/set`

`{accountId, ifInState?, create?, update?, destroy?}`, at most 10 objects. Each is made on
its own; `ifInState` answers `stateMismatch` for the method, or for an object if the files
change between them. Folders are created before what goes into them.

| Change | Members |
|---|---|
| create | `{id, parentId, nodeType, name: Record, version?: {info: Record, content}, wraps}`; `id` is a random `n…` the client chooses, since the sealed name carries it |
| rename | `{name: Record, wraps}` |
| move | `{parentId}`, with `wraps` for **every** name, info and content object of the subtree, all versions, when the ring covering it changes |
| new version | `{version: {info: Record, content, base}, wraps}`; `base` is the version replaced |
| restore | `{restore: {version, base}}` |
| trash, restore from it | `{trashed: true}` or `{trashed: false}`, alone |
| destroy | a node in the trash; owner only; removes the subtree and its blobs |

`Record` is `{objectId, data}`, at most 4,096 octets. `wraps` are `{objectId, wrap}`: exactly
one for each new or rewrapped object and each current recipient key. For one's own files
those are the keys of `GET /api/files/keys` for devices of unlimited scope (and receive-only
devices); under a shared folder the one inbound key of the ring's newest record. Content
must have been uploaded, whole, by the session's identity.

`SetError` types: `forbidden`, `notFound`, `invalidProperties`, `conflict` (another
version is current), `recipientsChanged` (wrap again), `rekeyRequired`, `noRecipientKey`,
`blobNotFound`, `stateMismatch`, `stillShared`, `overQuota`, `serverFail`.

### Parts

`PUT /jmap/files/{accountId}/{objectId}/{part}` (the CSRF header, raw octets) stores part
`part` (from 0) of the sealed content `objectId`: `201` `{size}`. Part 0 begins with the
object's header. A part is written once: `409` `part_exists` (upload again under a new
object id). `413` `too_large` or `over_quota` (10 GiB of parts an account), `429`
`too_many_uploads`, `403` `forbidden`. A content no version takes is removed after a day.

`GET` the same path returns a part of content that a visible node's version uses, as an
attachment. `404` otherwise.

### Sharing a folder

All `POST`, owner only, bound session with unlimited scope.

| Route | Body | Answers |
|---|---|---|
| `/api/files/share` | `{nodeId}` | `{accountId, org, node, parent, active}`: the container account and its `Mailbox` node under the owner's `Account` container (made by the org on first use). `409` `no_org` (make one, `POST /api/org`), `nested_share` |
| `/api/files/shared/{a}/ring` | `{ops, shares, inbound}`: `node.create` of `node` under `parent`, `node.rekeyed` (lineage 0), shares to one's own devices, the inbound record | the [state](#state) |
| `/api/files/shared/{a}/wraps` | `{ifInState, wraps}`: every object under the folder to the ring's inbound key | `{active: true}`. `409` `state_changed`, `recipients_changed`, `rekey_required` |

Then the routes of shared mailboxes work on the container: `state`, `members` (grant `viewer`
or `editor` with the whole history), `rekey`, `/api/shares`, `/api/shares/pending` (which
offers the owner's other devices with `grantVersion` null) and `/api/grants`.
`GET /api/files/keys` returns one's own `{did, accountId, keyLog, receiveKeys, deviceScopes}`.

## Drafts

The design is [drafts.md](drafts.md). Every route needs a bound session whose device has
unlimited scope (`403` `device_scope` otherwise); `PUT` and `DELETE` carry the headers of
every `POST`. Objects are sealed as parts `draft` and `att` of the account
(`openworkplace_types::{drafts, seal}`).

| Route | Body | Answers |
|---|---|---|
| `GET /api/drafts` | | `{drafts: [{id, revision, saved, record: {objectId, data}, attachments: [{objectId, size}], wraps: [{objectId, wrap}]}]}`, newest first; `saved` in Unix seconds, `size` the sealed length, `wraps` those to keys of the session's device |
| `PUT /api/drafts/{id}` | `{base, record: {objectId, data}, attachments: [objectId], wraps}` | `{revision}`. `id` is 32 hex digits the client chooses; `base` is the revision replaced, null to make the draft |
| `DELETE /api/drafts/{id}?revision=n` | | `{}`, also when there is no such draft |
| `PUT /api/drafts/attachments/{objectId}` | one whole sealed object, raw | `201` `{size}` |
| `GET /api/drafts/attachments/{objectId}` | | the sealed object of a file a draft has |

`wraps` of a save are exactly one for each current recipient key (those of
`GET /api/files/keys` for devices of unlimited scope, and receive-only devices) of the new
record and of each attachment the draft did not have. `record.data` is base64url, at most
512 KiB decoded.

Errors: `409` `conflict` (saved or removed elsewhere), `recipients_changed` (wrap again),
`no_recipient_key`, `attachment_gone` (not uploaded, another draft's, or removed),
`attachment_exists` (upload under a new object id), `too_many_drafts` (50); `413`
`too_large` (32 MiB sealed for an attachment), `over_quota` (200 MiB of attachments);
`429` `too_many_uploads`.

To send, build the message with the attachments in it, upload it, and name the draft in
the creation: `"sealedDraft": {"id", "revision"}`. It is removed in the transaction that
queues the message (when sending from another account, just after), if it still has that
revision.

## Static files and headers

`OPENWORKPLACE_WEB_DIR` is served at `/`. A path without a `.` in its last segment that
names no file gets `index.html`. These paths are taken and cannot be files or client
routes: `/auth/`, `/api/`, `/jmap/`, `/.well-known/`, `/livez`, `/readyz`, and the hub's
`/oauth/`, `/join/`, `/enroll/`, `/handoff/`, `/v1/…`, `/whoami`, `/login`, `/signup`,
`/invite/`.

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

Only what the hub's pages and the client use:

| Method | Paths |
|---|---|
| `GET` | `/.well-known/openid-configuration`, `/.well-known/oauth-authorization-server`, `/.well-known/jwks.json`, `/signup`, `/login`, `/whoami`, `/oauth/authorize`, `/oauth/logout`, `/oauth/consent`, `/join/{id}` (and `/qr.svg`), `/handoff/{id}` (and `/qr.svg`), `/v1/join/{id}`, `/v1/handoff/{id}`, `/v1/kel/{did}`, `/v1/work/{did}` |
| `POST` | `/whoami`, `/oauth/login`, `/oauth/consent`, `/v1/signup`, `/v1/signup/check`, `/v1/signup/{id}/key`, `/v1/signup/{id}/sig`, `/v1/work`, `/v1/join`, `/v1/join/invite`, `/v1/join/{id}/{claim,device,approve,pop}`, `/v1/handoff`, `/v1/handoff/{id}/{approve,deny,finish}`, `/v1/account/totp`, `/v1/account/totp/confirm` |
| `PUT` | `/v1/kel/{did}`, of an identity the hub holds or an account is bound to; else `403` `unknown_identity` |

Everything else under the hub's paths is `404` `not_found`. Sign-up is limited to 5
attempts per client address an hour by the hub, besides the
[server's limits](design.md#web-listener-limits). Where sign-up is by invitation,
`GET /signup` and the `POST /v1/signup…` calls need the cookie that `GET /invite/{code}`
sets, else `403` (`invitation_required`).
