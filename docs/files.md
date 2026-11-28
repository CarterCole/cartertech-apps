# Files (first slice)

Documents and folders (R5), with version history (R17), sealed on the person's devices.
Decisions come from [requirements.md](requirements.md); sharing reuses the grant tree and
key rings of [shared-mailboxes.md](shared-mailboxes.md). The API is in
[web-api.md](web-api.md#files).

## 1. In brief

- A **node** is a file or a folder in one person's account. The server knows the tree; names,
  types and contents are sealed.
- A file's content is one Kith vault object, uploaded and downloaded in **parts**, so
  neither side holds a whole large file.
- Every save is a new **version**. Restoring one appends a version that points at the old
  content; history is never rewritten.
- **Trash** hides a node and what is under it. Only the owner removes it for good.
- A **shared folder** gets a container account with one Kith key ring and one `Mailbox`
  grant node. Everything under it is wrapped to the ring's inbound key.
- Removing a member needs a **new key lineage** before anything more is written there.

## 2. Data model

Migration `0008_files.sql`. Every table has `tenant_no`, forced row-level security and the
`tenant_isolation` policy.

| Table | Holds |
|---|---|
| `file_state` | the account's file change counter (the JMAP `state`), apart from mail's |
| `file_node` | id (chosen by the client, random), parent, kind, current version, sealed name record, trash time, times |
| `file_version` | node, number, sealed info record, content object id, sizes, who wrote it, which version it restored |
| `file_part` | content object id, part number, the blob object holding it, size, uploading identity and device |
| `file_wrap` | object id, key id, the 95-byte wrap, and for a shared folder its lineage and epoch |
| `folder_share` | container account, owner account, folder node, owner's DID, whether active |
| `account.kind` | adds `folder`: a container account with no identity, address or mail |

Parts are rows of the existing `object` table, so an upload that is never committed is
swept after 24 hours like an abandoned delivery.

### What the server can read

The tree (which node is in which), file or folder, version numbers, sealed sizes (padded to
Padmé classes), part sizes, times, who wrote each version, what is trashed, and who is
granted what. Not names, media types, exact sizes or content. Because names are sealed the
server cannot refuse two files of one name; clients show both and warn.

## 3. Sealing

`openworkplace_types::files`, used by the browser and the tests.

| Object | Sealed record (deterministic CBOR) | Stored |
|---|---|---|
| name | `{v, node, name}` | with the node |
| info | `{v, node, content, size, mediaType, modified}` | with the version |
| data | the file's bytes | parts in the blob store |

Context: `"openworkplace file v1" ‖ 0x00 ‖ owner account id ‖ 0x00 ‖ part` (`name`,
`info`, `data`). The records name their node and the info record its content object, so a
server that swaps rows is caught by the reader. Each object has its own content key.

Recipients (checked by the server, which accepts exactly these):

| Where the node is | Wrapped to |
|---|---|
| the owner's own files | every registered receive key of the owner's identity (devices of unlimited scope, recovery kit, readers), as personal mail |
| at or under a shared folder | the ring's current epoch inbound key, one wrap |

### Large files

Chunks of 64 KiB inside the object; a part is at most 8 MiB + 64 KiB of sealed bytes (the
client sends 4 MiB), at most 1,024 parts. The client seals and uploads one part at a time
from a `Blob` slice, and decrypts part by part into a `Blob` it offers for download only
after the final chunk verified, so a truncated or reordered download is never saved.
Limits: 2 GiB a file, 10 GiB of parts an account (not configurable yet).

## 4. Trash, moves and versions

- `trashed` marks one node; a node is *in the trash* if it or an ancestor is marked. Nothing
  in the trash takes writes except restoring it. A node cannot be restored into a trashed
  folder.
- Destroying needs a trashed node and the owner. It removes the subtree, its versions and
  their blobs.
- A write names the version it replaces (`baseVersion`); another writer's newer version
  answers `conflict`.
- Version history is kept whole (1,000 versions a file at most); no pruning yet.
- A move that changes which ring covers a node (into, out of or between shared folders)
  carries new wraps for every object of the moved subtree, history included. Only the owner
  can do it.

## 5. Sharing

A shared folder is a **container account** (kind `folder`) that carries only keys and
grants. The files stay in the owner's account, so sealing contexts never change.

```text
Tenant::"did:kith:<org>"
└ Account::"a<owner>"           the owner's person container (as for send-as)
   └ Mailbox::"a<container>"    one per shared folder; ring name = the same id
```

Kith knows only the `Mailbox` and `Identity` families, so a folder is a `Mailbox` node
(see "Kith gaps"). The owner of the person container owns the node, so the owner signs its
creation, grants and rekeys with a browser device key; the organisation key signs only the
person container, once.

| Role | Kith rights | May |
|---|---|---|
| viewer | `mayReadItems` | list, download, see versions |
| editor | viewer + `mayAddItems`, `mayRemoveItems` (and the seen and keyword rights the role brings) | also upload, new versions, make folders, rename, move within the folder, trash and restore |
| owner | everything | also share, remove, move across the boundary, destroy |

### Flows

1. **Share**: `POST /api/files/share {nodeId}` makes the container and the person container.
   The browser signs `node.create`, a first `node.rekeyed` and an inbound record, and shares
   the ring to its own devices (`POST /api/files/shared/{a}/ring`).
2. **Activate**: the browser rewraps every object under the folder to the inbound key
   (`POST /api/files/shared/{a}/wraps`). The request names the file state it was made from;
   it can be repeated. Until it succeeds the folder is not shared. The browser must be able
   to open every object under the folder.
3. **Add**: `POST /api/shared/{a}/members`, as for a mailbox, always with the whole history:
   someone given a folder sees its files.
4. **Another device** of a member or the owner gets its keys through `GET /api/shares/pending`.
5. **Remove**: `POST /api/shared/{a}/rekey` revokes and starts a lineage in one grant-log
   entry. Until a due rekey is done, writes under the folder answer `rekeyRequired`.

After a removal, new and changed objects are sealed to keys the removed person never held.
Objects sealed before keep their wraps: that person could have kept them, and the server
now refuses them.

Shared folders cannot be nested: a folder inside or containing a shared folder cannot be
shared, and a shared folder cannot be moved into one. A shared folder cannot be destroyed
while anyone else holds a grant on it.

## 6. API

JMAP under the vendor capability `https://apps.cartercole.net/ns/jmap/sealed/files`, in the
style of `draft-ietf-jmap-filenode` but not that capability: names and content are sealed,
so the server offers no name query, sort or collision handling. `FileNode/get`,
`FileNode/set`, `FileVersion/get`; parts by `PUT` and `GET` on
`/jmap/files/{accountId}/{objectId}/{part}`; sharing by the routes above. A member's
session lists each shared folder as an account.

## 7. Web client

Browse with breadcrumbs, new folder, upload by button and drag and drop, download, rename,
move, trash, version history with restore, sharing, "Shared with me". Previews of images
and text are drawn in `iframe sandbox=""` under `default-src 'none'; img-src data:`:
nothing in a file can run or load. What a file is comes from its bytes; SVG and HTML are
only ever shown as text. PDFs go to the [PDF preview](#pdf-preview).

A download is gathered as browser blobs and saved only after the last chunk verified.

### PDF preview

PDF.js (`pdfjs-dist` 6.5.438, [vendored as published](../crates/openworkplace-web/vendor/pdfjs/README.md))
in a sandboxed frame (owner decision, [requirements.md](requirements.md)). The frame is
`crates/openworkplace-web/pdf/`, the app's side of it `js/pdf-host.js`; no npm or bundler
is part of the build.

| Part | How |
|---|---|
| Isolation | `iframe sandbox="allow-scripts" allow=""`, never with `allow-same-origin`: an opaque origin, with no way to the app's page, storage, cookies or session |
| Its policy | Sent as the header of `/pdfjs/frame.html`: `sandbox allow-scripts; default-src 'none'; script-src` and `connect-src` the app's `/pdfjs/` only; `worker-src blob:`; `style-src` its one stylesheet; `frame-ancestors 'self'`. No `eval`, WebAssembly, images, forms or other requests. The `sandbox` directive keeps the origin opaque however the page is reached. |
| Headers | The server's only changes: `frame.html` may be framed by the app (`X-Frame-Options: SAMEORIGIN`), and the other files under `/pdfjs/` carry `Access-Control-Allow-Origin: *`, without credentials, because an opaque origin fetches them by CORS. They are the same public files for anyone. Everything else is served as before. |
| In and out | The file is decrypted and verified by the app, which sends its bytes by `postMessage`. The app hears only `ready`, `pages` (a whole number) and `error` (one of five codes, shown in the app's own words), each from that frame, of origin `null`, with exactly those fields. |
| What of a PDF acts | Nothing. PDF.js's scripting sandbox and QuickJS are not vendored, XFA is off, no annotation layer is made (annotations are painted, so no link or button exists), and attachments are not offered. |
| A bad file | Parsing runs in one worker and drawing in another (`OffscreenCanvas`), so the frame stays free to stop them: after 20 s for the document with its first page, or for a later page, and on any failure. The app removes the frame and says why; it also gives up itself after 30 s without a first page. Images over 32 million pixels are left out; a drawn page is at most 16 million pixels. |
| Viewing | One page at a time, read and drawn when asked for. Previous, next and a page number; zoom out, in and fit to width; Page Up, Page Down, `+`, `-`, `0`; a text layer for selection and screen readers; light and dark. A password-protected PDF is not opened. |

What it rests on, and does not do:

- A flaw that let a PDF run script in the frame would find one document's bytes there. The
  policy refuses requests elsewhere and the app's `frame-src 'self'` refuses navigating
  away, but browsers do not enforce a CSP on connection hints or WebRTC
  ([research/tracking.md](research/tracking.md)), so such script could still leak. Keeping
  PDF.js current is the defence.
- The frame has a process of its own where the browser isolates sandboxed frames (desktop
  Chrome). Elsewhere a hang of the frame's own thread, or its memory use, can slow or end
  the tab; the two workers keep the usual causes off that thread.
- A browser without `OffscreenCanvas` draws in the frame's thread, in slices.
- There is no memory limit but the browser's; the time limits bound how long a file works.

## 8. Build order

| # | Step |
|---|---|
| 1 | records and sealing, with tests |
| 2 | migration and store |
| 3 | server: capability, parts, tree, trash, versions |
| 4 | server: shared folders, rewrap, rekey |
| 5 | web client |
| 6 | headless-Chrome flows, documents |

All six are built. Tests: `openworkplace-types::files`, the server's
`tests/shared/files.rs`, the web client's `files` and `preview`, the server's `web` (the
PDF frame's headers and types), and the Files part of `scripts/web-smoke.mjs`: a PDF is
drawn (pixels and text), a PDF with scripts and links does nothing, a corrupt and an
endless one only show an error, the frame is refused everything but its files, and no
request leaves the app's origin. The PDF preview has not been run against the Docker image,
and only in Chrome.

## 9. Left out

- Giving a **new device the old files** of one's own account (it sees what is uploaded after
  it joined; a shared folder's keys do reach it). The same gap mail has.
- Copy, share links, upload-only links, external recipients without an account, shared
  drives owned by the organisation, nested shares, "stop sharing" (turning a shared folder
  back into a plain one).
- Search, thumbnails, offline replica, push (`FileNode/changes`), `/query`, WebDAV, quotas
  per tenant or configurable limits, version pruning and retention.
- Resuming a broken upload (it starts again; the parts are swept).
- In PDFs: search, printing, thumbnails, continuous scrolling, rotation, passwords,
  filling forms and following links. Previews above 32 MiB; office documents.
- Folder upload, selecting several items, thumbnails, sorting; a progress bar or cancel.
- The Files screen does not refresh itself. Keys for a member's new device are sent when
  the owner opens the folder's Sharing and presses the button.
- Server: uploads are not limited per identity beyond four at once in the process; parts
  of an abandoned upload count against the quota for a day. A folder removed for good
  leaves its empty container account and ring behind.
- Deleting wraps made to a device that is later revoked (as for mail).

## 10. Kith gaps

| Gap | Effect here |
|---|---|
| The hub validates grant operations against a fixed `RightsTable::mail()`; no `FileNode` family and no way to add one | folders are `Mailbox` nodes with mail's right names, and actions `Mailbox.get`, `Email.import`, `Email.destroy` stand for read, write and trash |
| Anything in [shared-mailboxes.md](shared-mailboxes.md#11-gaps-in-kith) that is still open | applies here too |
