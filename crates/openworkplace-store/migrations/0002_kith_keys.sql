-- Recipient keys come from the account's Kith identity: its key log and signed
-- receive-key records (docs/design.md, "Recipient keys"). These rows are a copy that the
-- server verifies every time it reads them; nothing here is trusted by itself.

-- An account's identity. `binding` is the server's MAC over (account, did), made with a
-- key that is not in this database.
CREATE TABLE account_identity (
  tenant_no  int NOT NULL,
  account_no bigint NOT NULL,
  did        text NOT NULL,
  key_log    text NOT NULL,                      -- the key events, as JSON
  binding    bytea NOT NULL CONSTRAINT identity_binding_len CHECK (octet_length(binding) = 32),
  revision   bigint NOT NULL DEFAULT 1,          -- one more for every change of log or records
  PRIMARY KEY (tenant_no, account_no),
  FOREIGN KEY (tenant_no, account_no) REFERENCES account (tenant_no, no)
);

-- Signed receive-key records (Kith spec 6.3.2), every one of each device's chain.
CREATE TABLE receive_key (
  tenant_no  int NOT NULL,
  account_no bigint NOT NULL,
  device     text NOT NULL,
  n          bigint NOT NULL CONSTRAINT receive_key_n CHECK (n >= 1),
  record     text NOT NULL,                      -- the signed record, as JSON
  created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
  PRIMARY KEY (tenant_no, account_no, device, n),
  FOREIGN KEY (tenant_no, account_no) REFERENCES account_identity (tenant_no, account_no)
);

-- The server's MAC over (address, account). Null on rows from before this migration,
-- which receive no mail until the address is added again.
ALTER TABLE address ADD COLUMN binding bytea
  CONSTRAINT address_binding_len CHECK (octet_length(binding) = 32);

-- The unverified keys go. Wraps already made stay, so stored mail still opens.
ALTER TABLE object_wrap DROP CONSTRAINT object_wrap_tenant_no_account_no_key_id_fkey;
DROP TABLE recipient_key;
