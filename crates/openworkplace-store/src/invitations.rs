//! Sign-up invitations: the server's, not a tenant's. Known by the hash of their code.

use std::time::Duration;

use crate::{PgStore, Result};

impl PgStore {
    /// Keep a new invitation that lasts `lifetime`.
    pub async fn add_invitation(&self, code_hash: &[u8; 32], lifetime: Duration) -> Result<()> {
        sqlx::query(
            "INSERT INTO signup_invitation (code_hash, expires_at) \
             VALUES ($1, clock_timestamp() + make_interval(secs => $2))",
        )
        .bind(code_hash.as_slice())
        .bind(lifetime.as_secs_f64())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Whether the invitation exists, is unused and has not expired.
    pub async fn invitation_open(&self, code_hash: &[u8; 32]) -> Result<bool> {
        let open: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT FROM signup_invitation WHERE code_hash = $1 \
             AND used_at IS NULL AND expires_at > clock_timestamp())",
        )
        .bind(code_hash.as_slice())
        .fetch_one(&self.pool)
        .await?;
        Ok(open)
    }

    /// Use an open invitation up. Of those who try at once, one is told `true`.
    pub async fn claim_invitation(&self, code_hash: &[u8; 32]) -> Result<bool> {
        let claimed = sqlx::query(
            "UPDATE signup_invitation SET used_at = clock_timestamp() WHERE code_hash = $1 \
             AND used_at IS NULL AND expires_at > clock_timestamp()",
        )
        .bind(code_hash.as_slice())
        .execute(&self.pool)
        .await?;
        Ok(claimed.rows_affected() == 1)
    }

    /// Give back an invitation claimed for a sign-up that did not happen.
    pub async fn release_invitation(&self, code_hash: &[u8; 32]) -> Result<()> {
        sqlx::query("UPDATE signup_invitation SET used_at = NULL WHERE code_hash = $1")
            .bind(code_hash.as_slice())
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}
