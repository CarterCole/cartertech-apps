-- Shared mailboxes and send-as (docs/shared-mailboxes.md, section 3).
--
-- Rights are Kith grants in each tenant's grant log; nothing here says who may do what.
-- What is kept is the server's copy of that log, the sealed key shares and signed records
-- the hub does not keep, and the state of each shared mailbox's key ring. Every record
-- is verified when it is used.

-- A shared mailbox is an account without an identity.
ALTER TABLE account ADD COLUMN kind text NOT NULL DEFAULT 'person'
  CONSTRAINT account_kind CHECK (kind IN ('person', 'shared'));

-- A tenant's Kith org. `binding` is the server's MAC over the row, made with a key that
-- is not in this database, so that nobody who writes here can swap the org. `recovery`
-- is the administrator's choice for admin-held keys (not yet in effect while the server
-- holds them).
CREATE TABLE tenant_org (
  tenant_no  int NOT NULL REFERENCES tenant (no),
  org_did    text NOT NULL CONSTRAINT tenant_org_did UNIQUE,
  custody    text NOT NULL CONSTRAINT tenant_org_custody CHECK (custody IN ('server', 'admins')),
  recovery   text NOT NULL CONSTRAINT tenant_org_recovery
               CHECK (recovery IN ('admins_only', 'cartertech_share')),
  binding    bytea NOT NULL CONSTRAINT tenant_org_binding CHECK (octet_length(binding) = 32),
  created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
  PRIMARY KEY (tenant_no)
);

-- Who may set up shared mailboxes and ask the org to sign a manager. Bound like an
-- identity. Being listed here gives no access to any mailbox.
CREATE TABLE tenant_admin (
  tenant_no int NOT NULL REFERENCES tenant (no),
  did       text NOT NULL,
  binding   bytea NOT NULL CONSTRAINT tenant_admin_binding CHECK (octet_length(binding) = 32),
  PRIMARY KEY (tenant_no, did)
);

-- The server's copy of the grant log: after a restart, the hub's must extend it.
CREATE TABLE grant_entry (
  tenant_no int NOT NULL REFERENCES tenant (no),
  seq       bigint NOT NULL CONSTRAINT grant_entry_seq CHECK (seq >= 1),
  digest    text NOT NULL,
  entry     text NOT NULL,                        -- the signed entry, as JSON
  PRIMARY KEY (tenant_no, seq)
);

-- The current key state of a shared mailbox. `revision` is one more for every change.
CREATE TABLE ring (
  tenant_no  int NOT NULL,
  account_no bigint NOT NULL,
  lineage    bigint NOT NULL,
  epoch      bigint NOT NULL,
  revision   bigint NOT NULL DEFAULT 1,
  rekey_due  boolean NOT NULL DEFAULT false,
  reason     text,
  PRIMARY KEY (tenant_no, account_no),
  FOREIGN KEY (tenant_no, account_no) REFERENCES account (tenant_no, no)
);

-- The signed inbound-key records, one per lineage and epoch.
CREATE TABLE ring_inbound (
  tenant_no    int NOT NULL,
  account_no   bigint NOT NULL,
  lineage      bigint NOT NULL,
  epoch        bigint NOT NULL,
  record       text NOT NULL,
  published_at timestamptz NOT NULL DEFAULT clock_timestamp(),
  PRIMARY KEY (tenant_no, account_no, lineage, epoch),
  FOREIGN KEY (tenant_no, account_no) REFERENCES account (tenant_no, no)
);

-- Sealed key shares, which the server cannot open. What is beside them is the
-- uploader's word. `digest` refuses the same share twice.
CREATE TABLE ring_share (
  tenant_no       int NOT NULL,
  account_no      bigint NOT NULL,
  share_no        bigint GENERATED ALWAYS AS IDENTITY,
  lineage         bigint NOT NULL,
  from_epoch      bigint NOT NULL,
  did             text NOT NULL,
  device          text NOT NULL,
  key_id          bytea NOT NULL CONSTRAINT ring_share_key CHECK (octet_length(key_id) = 8),
  purpose         text NOT NULL CONSTRAINT ring_share_purpose
                    CHECK (purpose IN ('join', 'lineage', 'history')),
  since           bigint,
  grant_version   text,
  digest          bytea NOT NULL CONSTRAINT ring_share_digest CHECK (octet_length(digest) = 32),
  share           bytea NOT NULL CONSTRAINT ring_share_len CHECK (octet_length(share) <= 4096),
  uploader_did    text NOT NULL,
  uploader_device text NOT NULL,
  rejected        boolean NOT NULL DEFAULT false,
  created_at      timestamptz NOT NULL DEFAULT clock_timestamp(),
  PRIMARY KEY (tenant_no, account_no, share_no),
  CONSTRAINT ring_share_once UNIQUE (tenant_no, digest),
  FOREIGN KEY (tenant_no, account_no) REFERENCES account (tenant_no, no)
);
CREATE INDEX ring_share_recipient ON ring_share (tenant_no, account_no, did, device);

-- Device access scopes (Kith spec 6.3.4), newest number wins.
CREATE TABLE device_scope (
  tenant_no  int NOT NULL,
  account_no bigint NOT NULL,
  device     text NOT NULL,
  n          bigint NOT NULL CONSTRAINT device_scope_n CHECK (n >= 1),
  record     text NOT NULL,
  created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
  PRIMARY KEY (tenant_no, account_no, device, n),
  FOREIGN KEY (tenant_no, account_no) REFERENCES account_identity (tenant_no, account_no)
);

-- History grants (Kith spec 6.7.1): which device gave which device what history.
CREATE TABLE history_grant (
  tenant_no  int NOT NULL,
  account_no bigint NOT NULL,
  no         bigint GENERATED ALWAYS AS IDENTITY,
  device     text NOT NULL,
  record     text NOT NULL,
  created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
  PRIMARY KEY (tenant_no, account_no, no),
  FOREIGN KEY (tenant_no, account_no) REFERENCES account_identity (tenant_no, account_no)
);

-- Which sending address an `Identity` node names.
CREATE TABLE identity_node (
  tenant_no  int NOT NULL,
  node_id    text NOT NULL,
  account_no bigint NOT NULL,
  mailbox_id int NOT NULL,
  PRIMARY KEY (tenant_no, node_id),
  FOREIGN KEY (tenant_no, account_no, mailbox_id) REFERENCES mailbox (tenant_no, account_no, id)
);

-- Which inbound key a shared mailbox's message used.
ALTER TABLE message ADD COLUMN lineage bigint;
ALTER TABLE message ADD COLUMN epoch bigint;
ALTER TABLE message ADD CONSTRAINT message_ring CHECK ((lineage IS NULL) = (epoch IS NULL));

-- Who submitted, when it was not the account itself: checked again before sending.
ALTER TABLE submission ADD COLUMN actor_tenant uuid;
ALTER TABLE submission ADD COLUMN actor_account uuid;
ALTER TABLE submission ADD COLUMN actor_did text;
ALTER TABLE submission ADD COLUMN actor_device text;
ALTER TABLE submission ADD COLUMN on_behalf boolean NOT NULL DEFAULT false;
ALTER TABLE submission ADD CONSTRAINT submission_actor CHECK (
  (actor_tenant IS NULL) = (actor_account IS NULL)
  AND (actor_tenant IS NULL) = (actor_did IS NULL)
  AND (actor_tenant IS NULL) = (actor_device IS NULL));

ALTER TABLE change_log DROP CONSTRAINT change_kind;
ALTER TABLE change_log ADD CONSTRAINT change_kind
  CHECK (kind IN ('email', 'mailbox', 'recipient-key', 'submission', 'share', 'ring'));

DO $$
DECLARE
  name text;
BEGIN
  FOREACH name IN ARRAY ARRAY['tenant_org', 'tenant_admin', 'grant_entry', 'ring',
    'ring_inbound', 'ring_share', 'device_scope', 'history_grant', 'identity_node']
  LOOP
    EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', name);
    EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', name);
    EXECUTE format('CREATE POLICY tenant_isolation ON %I '
      'USING (tenant_no = (SELECT openworkplace_tenant_no()))', name);
  END LOOP;
END $$;

-- The grant log follower starts without a tenant.
CREATE POLICY definer_lookup ON tenant_org FOR SELECT TO CURRENT_USER USING (true);

-- Every tenant that has an org, with what the server checks before it follows its log.
CREATE FUNCTION openworkplace_orgs()
  RETURNS TABLE (tenant uuid, org_did text, custody text, recovery text, binding bytea)
  LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog, pg_temp
BEGIN ATOMIC
  SELECT t.id, o.org_did, o.custody, o.recovery, o.binding
  FROM tenant_org o JOIN tenant t ON t.no = o.tenant_no
  ORDER BY o.tenant_no;
END;

REVOKE ALL ON FUNCTION openworkplace_orgs() FROM PUBLIC;
