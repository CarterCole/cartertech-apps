-- Drafts (docs/drafts.md): each account's unsent messages, their sealed records, the
-- sealed files attached to them, and the wraps of their content keys. The server reads
-- none of what a draft says.

CREATE TABLE draft (
  tenant_no  int NOT NULL,
  account_no bigint NOT NULL,
  id         bytea NOT NULL CONSTRAINT draft_id CHECK (octet_length(id) = 16),
  revision   int NOT NULL CONSTRAINT draft_revision CHECK (revision >= 1),
  object_id  bytea NOT NULL CONSTRAINT draft_object CHECK (octet_length(object_id) = 16),
  record     bytea NOT NULL CONSTRAINT draft_record_len CHECK (octet_length(record) <= 524288),
  saved_at   bigint NOT NULL,               -- Unix seconds
  PRIMARY KEY (tenant_no, account_no, id),
  FOREIGN KEY (tenant_no, account_no) REFERENCES account (tenant_no, no)
);

-- One sealed file, kept as an object of its own. A row no draft took goes when its
-- object is swept.
CREATE TABLE draft_attachment (
  tenant_no  int NOT NULL,
  account_no bigint NOT NULL,
  content    bytea NOT NULL CONSTRAINT draft_attachment_content CHECK (octet_length(content) = 16),
  object_id  bytea NOT NULL,
  size       bigint NOT NULL CONSTRAINT draft_attachment_size CHECK (size > 0),
  written    boolean NOT NULL DEFAULT false,
  draft_id   bytea,
  PRIMARY KEY (tenant_no, account_no, content),
  FOREIGN KEY (tenant_no, account_no) REFERENCES account (tenant_no, no),
  FOREIGN KEY (tenant_no, object_id) REFERENCES object (tenant_no, object_id) ON DELETE CASCADE,
  FOREIGN KEY (tenant_no, account_no, draft_id) REFERENCES draft (tenant_no, account_no, id),
  CONSTRAINT draft_attachment_object UNIQUE (tenant_no, object_id)
);

-- Content keys of records and attachments, wrapped to the account's receive keys.
CREATE TABLE draft_wrap (
  tenant_no  int NOT NULL,
  account_no bigint NOT NULL,
  draft_id   bytea NOT NULL,
  object_id  bytea NOT NULL,
  key_id     bytea NOT NULL CONSTRAINT draft_wrap_key CHECK (octet_length(key_id) = 8),
  wrap       bytea NOT NULL CONSTRAINT draft_wrap_len CHECK (octet_length(wrap) = 95),
  PRIMARY KEY (tenant_no, account_no, object_id, key_id),
  FOREIGN KEY (tenant_no, account_no, draft_id)
    REFERENCES draft (tenant_no, account_no, id) ON DELETE CASCADE
);

DO $$
DECLARE
  name text;
BEGIN
  FOREACH name IN ARRAY ARRAY['draft', 'draft_attachment', 'draft_wrap']
  LOOP
    EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', name);
    EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', name);
    EXECUTE format('CREATE POLICY tenant_isolation ON %I '
      'USING (tenant_no = (SELECT openworkplace_tenant_no()))', name);
  END LOOP;
END $$;
