-- Outbound mail (docs/design.md, "Outbound mail"; docs/research/mail.md section 5).
--
-- Message content, the header section kept for bounces, the text of remote replies and
-- DKIM private keys are ciphertext under the key in OPENWORKPLACE_OUTBOUND_KEY_FILE,
-- which is not in this database. Envelope addresses are readable, as inbound routing is.

-- A message uploaded to be submitted.
CREATE TABLE upload (
  tenant_no  int NOT NULL,
  account_no bigint NOT NULL,
  id         bytea NOT NULL CONSTRAINT upload_id_len CHECK (octet_length(id) = 16),
  content    bytea NOT NULL,                     -- sealed with the server's key
  size       bigint NOT NULL,                    -- octets of the plaintext
  media_type text NOT NULL,
  created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
  expires_at timestamptz NOT NULL,
  PRIMARY KEY (tenant_no, account_no, id),
  FOREIGN KEY (tenant_no, account_no) REFERENCES account (tenant_no, no)
);

-- One accepted outbound message.
CREATE TABLE submission (
  tenant_no          int NOT NULL,
  account_no         bigint NOT NULL,
  id                 bigint NOT NULL,
  identity           int NOT NULL,               -- the sending address's mailbox
  email_id           bigint NOT NULL,            -- the sealed copy in Sent
  mail_from          text NOT NULL,
  size               bigint NOT NULL,
  content            bytea,                      -- sealed; null once every recipient is final
  headers            bytea,                      -- sealed; null once no report is owed either
  dsn_blobs          bytea[] NOT NULL DEFAULT '{}',
  report_lease_until timestamptz,
  created_at         timestamptz NOT NULL DEFAULT clock_timestamp(),
  expires_at         timestamptz NOT NULL,
  PRIMARY KEY (tenant_no, account_no, id),
  FOREIGN KEY (tenant_no, account_no) REFERENCES account (tenant_no, no),
  FOREIGN KEY (tenant_no, account_no, identity) REFERENCES mailbox (tenant_no, account_no, id)
);
CREATE INDEX submission_recent ON submission (tenant_no, account_no, created_at);

-- One recipient of a submission: SMTP outcomes are per recipient.
CREATE TABLE delivery (
  tenant_no    int NOT NULL,
  account_no   bigint NOT NULL,
  submission   bigint NOT NULL,
  address      text NOT NULL,                    -- normalized
  rcpt         text NOT NULL,                    -- as written, for RCPT TO
  domain       text NOT NULL,
  state        text NOT NULL CONSTRAINT delivery_state CHECK (state IN
                 ('queued', 'leased', 'frozen', 'delivered', 'relayed', 'captured', 'failed',
                  'expired', 'canceled')),
  attempts     int NOT NULL DEFAULT 0,
  next_attempt timestamptz NOT NULL DEFAULT clock_timestamp(),
  lease_token  bytea,
  lease_until  timestamptz,
  lease_losses int NOT NULL DEFAULT 0,
  reply_code   int,
  reply_status text,
  reply_text   bytea,                            -- sealed: a peer may quote anything
  mx           text,
  tls          text CONSTRAINT delivery_tls CHECK (tls IN ('none', 'unverified', 'verified')),
  signed       text[] NOT NULL DEFAULT '{}',     -- the DKIM selectors signed with
  notice       text CONSTRAINT delivery_notice CHECK (notice IN ('failed', 'delayed')),
  notices      int NOT NULL DEFAULT 0,           -- delay notices owed so far
  updated_at   timestamptz NOT NULL DEFAULT clock_timestamp(),
  PRIMARY KEY (tenant_no, account_no, submission, address),
  FOREIGN KEY (tenant_no, account_no, submission)
    REFERENCES submission (tenant_no, account_no, id) ON DELETE CASCADE
);
CREATE INDEX delivery_due ON delivery (tenant_no, next_attempt) WHERE state = 'queued';
CREATE INDEX delivery_open ON delivery (state) WHERE state IN ('queued', 'leased', 'frozen');
CREATE INDEX delivery_noticed ON delivery (tenant_no) WHERE notice IS NOT NULL;

-- DKIM signing keys. A selector of a domain has one key, whoever holds it, since DNS
-- publishes one.
CREATE TABLE dkim_key (
  tenant_no  int NOT NULL REFERENCES tenant (no),
  domain     text NOT NULL,
  slot       text NOT NULL CONSTRAINT dkim_slot CHECK (slot IN ('r1', 'r2', 'e1', 'e2')),
  public_key bytea NOT NULL,                     -- DER SubjectPublicKeyInfo, or 32 raw octets
  private    bytea NOT NULL,                     -- sealed
  created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
  PRIMARY KEY (tenant_no, domain, slot),
  CONSTRAINT dkim_selector UNIQUE (domain, slot)
);

ALTER TABLE change_log DROP CONSTRAINT change_kind;
ALTER TABLE change_log ADD CONSTRAINT change_kind
  CHECK (kind IN ('email', 'mailbox', 'recipient-key', 'submission'));

ALTER TABLE upload ENABLE ROW LEVEL SECURITY;
ALTER TABLE upload FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON upload
  USING (tenant_no = (SELECT openworkplace_tenant_no()));

ALTER TABLE submission ENABLE ROW LEVEL SECURITY;
ALTER TABLE submission FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON submission
  USING (tenant_no = (SELECT openworkplace_tenant_no()));

ALTER TABLE delivery ENABLE ROW LEVEL SECURITY;
ALTER TABLE delivery FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON delivery
  USING (tenant_no = (SELECT openworkplace_tenant_no()));

ALTER TABLE dkim_key ENABLE ROW LEVEL SECURITY;
ALTER TABLE dkim_key FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON dkim_key
  USING (tenant_no = (SELECT openworkplace_tenant_no()));

-- The queue's workers and the signer, which start without a tenant.
CREATE POLICY definer_lookup ON upload FOR SELECT TO CURRENT_USER USING (true);
CREATE POLICY definer_lookup ON submission FOR SELECT TO CURRENT_USER USING (true);
CREATE POLICY definer_lookup ON delivery FOR SELECT TO CURRENT_USER USING (true);
CREATE POLICY definer_lookup ON dkim_key FOR SELECT TO CURRENT_USER USING (true);

-- Which tenants have something for a queue worker to do, in no fixed order, so that one
-- tenant's burst does not starve the rest. Nothing but their ids.
CREATE FUNCTION openworkplace_outbound_work(at_most int)
  RETURNS TABLE (tenant uuid)
  LANGUAGE sql VOLATILE STRICT SECURITY DEFINER SET search_path = pg_catalog, pg_temp
BEGIN ATOMIC
  SELECT t.id FROM tenant t WHERE t.no IN (
    SELECT d.tenant_no FROM delivery d
      WHERE d.state = 'queued' AND d.next_attempt <= clock_timestamp()
    UNION SELECT d.tenant_no FROM delivery d
      WHERE d.state = 'leased' AND d.lease_until <= clock_timestamp()
    UNION SELECT s.tenant_no FROM submission s JOIN delivery d
        ON d.tenant_no = s.tenant_no AND d.account_no = s.account_no AND d.submission = s.id
      WHERE (d.state IN ('queued', 'frozen') AND s.expires_at <= clock_timestamp())
         OR (d.notice IS NOT NULL AND (s.report_lease_until IS NULL
             OR s.report_lease_until <= clock_timestamp()))
         OR s.created_at <= clock_timestamp() - interval '30 days'
    UNION SELECT u.tenant_no FROM upload u WHERE u.expires_at <= clock_timestamp())
  ORDER BY random() LIMIT least(greatest(at_most, 0), 1000);
END;

-- Signing and the DNS record generator: the keys of exactly this domain. The private
-- parts are sealed.
CREATE FUNCTION openworkplace_dkim_keys(wanted text)
  RETURNS TABLE (slot text, public_key bytea, private bytea)
  LANGUAGE sql STABLE STRICT SECURITY DEFINER SET search_path = pg_catalog, pg_temp
BEGIN ATOMIC
  SELECT k.slot, k.public_key, k.private FROM dkim_key k WHERE k.domain = wanted
  ORDER BY k.slot;
END;

REVOKE ALL ON FUNCTION openworkplace_outbound_work(int) FROM PUBLIC;
REVOKE ALL ON FUNCTION openworkplace_dkim_keys(text) FROM PUBLIC;
