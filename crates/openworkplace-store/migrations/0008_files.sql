-- Files (docs/files.md, section 2): the tree of each account's files, their versions,
-- the parts their sealed content is stored in, the wraps of their content keys, and
-- which container account carries the keys and grants of a shared folder.
--
-- Names, media types and content are sealed. Who may read or change a row of a shared
-- folder is decided from the tenant's grant log, not here.

-- A shared folder's keys and grants hang on an account of their own, with no identity,
-- address or mail.
ALTER TABLE account DROP CONSTRAINT account_kind;
ALTER TABLE account ADD CONSTRAINT account_kind CHECK (kind IN ('person', 'shared', 'folder'));

-- The change counter of an account's files, apart from its mail's.
CREATE TABLE file_state (
  tenant_no  int NOT NULL,
  account_no bigint NOT NULL,
  seq        bigint NOT NULL DEFAULT 0,
  PRIMARY KEY (tenant_no, account_no),
  FOREIGN KEY (tenant_no, account_no) REFERENCES account (tenant_no, no)
);

CREATE TABLE file_node (
  tenant_no   int NOT NULL,
  account_no  bigint NOT NULL,
  id          bigint NOT NULL,
  parent_id   bigint,
  directory   boolean NOT NULL,
  version     int,                          -- the current one of a file
  name_object bytea NOT NULL CONSTRAINT file_node_name_object CHECK (octet_length(name_object) = 16),
  name        bytea NOT NULL CONSTRAINT file_node_name_len CHECK (octet_length(name) <= 4096),
  trashed_at  bigint,                       -- Unix seconds; hides what is under it too
  created_at  bigint NOT NULL,
  modified_at bigint NOT NULL,
  PRIMARY KEY (tenant_no, account_no, id),
  FOREIGN KEY (tenant_no, account_no) REFERENCES account (tenant_no, no),
  FOREIGN KEY (tenant_no, account_no, parent_id)
    REFERENCES file_node (tenant_no, account_no, id) DEFERRABLE INITIALLY DEFERRED,
  CONSTRAINT file_node_version CHECK (directory = (version IS NULL))
);

CREATE TABLE file_version (
  tenant_no      int NOT NULL,
  account_no     bigint NOT NULL,
  node_id        bigint NOT NULL,
  no             int NOT NULL CONSTRAINT file_version_no CHECK (no >= 1),
  info_object    bytea NOT NULL CONSTRAINT file_version_info_object CHECK (octet_length(info_object) = 16),
  info           bytea NOT NULL CONSTRAINT file_version_info_len CHECK (octet_length(info) <= 4096),
  content_object bytea NOT NULL CONSTRAINT file_version_content CHECK (octet_length(content_object) = 16),
  size           bigint NOT NULL,           -- sealed octets, all parts
  restored_from  int,
  by_did         text NOT NULL,
  by_device      text NOT NULL,
  created_at     bigint NOT NULL,
  PRIMARY KEY (tenant_no, account_no, node_id, no),
  FOREIGN KEY (tenant_no, account_no, node_id)
    REFERENCES file_node (tenant_no, account_no, id) ON DELETE CASCADE
);
CREATE INDEX file_version_content ON file_version (tenant_no, account_no, content_object);

-- One part of a file's sealed content, kept as an object of its own. A row of an upload
-- that no version took goes when its object is swept.
CREATE TABLE file_part (
  tenant_no      int NOT NULL,
  account_no     bigint NOT NULL,
  content_object bytea NOT NULL CONSTRAINT file_part_content CHECK (octet_length(content_object) = 16),
  idx            int NOT NULL CONSTRAINT file_part_idx CHECK (idx >= 0),
  object_id      bytea NOT NULL,
  size           bigint NOT NULL CONSTRAINT file_part_size CHECK (size > 0),
  written        boolean NOT NULL DEFAULT false,
  by_did         text NOT NULL,
  by_device      text NOT NULL,
  PRIMARY KEY (tenant_no, account_no, content_object, idx),
  FOREIGN KEY (tenant_no, account_no) REFERENCES account (tenant_no, no),
  FOREIGN KEY (tenant_no, object_id) REFERENCES object (tenant_no, object_id) ON DELETE CASCADE,
  CONSTRAINT file_part_object UNIQUE (tenant_no, object_id)
);

-- Content keys wrapped to recipient keys: the account's devices, or for what lies in a
-- shared folder the inbound key of one epoch of its ring.
CREATE TABLE file_wrap (
  tenant_no  int NOT NULL,
  account_no bigint NOT NULL,
  object_id  bytea NOT NULL,
  key_id     bytea NOT NULL CONSTRAINT file_wrap_key CHECK (octet_length(key_id) = 8),
  wrap       bytea NOT NULL CONSTRAINT file_wrap_len CHECK (octet_length(wrap) = 95),
  lineage    bigint,
  epoch      bigint,
  PRIMARY KEY (tenant_no, account_no, object_id, key_id),
  FOREIGN KEY (tenant_no, account_no) REFERENCES account (tenant_no, no),
  CONSTRAINT file_wrap_ring CHECK ((lineage IS NULL) = (epoch IS NULL))
);

-- Which container account carries the keys and grants of which folder. It is not shared
-- until `active`: then everything under the folder is wrapped to the container's ring.
CREATE TABLE folder_share (
  tenant_no  int NOT NULL,
  account_no bigint NOT NULL,              -- the container
  owner_no   bigint NOT NULL,
  node_id    bigint NOT NULL,
  owner_did  text NOT NULL,
  active     boolean NOT NULL DEFAULT false,
  PRIMARY KEY (tenant_no, account_no),
  CONSTRAINT folder_share_node UNIQUE (tenant_no, owner_no, node_id),
  FOREIGN KEY (tenant_no, account_no) REFERENCES account (tenant_no, no),
  FOREIGN KEY (tenant_no, owner_no, node_id)
    REFERENCES file_node (tenant_no, account_no, id) ON DELETE CASCADE
);

DO $$
DECLARE
  name text;
BEGIN
  FOREACH name IN ARRAY ARRAY['file_state', 'file_node', 'file_version', 'file_part',
    'file_wrap', 'folder_share']
  LOOP
    EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', name);
    EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', name);
    EXECUTE format('CREATE POLICY tenant_isolation ON %I '
      'USING (tenant_no = (SELECT openworkplace_tenant_no()))', name);
  END LOOP;
END $$;
