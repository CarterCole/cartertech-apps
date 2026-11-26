-- Mail core, first slice (docs/research/storage.md section 10.1, cut down).
-- Every table of tenant data starts its primary key with (tenant_no, ...), which keeps
-- row-level security and distribution by account open for later.
-- Nothing here holds anything taken from a message's header or body.

CREATE TABLE tenant (
  no         int GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  id         uuid NOT NULL UNIQUE,
  created_at timestamptz NOT NULL DEFAULT clock_timestamp()
);

CREATE TABLE account (
  tenant_no    int NOT NULL REFERENCES tenant (no),
  no           bigint GENERATED ALWAYS AS IDENTITY UNIQUE,
  id           uuid NOT NULL UNIQUE,
  modseq       bigint NOT NULL DEFAULT 0,       -- the per-account change counter
  next_mailbox int NOT NULL DEFAULT 1,
  created_at   timestamptz NOT NULL DEFAULT clock_timestamp(),
  PRIMARY KEY (tenant_no, no)
);

CREATE TABLE mailbox (
  tenant_no        int NOT NULL,
  account_no       bigint NOT NULL,
  id               int NOT NULL,
  parent_id        int,
  role             text CONSTRAINT mailbox_role_name CHECK (role IN ('inbox', 'junk', 'trash', 'sent', 'drafts')),
  name             text NOT NULL,                -- system and address mailboxes only, so readable
  delivery_address text,
  modseq           bigint NOT NULL,
  PRIMARY KEY (tenant_no, account_no, id),
  FOREIGN KEY (tenant_no, account_no) REFERENCES account (tenant_no, no),
  CONSTRAINT mailbox_role UNIQUE (tenant_no, account_no, role),
  CONSTRAINT mailbox_address UNIQUE (tenant_no, account_no, delivery_address)
);

CREATE TABLE address (
  address    text NOT NULL,                      -- normalized: lower case
  domain     text NOT NULL,
  tenant_no  int NOT NULL,
  account_no bigint NOT NULL,
  mailbox_id int NOT NULL,
  also_inbox boolean NOT NULL DEFAULT true,
  CONSTRAINT address_global PRIMARY KEY (address),  -- one owner per address, all tenants
  FOREIGN KEY (tenant_no, account_no, mailbox_id) REFERENCES mailbox (tenant_no, account_no, id)
);
CREATE INDEX address_domain ON address (domain);

CREATE TABLE recipient_key (
  tenant_no  int NOT NULL,
  account_no bigint NOT NULL,
  key_id     bytea NOT NULL CONSTRAINT recipient_key_id_len CHECK (octet_length(key_id) = 8),
  public_key bytea NOT NULL CONSTRAINT recipient_key_len CHECK (octet_length(public_key) = 32),
  kind       text NOT NULL CONSTRAINT recipient_key_kind CHECK (kind IN ('device', 'recovery', 'org-reader', 'audit')),
  did        text,
  device     text NOT NULL,
  n          bigint NOT NULL,
  expires_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
  PRIMARY KEY (tenant_no, account_no, key_id),
  FOREIGN KEY (tenant_no, account_no) REFERENCES account (tenant_no, no)
);

-- One row per object in the blob store, committed before the first byte is written.
CREATE TABLE object (
  tenant_no  int NOT NULL,
  object_id  bytea NOT NULL CONSTRAINT object_id_len CHECK (octet_length(object_id) = 16),
  account_no bigint NOT NULL,
  state      text NOT NULL CONSTRAINT object_state CHECK (state IN ('pending', 'live', 'deleting')),
  size       bigint,
  created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
  PRIMARY KEY (tenant_no, object_id),
  FOREIGN KEY (tenant_no, account_no) REFERENCES account (tenant_no, no)
);
CREATE INDEX object_unfinished ON object (created_at) WHERE state <> 'live';

CREATE TABLE message (
  tenant_no       int NOT NULL,
  account_no      bigint NOT NULL,
  id              bigint NOT NULL,               -- received time in microseconds, unique in the account
  thread_id       bigint NOT NULL,
  received_at     bigint NOT NULL,               -- Unix milliseconds
  size            bigint NOT NULL,
  keywords        text[] NOT NULL,
  delivered_to    text NOT NULL,
  spf             text NOT NULL,
  dkim            text NOT NULL,
  dmarc           text NOT NULL,
  raw_object      bytea NOT NULL,
  raw_blob        bytea NOT NULL,                -- CID of the sealed raw object
  raw_sealed_size bigint NOT NULL,
  summary_object  bytea NOT NULL,
  summary         bytea NOT NULL,                -- sealed
  doc_object      bytea NOT NULL,
  doc             bytea NOT NULL,                -- sealed
  modseq          bigint NOT NULL,
  PRIMARY KEY (tenant_no, account_no, id),
  FOREIGN KEY (tenant_no, account_no) REFERENCES account (tenant_no, no),
  FOREIGN KEY (tenant_no, raw_object) REFERENCES object (tenant_no, object_id),
  CONSTRAINT message_raw_object UNIQUE (tenant_no, raw_object)
);

CREATE TABLE message_mailbox (
  tenant_no  int NOT NULL,
  account_no bigint NOT NULL,
  mailbox_id int NOT NULL,
  email_id   bigint NOT NULL,
  PRIMARY KEY (tenant_no, account_no, mailbox_id, email_id),
  FOREIGN KEY (tenant_no, account_no, mailbox_id) REFERENCES mailbox (tenant_no, account_no, id),
  FOREIGN KEY (tenant_no, account_no, email_id) REFERENCES message (tenant_no, account_no, id) ON DELETE CASCADE
);
CREATE INDEX message_mailbox_email ON message_mailbox (tenant_no, account_no, email_id);

-- Content keys wrapped to recipient keys. Removing a key deletes its wraps.
CREATE TABLE object_wrap (
  tenant_no  int NOT NULL,
  account_no bigint NOT NULL,
  object_id  bytea NOT NULL,
  key_id     bytea NOT NULL,
  email_id   bigint NOT NULL,
  wrap       bytea NOT NULL CONSTRAINT object_wrap_len CHECK (octet_length(wrap) = 95),
  PRIMARY KEY (tenant_no, account_no, object_id, key_id),
  FOREIGN KEY (tenant_no, account_no, email_id) REFERENCES message (tenant_no, account_no, id) ON DELETE CASCADE,
  FOREIGN KEY (tenant_no, account_no, key_id) REFERENCES recipient_key (tenant_no, account_no, key_id) ON DELETE CASCADE
);
CREATE INDEX object_wrap_key ON object_wrap (tenant_no, account_no, key_id);
CREATE INDEX object_wrap_email ON object_wrap (tenant_no, account_no, email_id);

CREATE TABLE change_log (
  tenant_no  int NOT NULL,
  account_no bigint NOT NULL,
  modseq     bigint NOT NULL,
  kind       text NOT NULL CONSTRAINT change_kind CHECK (kind IN ('email', 'mailbox', 'recipient-key')),
  object     bigint NOT NULL,                    -- email id, mailbox id, or the key id as a number
  op         text NOT NULL CONSTRAINT change_op CHECK (op IN ('created', 'updated', 'destroyed')),
  at         timestamptz NOT NULL DEFAULT clock_timestamp(),
  PRIMARY KEY (tenant_no, account_no, modseq, kind, object)
);
