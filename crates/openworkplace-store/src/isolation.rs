//! The two database roles. [`migrate`] runs as the schema's owner and gives the runtime
//! role exactly what the store uses; [`PgStore::verify_isolation`] checks, as the
//! runtime role, that row-level security binds it.

use sqlx::postgres::PgConnectOptions;
use sqlx::{AssertSqlSafe, ConnectOptions, Connection, PgConnection, Row};

use crate::{Error, PgStore, Result};

static MIGRATIONS: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// Every table of tenant data, and the privileges of the runtime role on it.
const TABLES: [(&str, &str); 34] = [
    ("tenant", "SELECT, INSERT (id)"),
    (
        "account",
        "SELECT, INSERT (tenant_no, id, kind), UPDATE (modseq, next_mailbox)",
    ),
    ("mailbox", "SELECT, INSERT, UPDATE (modseq)"),
    ("address", "SELECT, INSERT, UPDATE (binding)"),
    (
        "account_identity",
        "SELECT, INSERT, UPDATE (key_log, revision)",
    ),
    ("receive_key", "SELECT, INSERT"),
    ("object", "SELECT, INSERT, UPDATE (state, size), DELETE"),
    ("message", "SELECT, INSERT"),
    ("message_mailbox", "SELECT, INSERT"),
    ("object_wrap", "SELECT, INSERT, DELETE"),
    ("change_log", "SELECT, INSERT"),
    (
        "web_session",
        "SELECT, INSERT, UPDATE (token_hash, device, nonce, nonce_expires), DELETE",
    ),
    ("upload", "SELECT, INSERT, DELETE"),
    (
        "submission",
        "SELECT, INSERT, UPDATE (content, headers, dsn_blobs, report_lease_until), DELETE",
    ),
    (
        "delivery",
        "SELECT, INSERT, UPDATE (state, attempts, next_attempt, lease_token, lease_until, \
         lease_losses, reply_code, reply_status, reply_text, mx, tls, signed, notice, notices, \
         updated_at)",
    ),
    ("dkim_key", "SELECT, INSERT"),
    ("tenant_org", "SELECT, INSERT, UPDATE (recovery, binding)"),
    ("tenant_admin", "SELECT, INSERT"),
    ("grant_entry", "SELECT, INSERT"),
    (
        "ring",
        "SELECT, INSERT, UPDATE (lineage, epoch, revision, rekey_due, reason)",
    ),
    ("ring_inbound", "SELECT, INSERT"),
    ("ring_share", "SELECT, INSERT, DELETE"),
    ("device_scope", "SELECT, INSERT"),
    ("history_grant", "SELECT, INSERT"),
    ("identity_node", "SELECT, INSERT"),
    ("file_state", "SELECT, INSERT, UPDATE (seq)"),
    (
        "file_node",
        "SELECT, INSERT, UPDATE (parent_id, version, name_object, name, trashed_at, \
         modified_at), DELETE",
    ),
    ("file_version", "SELECT, INSERT"),
    ("file_part", "SELECT, INSERT, UPDATE (written), DELETE"),
    ("file_wrap", "SELECT, INSERT, DELETE"),
    ("folder_share", "SELECT, INSERT, UPDATE (active), DELETE"),
    (
        "draft",
        "SELECT, INSERT, UPDATE (revision, object_id, record, saved_at), DELETE",
    ),
    (
        "draft_attachment",
        "SELECT, INSERT, UPDATE (written, draft_id), DELETE",
    ),
    ("draft_wrap", "SELECT, INSERT, DELETE"),
];

/// Tables of the server itself, which hold nothing of any tenant, and the runtime role's
/// privileges on them.
const SERVER_TABLES: [(&str, &str); 1] =
    [("signup_invitation", "SELECT, INSERT, UPDATE (used_at)")];

/// The record of applied migrations, which the runtime role reads and nothing more.
const HISTORY: &str = "_sqlx_migrations";

/// The functions the runtime role calls.
const FUNCTIONS: [&str; 10] = [
    "openworkplace_tenant()",
    "openworkplace_tenant_no()",
    "openworkplace_account_tenant(uuid)",
    "openworkplace_route(text)",
    "openworkplace_hosts_domain(text)",
    "openworkplace_claim_abandoned_objects(double precision, int)",
    "openworkplace_identity_accounts(text)",
    "openworkplace_outbound_work(int)",
    "openworkplace_dkim_keys(text)",
    "openworkplace_orgs()",
];

/// A role name as an SQL identifier.
fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// Bring the schema up to date with the migrations built into this crate, and give
/// `runtime_role` the privileges the store uses, taking away any others on these tables.
///
/// `owner_url` is of the role that owns the tables (or creates them); connect to the
/// database itself, not through a transaction pooler, as the migrator holds a session
/// lock. The runtime role must exist and must not be the owner or a member of it, which
/// a superuser counts as.
pub async fn migrate(owner_url: &str, runtime_role: &str) -> Result<()> {
    let options: PgConnectOptions = owner_url
        .parse::<PgConnectOptions>()?
        .disable_statement_logging();
    let mut owner = options.connect().await?;
    let member: Option<bool> = sqlx::query_scalar(
        "SELECT pg_has_role(oid, current_user, 'MEMBER') FROM pg_roles WHERE rolname = $1",
    )
    .bind(runtime_role)
    .fetch_optional(&mut owner)
    .await?;
    match member {
        None => {
            return Err(Error::Isolation(format!(
                "the runtime role {runtime_role} does not exist"
            )));
        }
        Some(true) => {
            return Err(Error::Isolation(format!(
                "the runtime role {runtime_role} is the migrating role, a member of it or a \
                 superuser; it must be a separate, restricted role"
            )));
        }
        Some(false) => {}
    }
    MIGRATIONS.run_direct(None, &mut owner, false).await?;
    grant(&mut owner, runtime_role).await?;
    owner.close().await?;
    Ok(())
}

async fn grant(owner: &mut PgConnection, role: &str) -> Result<()> {
    let role = quoted(role);
    let schema: String = sqlx::query_scalar("SELECT current_schema()::text")
        .fetch_one(&mut *owner)
        .await?;
    // One transaction, so a running server never finds a privilege missing.
    let mut statements = vec![format!(
        "GRANT USAGE ON SCHEMA {} TO {role}",
        quoted(&schema)
    )];
    let tables = TABLES.into_iter().chain(SERVER_TABLES);
    for (table, privileges) in tables.chain([(HISTORY, "SELECT")]) {
        statements.push(format!("REVOKE ALL ON TABLE {table} FROM {role}"));
        statements.push(format!("GRANT {privileges} ON TABLE {table} TO {role}"));
    }
    for function in FUNCTIONS {
        statements.push(format!("GRANT EXECUTE ON FUNCTION {function} TO {role}"));
    }
    let mut tx = owner.begin().await?;
    // Two migrations at once would otherwise collide on the catalog rows.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('openworkplace grants'))")
        .execute(&mut *tx)
        .await?;
    for statement in statements {
        sqlx::query(AssertSqlSafe(statement))
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Role attributes and predefined roles that get around row-level security, or lead to a
/// role that does: for the role in use, and every role it is a member of.
const ROLES: &str = "SELECT r.rolname::text AS name, r.rolsuper, r.rolbypassrls, \
       r.rolreplication, r.rolcreaterole \
     FROM pg_roles r \
     WHERE (pg_has_role(session_user, r.oid, 'MEMBER') \
            OR pg_has_role(current_user, r.oid, 'MEMBER')) \
       AND (r.rolsuper OR r.rolbypassrls OR r.rolreplication OR r.rolcreaterole \
            OR r.rolname IN ('pg_execute_server_program', 'pg_read_server_files', \
                             'pg_write_server_files')) \
     ORDER BY 1";

/// The state of the tables named in `$1`, and of any other table beside them that has a
/// `tenant_no`.
const STATE: &str = "WITH wanted AS ( \
       SELECT to_regclass(n)::oid AS oid, n AS name FROM unnest($1::text[]) n \
       UNION \
       SELECT c.oid, c.relname::text FROM pg_class c \
       JOIN pg_attribute a ON a.attrelid = c.oid AND a.attname = 'tenant_no' \
         AND NOT a.attisdropped \
       WHERE c.relkind IN ('r', 'p') AND c.relnamespace = \
         (SELECT relnamespace FROM pg_class WHERE oid = to_regclass('tenant'))) \
     SELECT w.name, c.oid IS NOT NULL AS present, \
       COALESCE(c.relrowsecurity AND c.relforcerowsecurity, false) AS forced, \
       COALESCE(pg_has_role(session_user, c.relowner, 'MEMBER') \
         OR pg_has_role(current_user, c.relowner, 'MEMBER') \
         OR pg_has_role(current_user, s.nspowner, 'MEMBER'), false) AS owned, \
       COALESCE(has_table_privilege(c.oid, 'TRUNCATE'), false) AS truncates, \
       COALESCE(has_table_privilege(c.oid, 'SELECT'), false) AS readable, \
       ARRAY(SELECT p.polname::text FROM pg_policy p \
         WHERE p.polrelid = c.oid AND p.polpermissive AND p.polname <> 'tenant_isolation' \
         AND EXISTS (SELECT 1 FROM unnest(p.polroles) r(id) WHERE CASE WHEN r.id = 0 THEN true \
           ELSE pg_has_role(current_user, r.id, 'MEMBER') END)) AS policies \
     FROM wanted w \
     LEFT JOIN pg_class c ON c.oid = w.oid \
     LEFT JOIN pg_namespace s ON s.oid = c.relnamespace \
     ORDER BY w.name";

impl PgStore {
    /// Succeeds only if row-level security binds the role this store connects as, on
    /// every table of tenant data, and the schema is current. Fails with
    /// [`Error::Isolation`], which says everything that is wrong. Reads only.
    pub async fn verify_isolation(&self) -> Result<()> {
        let mut c = self.pool.acquire().await?;
        let superuser: bool = sqlx::query_scalar(
            "SELECT bool_or(rolsuper) FROM pg_roles WHERE rolname IN (session_user, current_user)",
        )
        .fetch_one(&mut *c)
        .await?;
        if superuser {
            return Err(Error::Isolation(
                "the database role is a superuser, which row-level security does not bind; \
                 connect as the restricted runtime role"
                    .to_owned(),
            ));
        }
        let mut problems = Vec::new();
        for row in sqlx::query(ROLES).fetch_all(&mut *c).await? {
            let name: String = row.try_get("name")?;
            let attributes: Vec<&str> = [
                ("rolsuper", "SUPERUSER"),
                ("rolbypassrls", "BYPASSRLS"),
                ("rolreplication", "REPLICATION"),
                ("rolcreaterole", "CREATEROLE"),
            ]
            .into_iter()
            .filter(|(column, _)| row.try_get(*column).unwrap_or(true))
            .map(|(_, attribute)| attribute)
            .collect();
            let what = if attributes.is_empty() {
                "access to the server's files or programs".to_owned()
            } else {
                attributes.join(", ")
            };
            problems.push(format!(
                "the database role has or can take role {name}: {what}"
            ));
        }
        let names: Vec<&str> = TABLES.iter().map(|(table, _)| *table).collect();
        for row in sqlx::query(STATE).bind(names).fetch_all(&mut *c).await? {
            let table: String = row.try_get("name")?;
            if !row.try_get::<bool, _>("present")? {
                problems.push(format!(
                    "table {table} is missing: run `openworkplace migrate`"
                ));
                continue;
            }
            if !row.try_get::<bool, _>("forced")? {
                problems.push(format!(
                    "table {table} does not force row-level security: run `openworkplace migrate`"
                ));
            }
            if row.try_get("owned")? {
                problems.push(format!(
                    "the database role owns table {table} or its schema, or is a member of \
                     the role that does"
                ));
            }
            if row.try_get("truncates")? {
                problems.push(format!(
                    "the database role may TRUNCATE table {table}, which no policy limits"
                ));
            }
            if !row.try_get::<bool, _>("readable")? {
                problems.push(format!(
                    "the database role may not read table {table}: run `openworkplace migrate` \
                     for this role"
                ));
            }
            for policy in row.try_get::<Vec<String>, _>("policies")? {
                problems.push(format!(
                    "policy {policy} on table {table} also applies to the database role"
                ));
            }
        }
        let readable: bool = sqlx::query_scalar(
            "SELECT COALESCE(has_table_privilege(to_regclass($1)::oid, 'SELECT'), false)",
        )
        .bind(HISTORY)
        .fetch_one(&mut *c)
        .await?;
        let applied: Option<i64> = if readable {
            sqlx::query_scalar("SELECT max(version) FROM _sqlx_migrations WHERE success")
                .fetch_one(&mut *c)
                .await?
        } else {
            None
        };
        let latest = MIGRATIONS.iter().map(|m| m.version).max();
        if applied < latest {
            problems.push("the schema is not up to date: run `openworkplace migrate`".to_owned());
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(Error::Isolation(problems.join("; ")))
        }
    }
}
