-- Sign-in to the web app (docs/design.md, "Web app and JMAP").

-- Browser sessions. The cookie names the tenant and a random secret; only the secret's
-- SHA-256 is kept. A session reaches mail only once `device` is set, by a signature of
-- that device over `nonce`.
CREATE TABLE web_session (
  tenant_no     int NOT NULL,
  account_no    bigint NOT NULL,
  token_hash    bytea NOT NULL CONSTRAINT web_session_hash_len CHECK (octet_length(token_hash) = 32),
  did           text NOT NULL,
  device        text,
  nonce         bytea CONSTRAINT web_session_nonce_len CHECK (octet_length(nonce) = 32),
  nonce_expires timestamptz,
  created_at    timestamptz NOT NULL DEFAULT clock_timestamp(),
  expires_at    timestamptz NOT NULL,
  PRIMARY KEY (tenant_no, token_hash),
  FOREIGN KEY (tenant_no, account_no) REFERENCES account (tenant_no, no)
);
CREATE INDEX web_session_account ON web_session (tenant_no, account_no, expires_at);

ALTER TABLE web_session ENABLE ROW LEVEL SECURITY;
ALTER TABLE web_session FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON web_session
  USING (tenant_no = (SELECT openworkplace_tenant_no()));

CREATE INDEX account_identity_did ON account_identity (did);

-- Sign-in: whose is this identity? Before the sign-in no tenant is known.
CREATE POLICY definer_lookup ON account_identity FOR SELECT TO CURRENT_USER USING (true);

CREATE FUNCTION openworkplace_identity_accounts(wanted text)
  RETURNS TABLE (tenant uuid, account uuid, binding bytea)
  LANGUAGE sql STABLE STRICT SECURITY DEFINER SET search_path = pg_catalog, pg_temp
BEGIN ATOMIC
  SELECT t.id, a.id, i.binding
  FROM account_identity i
  JOIN tenant t ON t.no = i.tenant_no
  JOIN account a ON a.tenant_no = i.tenant_no AND a.no = i.account_no
  WHERE i.did = wanted
  ORDER BY a.no LIMIT 16;
END;

REVOKE ALL ON FUNCTION openworkplace_identity_accounts(text) FROM PUBLIC;
