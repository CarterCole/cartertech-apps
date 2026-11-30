# Attachments and drafts

A message being written is saved on the server sealed, with its attachments, so that it
survives a reload and can be taken up in another of the person's browsers. The API is in
[web-api.md](web-api.md#drafts).

## What is sealed

| Object | Sealed record | Stored |
|---|---|---|
| draft | `openworkplace_types::drafts::Draft` (CBOR): the fields as typed, the identity, the thread, and for each attachment its object, name, media type and size | in the `draft` row |
| attachment | the file's bytes | one object in the blob store |

Both use the sealing profile of mail ([seal.rs](../crates/openworkplace-types/src/seal.rs))
with the parts `draft` and `att`: each object has its own content key, wrapped to every
registered receive key of the account's identity, as personal mail is. Every save of a
draft is a new object under a new key. The record names its draft, so a server that swaps
rows is caught by the reader.

The server sees that a draft exists, its revision, when it was saved, and the sealed
sizes of the record and each attachment. Not the recipients, the subject, the text or a
file's name.

## Rules

- The client chooses a draft's id. A save names the revision it replaces; if another
  browser saved since, the answer is `conflict` and nothing changes.
- A save carries one wrap for each current recipient key of the new record, and of each
  attachment the draft did not have before.
- An attachment is uploaded first and belongs to one draft. One no draft takes is removed
  after a day; one a save leaves out is removed.
- Sending names the draft and its revision; the draft is deleted in the transaction that
  queues the message, if it still has that revision.
- Revoking a device deletes the wraps made to it, as for mail.
- Limits: 50 drafts an account, 50 attachments a draft, 32 MiB sealed for one
  attachment, 200 MiB of attachments an account. A message, attachments encoded, stays
  within the server's upload limit (36 MiB by default).

## Who has drafts

A session of a device with unlimited scope. A device limited to some containers keeps its
draft in the page's memory only, as before. Drafts of mail sent from a shared mailbox's
address are the writer's own.

## Left out

- A browser added after a draft was saved cannot open it until a browser that can saves it
  again, and then not the attachments added before (the history gap mail and files have).
- A server can give back an earlier revision of a draft; the client does not remember
  revisions across reloads.
- No push: the list of drafts is read when the mail is.
- Inline images, attaching from Files, resumable uploads.
- Drafts are not JMAP `Email` objects: the server cannot read them, so there is no
  `Email/set`.
