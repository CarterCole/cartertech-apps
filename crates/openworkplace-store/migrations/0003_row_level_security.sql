-- Tenant isolation (docs/design.md, "Tenant isolation").
--
-- Every table of tenant data shows and takes only the rows of the tenant named by the
-- setting openworkplace.tenant, which the store sets with SET LOCAL at the start of each
-- transaction, so that nothing outlives the transaction (PgBouncer transaction pooling).
-- Unset or empty names no tenant: nothing is seen and nothing can be written.
-- FORCE holds the tables' owner to the same rule.
--
-- No data changes. The migration role must own the tables; it needs neither superuser
-- nor BYPASSRLS. What the runtime role may do is granted by `openworkplace migrate`.

-- The tenant of this transaction, or null.
CREATE FUNCTION openworkplace_tenant() RETURNS uuid
  LANGUAGE sql STABLE
  RETURN nullif(current_setting('openworkplace.tenant', true), '')::uuid;

-- Its number, or null, which matches no row.
CREATE FUNCTION openworkplace_tenant_no() RETURNS int
  LANGUAGE sql STABLE
BEGIN ATOMIC
  SELECT no FROM tenant WHERE id = openworkplace_tenant();
END;

-- A policy without WITH CHECK applies its USING to new rows too. The sub-select makes
-- the setting be read once per statement.
ALTER TABLE tenant ENABLE ROW LEVEL SECURITY;
ALTER TABLE tenant FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON tenant
  USING (id = (SELECT openworkplace_tenant()));

ALTER TABLE account ENABLE ROW LEVEL SECURITY;
ALTER TABLE account FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON account
  USING (tenant_no = (SELECT openworkplace_tenant_no()));

ALTER TABLE mailbox ENABLE ROW LEVEL SECURITY;
ALTER TABLE mailbox FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON mailbox
  USING (tenant_no = (SELECT openworkplace_tenant_no()));

ALTER TABLE address ENABLE ROW LEVEL SECURITY;
ALTER TABLE address FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON address
  USING (tenant_no = (SELECT openworkplace_tenant_no()));

ALTER TABLE account_identity ENABLE ROW LEVEL SECURITY;
ALTER TABLE account_identity FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON account_identity
  USING (tenant_no = (SELECT openworkplace_tenant_no()));

ALTER TABLE receive_key ENABLE ROW LEVEL SECURITY;
ALTER TABLE receive_key FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON receive_key
  USING (tenant_no = (SELECT openworkplace_tenant_no()));

ALTER TABLE object ENABLE ROW LEVEL SECURITY;
ALTER TABLE object FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON object
  USING (tenant_no = (SELECT openworkplace_tenant_no()));

ALTER TABLE message ENABLE ROW LEVEL SECURITY;
ALTER TABLE message FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON message
  USING (tenant_no = (SELECT openworkplace_tenant_no()));

ALTER TABLE message_mailbox ENABLE ROW LEVEL SECURITY;
ALTER TABLE message_mailbox FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON message_mailbox
  USING (tenant_no = (SELECT openworkplace_tenant_no()));

ALTER TABLE object_wrap ENABLE ROW LEVEL SECURITY;
ALTER TABLE object_wrap FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON object_wrap
  USING (tenant_no = (SELECT openworkplace_tenant_no()));

ALTER TABLE change_log ENABLE ROW LEVEL SECURITY;
ALTER TABLE change_log FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON change_log
  USING (tenant_no = (SELECT openworkplace_tenant_no()));

-- What must be found before the tenant is known, or across tenants, goes through the
-- SECURITY DEFINER functions below. They run as the migration role, which FORCE holds to
-- the policies too, so that role (and only it) gets exactly the access they need.
CREATE POLICY definer_lookup ON tenant FOR SELECT TO CURRENT_USER USING (true);
CREATE POLICY definer_lookup ON account FOR SELECT TO CURRENT_USER USING (true);
CREATE POLICY definer_lookup ON address FOR SELECT TO CURRENT_USER USING (true);
CREATE POLICY definer_lookup ON object FOR SELECT TO CURRENT_USER USING (true);
CREATE POLICY definer_claim ON object FOR UPDATE TO CURRENT_USER
  USING (state <> 'live') WITH CHECK (state = 'deleting');

-- Each has a fixed search_path, and a body bound to its tables when it is created.

-- Admin commands name an account only: whose is it?
CREATE FUNCTION openworkplace_account_tenant(wanted uuid) RETURNS uuid
  LANGUAGE sql STABLE STRICT SECURITY DEFINER SET search_path = pg_catalog, pg_temp
BEGIN ATOMIC
  SELECT t.id FROM account a JOIN tenant t ON t.no = a.tenant_no WHERE a.id = wanted;
END;

-- SMTP: where mail for exactly this address goes.
CREATE FUNCTION openworkplace_route(wanted text)
  RETURNS TABLE (tenant uuid, account uuid, mailbox_id int, also_inbox boolean, binding bytea)
  LANGUAGE sql STABLE STRICT SECURITY DEFINER SET search_path = pg_catalog, pg_temp
BEGIN ATOMIC
  SELECT t.id, a.id, d.mailbox_id, d.also_inbox, d.binding
  FROM address d
  JOIN tenant t ON t.no = d.tenant_no
  JOIN account a ON a.tenant_no = d.tenant_no AND a.no = d.account_no
  WHERE d.address = wanted;
END;

-- SMTP: whether any tenant has an address of this domain.
CREATE FUNCTION openworkplace_hosts_domain(wanted text) RETURNS boolean
  LANGUAGE sql STABLE STRICT SECURITY DEFINER SET search_path = pg_catalog, pg_temp
BEGIN ATOMIC
  SELECT EXISTS (SELECT 1 FROM address WHERE domain = wanted);
END;

-- The blob sweep: mark abandoned reservations as being deleted, at most 1000 a call,
-- and name their objects. A live object is never touched.
CREATE FUNCTION openworkplace_claim_abandoned_objects(older_than_secs double precision, at_most int)
  RETURNS TABLE (tenant uuid, object bytea)
  LANGUAGE sql VOLATILE STRICT SECURITY DEFINER SET search_path = pg_catalog, pg_temp
BEGIN ATOMIC
  -- The row lock and the state decide the race with a late commit: only one of them
  -- moves the row out of 'pending'.
  WITH old AS (
    SELECT tenant_no, object_id FROM object
    WHERE state <> 'live'
      AND (state = 'deleting'
           OR created_at <= clock_timestamp() - make_interval(secs => older_than_secs))
    ORDER BY created_at LIMIT least(greatest(at_most, 0), 1000) FOR UPDATE SKIP LOCKED)
  UPDATE object o SET state = 'deleting' FROM old, tenant t
  WHERE o.tenant_no = old.tenant_no AND o.object_id = old.object_id AND t.no = o.tenant_no
  RETURNING t.id, o.object_id;
END;

REVOKE ALL ON FUNCTION openworkplace_account_tenant(uuid) FROM PUBLIC;
REVOKE ALL ON FUNCTION openworkplace_route(text) FROM PUBLIC;
REVOKE ALL ON FUNCTION openworkplace_hosts_domain(text) FROM PUBLIC;
REVOKE ALL ON FUNCTION openworkplace_claim_abandoned_objects(double precision, int) FROM PUBLIC;
