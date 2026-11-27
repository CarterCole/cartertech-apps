//! The decision (`docs/shared-mailboxes.md`, section 8): Kith's two Cedar engines over
//! the tenant's replica, for one session on one device.

use std::collections::BTreeSet;

use kith_core::authz::{Bundle, Engine};
use kith_core::grants::decide::{Decide, GRANT_PERMIT, Request, authorize, tenant_engine};
use kith_core::grants::{Asker, NodeRef, Target};
use kith_core::token::AccessClaims;
use openworkplace_types::shared::{identity_node, person_container, shared_container};
use openworkplace_types::vault::share::Access;
use openworkplace_types::{AccountScope, EmailAddress, TenantId};

use super::{GrantError, Grants};

/// Who asks, as the server verified it: a session of an identity bound to one device.
#[derive(Debug, Clone)]
pub struct Asking {
    /// The identity.
    pub did: String,
    /// The session's device.
    pub device: String,
    /// The device's assurance level in the key log.
    pub aal: u8,
    /// The tenant of the session's own account.
    pub tenant: TenantId,
    /// The device's access scope.
    pub access: Access,
}

/// The answer to a question about an identity node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Allowed.
    Allowed,
    /// Not allowed.
    Denied,
    /// The log cannot be decided from now; ask again later.
    Unavailable,
}

/// The engines every decision uses: the one permit for grants, and no tenant forbid.
pub(super) struct Engines {
    audience: Engine,
    tenant: Engine,
}

fn bundle(policies: &str) -> Bundle {
    Bundle {
        version: 1,
        policies: policies.into(),
        ..Bundle::default()
    }
}

impl Engines {
    pub(super) fn new() -> Result<Self, GrantError> {
        let failed = |e: kith_core::Error| GrantError::Invalid(format!("policies: {e}"));
        Ok(Engines {
            audience: Engine::new(bundle(GRANT_PERMIT)).map_err(failed)?,
            tenant: tenant_engine(bundle("")).map_err(failed)?,
        })
    }
}

impl Grants {
    /// Who a session of `scope`'s identity on `device` is, verified now: none if the
    /// identity is not `did` or the device is no session device of it.
    pub async fn asking(
        &self,
        scope: AccountScope,
        did: &str,
        device: &str,
    ) -> Result<Option<Asking>, GrantError> {
        let keys = self.directory.identity_keys(scope).await?;
        if keys.state.did != did {
            return Ok(None);
        }
        let Some(found) = keys.state.device(device).filter(|d| d.has_cap("session")) else {
            return Ok(None);
        };
        Ok(Some(Asking {
            did: did.to_owned(),
            device: device.to_owned(),
            aal: found.aal,
            tenant: scope.tenant,
            access: self.directory.device_access(&keys.state, device).await?,
        }))
    }

    /// Whether `who` may send as (or on behalf of) the sending address `address` of the
    /// account `identity`: by the grant on the address's `Identity` node, which must lie
    /// under that account (or under the shared container, for a shared mailbox).
    pub async fn may_send(
        &self,
        identity: AccountScope,
        shared: bool,
        address: &EmailAddress,
        who: &Asking,
        on_behalf: bool,
    ) -> Verdict {
        let node = identity_node(address);
        let container = if shared {
            shared_container()
        } else {
            person_container(identity.account)
        };
        match self.ready(identity.tenant).await {
            Ok(followed) => {
                let parent = followed.replica.node(&node).and_then(|n| n.parent.as_ref());
                if parent != Some(&container) {
                    return Verdict::Denied;
                }
            }
            Err(GrantError::NotFound(_)) => return Verdict::Denied,
            Err(_) => return Verdict::Unavailable,
        }
        let action = if on_behalf {
            "Identity.sendOnBehalf"
        } else {
            "Identity.sendAs"
        };
        self.verdict(identity.tenant, who, action, &Target::Node(&node))
            .await
    }

    /// Whether `who` may do `action` on `target` of the tenant. Anything that cannot be
    /// decided, a stale log included, is no.
    pub async fn allows(
        &self,
        tenant: TenantId,
        who: &Asking,
        action: &str,
        target: &Target<'_>,
    ) -> bool {
        self.verdict(tenant, who, action, target).await == Verdict::Allowed
    }

    /// [`Grants::allows`], telling a refusal apart from a log that cannot be read now.
    pub async fn verdict(
        &self,
        tenant: TenantId,
        who: &Asking,
        action: &str,
        target: &Target<'_>,
    ) -> Verdict {
        let mut f = match self.ready(tenant).await {
            Ok(f) => f,
            Err(GrantError::NotFound(_)) => return Verdict::Denied,
            Err(_) => return Verdict::Unavailable,
        };
        let now = self.now();
        let home = (who.tenant == tenant).then(|| f.replica.org.clone());
        let claims = AccessClaims {
            iss: "openworkplace".into(),
            sub: who.did.clone(),
            aud: "openworkplace".into(),
            iat: now,
            exp: now.saturating_add(60),
            jti: "session".into(),
            client_id: None,
            scope: None,
            org: None,
            pol: None,
            groups: Vec::new(),
            roles: Vec::new(),
            assumed: None,
            attrs: serde_json::Map::new(),
            aal: who.aal,
            amr: Vec::new(),
            dev: Some(who.device.clone()),
            act: None,
            cap: None,
            cnf: None,
        };
        let decision = authorize(
            Decide {
                audience: &self.engines.audience,
                tenant: &self.engines.tenant,
                replica: &mut f.replica,
                feeds: &[],
            },
            &Request {
                claims: &claims,
                home_org: home.as_deref(),
                sets: &[],
                device: &who.access,
            },
            action,
            target,
            &serde_json::json!({}),
            now,
        );
        match decision {
            Ok(d) if d.allowed => Verdict::Allowed,
            Ok(_) => Verdict::Denied,
            Err(e) => {
                tracing::error!("a grant decision failed: {e}");
                Verdict::Denied
            }
        }
    }

    /// The rights `who` has on a node through this device: empty if the log is stale or
    /// the device's scope leaves the node out.
    pub async fn rights(&self, tenant: TenantId, who: &Asking, node: &NodeRef) -> BTreeSet<String> {
        let Ok(f) = self.ready(tenant).await else {
            return BTreeSet::new();
        };
        let target = Target::Node(node);
        if !f.replica.device_allows(&who.access, &target) {
            return BTreeSet::new();
        }
        let asker = Asker {
            did: &who.did,
            home_org: None,
            aal: who.aal,
            sets: &[],
        };
        f.replica.effective(&asker, &target, self.now()).rights
    }
}
