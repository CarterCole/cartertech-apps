//! The grant log follower against a real Kith hub: decisions from the replica, the
//! freshness bound, replay after a restart (also after the keys that signed the log
//! changed), and refusal of a hub log that went back or forked. Runs when
//! `OPENWORKPLACE_TEST_DATABASE_URL` is set (`scripts/test-db.sh`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "../../openworkplace-store/tests/support/mod.rs"]
mod support;

use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use kith_core::grants::{
    Entry, Heartbeat, NodeRef, OpBody, RekeyReason, SignedOp, Subject, Target,
};
use kith_core::kel::{
    Device, DeviceKind, Event, EventBody, KeyState, new_inception, next_event, verify_log,
};
use kith_core::keys::{KeyType, LocalSigner, VerifyOptions};
use kith_core::policy::SignerPolicy;
use kith_core::vault::Signer;
use kith_hub::{Hub, HubConfig};
use openworkplace_mail::grants::{Asking, GrantError, GrantHub, Grants, Refused, Verdict};
use openworkplace_mail::{BindingKey, Directory, DirectoryError};
use openworkplace_store::{CrossTenant, OrgRow, PgStore, SharedStore, Store};
use openworkplace_types::vault::share::Access;
use openworkplace_types::{ObjectId, TenantId};
use support::{Scratch, execute};

fn key() -> LocalSigner {
    LocalSigner::generate(KeyType::Ed25519)
}

fn now() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs(),
    )
    .unwrap()
}

/// The hub in this process, which a test can take away or make lie.
struct TestHub {
    hub: Arc<Hub>,
    down: AtomicBool,
    /// With more than 0, the log is served without its last entries.
    cut: AtomicUsize,
    /// Another history to serve instead.
    forged: Mutex<Option<Vec<Entry>>>,
}

impl GrantHub for TestHub {
    fn key_log(&self, did: &str) -> Option<Vec<Event>> {
        self.hub.get_kel(did)
    }
    fn entries_after(&self, org: &str, after: u64) -> Result<Vec<Entry>, String> {
        if self.down.load(Ordering::SeqCst) {
            return Err("down".into());
        }
        let mut all = match self.forged.lock().unwrap().clone() {
            Some(forged) => forged,
            None => self
                .hub
                .grants
                .store
                .entries_after(org, 0, usize::MAX)
                .unwrap(),
        };
        all.truncate(all.len().saturating_sub(self.cut.load(Ordering::SeqCst)));
        all.retain(|e| e.seq > after);
        Ok(all)
    }
    fn heartbeat(&self, org: &str) -> Result<Heartbeat, String> {
        if self.down.load(Ordering::SeqCst) {
            return Err("down".into());
        }
        let cut = self.cut.load(Ordering::SeqCst);
        if cut == 0 {
            return self.hub.beat_grants(org, None).map_err(|e| e.2);
        }
        // A heartbeat of the shorter log, as a rolled-back hub would sign it.
        let held = self.entries_after(org, 0)?;
        let head = held.last().map(|e| (e.seq, e.digest().unwrap()));
        let mut beat = Heartbeat::new(org, head, None, now());
        beat.sign(&self.hub.grants.sequencer).unwrap();
        Ok(beat)
    }
    fn sequencer(&self) -> &dyn Signer {
        &self.hub.grants.sequencer
    }
    fn sequence(&self, org: &str, ops: Vec<SignedOp>) -> Result<Entry, Refused> {
        self.hub.sequence_ops(org, ops).map_err(|e| Refused {
            code: e.1,
            detail: e.2,
        })
    }
}

struct Who {
    manage: LocalSigner,
    next: LocalSigner,
    device: LocalSigner,
    log: Vec<Event>,
}

impl Who {
    fn new(hub: &Hub) -> Who {
        let (manage, next, device) = (key(), key(), key());
        let mut inception = new_inception(
            SignerPolicy::single(&manage.id),
            &SignerPolicy::single(&next.id),
            vec![Device {
                id: "laptop".into(),
                key: device.id.clone(),
                name: "laptop".into(),
                kind: DeviceKind::Software,
                aal: 1,
                caps: vec!["session".into()],
                rp_id: None,
                xkey: None,
            }],
        );
        inception.sign(&manage).unwrap();
        inception.sign(&device).unwrap();
        let who = Who {
            manage,
            next,
            device,
            log: vec![inception],
        };
        hub.put_kel(&who.did(), who.log.clone()).ok().unwrap();
        who
    }
    fn state(&self) -> KeyState {
        verify_log(&self.log, &VerifyOptions::default()).unwrap()
    }
    fn did(&self) -> String {
        self.state().did
    }
    fn event(&mut self, hub: &Hub, body: EventBody, signers: &[&LocalSigner]) {
        let mut event = next_event(&self.state(), body);
        for s in signers {
            event.sign(s).unwrap();
        }
        self.log.push(event);
        hub.put_kel(&self.did(), self.log.clone()).ok().unwrap();
    }
}

struct World {
    db: Scratch,
    store: Arc<PgStore>,
    hub: Arc<TestHub>,
    clock: Arc<AtomicI64>,
    tenant: TenantId,
    org: Who,
    carter: Who,
    ada: Who,
}

const BINDING: [u8; 32] = [9; 32];

fn body_grant(node: &NodeRef, subject: &str, rights: &[&str]) -> OpBody {
    OpBody::GrantPut {
        node: node.clone(),
        subject: Subject::did(subject),
        rights: rights.iter().map(|r| (*r).to_owned()).collect(),
        role: None,
        cond: None,
        base: None,
    }
}

fn op(org: &str, by: &str, signer: &LocalSigner, body: OpBody) -> SignedOp {
    let mut op = SignedOp::new(
        org,
        &ObjectId::random().unwrap().to_string(),
        now(),
        by,
        body,
    );
    op.sign(signer).unwrap();
    op
}

fn inbox() -> NodeRef {
    NodeRef::new("Mailbox", "inbox")
}

impl World {
    /// An org with a shared mailbox, which Carter manages and Ada reads.
    async fn new() -> Option<World> {
        let db = Scratch::migrated("grants").await?;
        let store = Arc::new(db.store().await);
        let dir = std::env::temp_dir().join(format!("ow-grants-{}", db.name));
        let hub = Hub::open(HubConfig::new("https://accounts.example.com", dir)).unwrap();
        let (mut org, carter, ada) = (Who::new(&hub), Who::new(&hub), Who::new(&hub));
        let sequencer = Device {
            id: "hub-log".into(),
            key: hub.grants.sequencer.id.clone(),
            name: "hub".into(),
            kind: DeviceKind::Software,
            aal: 1,
            caps: vec!["sequence".into()],
            rp_id: None,
            xkey: None,
        };
        let manage = org.manage.clone();
        org.event(
            &hub,
            EventBody::AddDevice { device: sequencer },
            &[&manage, &hub.grants.sequencer],
        );
        let tenant = store.create_tenant().await.unwrap();
        let directory = Directory::new(store.clone(), BindingKey::from_bytes(BINDING));
        let binding = directory
            .org_binding(tenant, &org.did(), "server", "admins_only")
            .unwrap();
        store
            .insert_org(&OrgRow {
                tenant,
                org_did: org.did(),
                custody: "server".into(),
                recovery: "admins_only".into(),
                binding,
            })
            .await
            .unwrap();
        let hub = Arc::new(TestHub {
            hub,
            down: AtomicBool::new(false),
            cut: AtomicUsize::new(0),
            forged: Mutex::new(None),
        });
        let w = World {
            db,
            store,
            hub,
            clock: Arc::new(AtomicI64::new(0)),
            tenant,
            org,
            carter,
            ada,
        };
        let d = w.org.did();
        let g = w.grants();
        let create = |node: NodeRef, parent: NodeRef| {
            op(
                &d,
                &d,
                &w.org.manage,
                OpBody::NodeCreate {
                    node,
                    parent,
                    owner: None,
                },
            )
        };
        let shared = NodeRef::new("Account", "shared");
        g.org_change(
            w.tenant,
            &[
                create(shared.clone(), NodeRef::tenant(&d)),
                create(inbox(), shared.clone()),
                op(
                    &d,
                    &d,
                    &w.org.manage,
                    body_grant(
                        &inbox(),
                        &w.carter.did(),
                        &["Mailbox.mayReadItems", "Mailbox.mayShare"],
                    ),
                ),
            ],
        )
        .await
        .unwrap();
        let share = op(
            &d,
            &w.carter.did(),
            &w.carter.device,
            body_grant(&inbox(), &w.ada.did(), &["Mailbox.mayReadItems"]),
        );
        sequence(&g, &[share]).await;
        Some(w)
    }

    /// A follower over this database and hub, as a server started now would have.
    fn grants(&self) -> Grants {
        let directory = Arc::new(Directory::new(
            self.store.clone(),
            BindingKey::from_bytes(BINDING),
        ));
        let offset = self.clock.clone();
        Grants::new(self.hub.clone(), self.store.clone(), directory)
            .unwrap()
            .with_clock(Arc::new(move || now() + offset.load(Ordering::SeqCst)))
    }

    fn advance(&self, seconds: i64) {
        self.clock.fetch_add(seconds, Ordering::SeqCst);
    }

    fn asking(&self, who: &Who) -> Asking {
        Asking {
            did: who.did(),
            device: "laptop".into(),
            aal: 1,
            tenant: self.tenant,
            access: Access::All,
        }
    }

    async fn reads(&self, g: &Grants, who: &Who) -> Verdict {
        g.verdict(
            self.tenant,
            &self.asking(who),
            "Mailbox.get",
            &Target::Node(&inbox()),
        )
        .await
    }

    async fn end(self) {
        self.store.close().await;
        self.db.drop().await;
    }
}

/// Have the hub sequence operations as they are, for state that the server's own
/// routes would make together with keys, and follow the log to them.
async fn sequence(g: &Grants, ops: &[SignedOp]) {
    let org = ops[0].org.clone();
    g.hub().sequence(&org, ops.to_vec()).unwrap();
    let tenant = g.tenant_of(&org).await.unwrap().unwrap();
    g.sync(tenant).await.unwrap();
}

#[tokio::test]
async fn a_grant_and_a_revocation_decide_and_a_stale_log_denies() {
    let Some(w) = World::new().await else { return };
    let g = w.grants();
    assert_eq!(w.reads(&g, &w.carter).await, Verdict::Allowed);
    assert_eq!(w.reads(&g, &w.ada).await, Verdict::Allowed);
    let stranger = Who::new(&w.hub.hub);
    assert_eq!(w.reads(&g, &stranger).await, Verdict::Denied);
    // A device whose scope leaves the mailbox out.
    let mut scoped = w.asking(&w.ada);
    scoped.access = Access::Only(["other".to_owned()].into());
    let target = NodeRef::new("Mailbox", "inbox");
    let target = Target::Node(&target);
    assert!(!g.allows(w.tenant, &scoped, "Mailbox.get", &target).await);
    scoped.access = Access::Only(["shared".to_owned()].into());
    assert!(g.allows(w.tenant, &scoped, "Mailbox.get", &target).await);
    // A tenant with no org decides nothing.
    let other = w.store.create_tenant().await.unwrap();
    assert!(
        !g.allows(other, &w.asking(&w.ada), "Mailbox.get", &target)
            .await
    );

    // Without the hub, decisions go on up to the bound, then stop.
    w.hub.down.store(true, Ordering::SeqCst);
    w.advance(60);
    assert_eq!(w.reads(&g, &w.ada).await, Verdict::Allowed);
    w.advance(61);
    assert_eq!(w.reads(&g, &w.ada).await, Verdict::Unavailable);
    assert!(matches!(g.snapshot(w.tenant).await, Err(GrantError::Stale)));
    // A server started without the hub never decides.
    assert_eq!(w.reads(&w.grants(), &w.ada).await, Verdict::Unavailable);
    w.hub.down.store(false, Ordering::SeqCst);

    // Mail to a shared mailbox waits while the log cannot be confirmed.
    let scope = w
        .store
        .create_shared_account(w.tenant)
        .await
        .unwrap()
        .scope();
    w.clock.store(0, Ordering::SeqCst);
    let g = w.grants();
    assert!(matches!(
        g.ring_recipient(scope).await,
        Err(DirectoryError::NoRecipient)
    ));
    w.hub.down.store(true, Ordering::SeqCst);
    w.advance(200);
    assert!(matches!(
        g.ring_recipient(scope).await,
        Err(DirectoryError::Stale)
    ));
    w.hub.down.store(false, Ordering::SeqCst);

    // A revocation holds as soon as it is followed.
    w.clock.store(0, Ordering::SeqCst);
    let g = w.grants();
    let revoke = op(
        &w.org.did(),
        &w.carter.did(),
        &w.carter.device,
        OpBody::GrantRevoke {
            node: inbox(),
            subject: Subject::did(w.ada.did()),
        },
    );
    g.change_grants(&w.asking(&w.carter), &[revoke])
        .await
        .unwrap();
    assert_eq!(w.reads(&g, &w.ada).await, Verdict::Denied);
    w.end().await;
}

#[tokio::test]
async fn operations_the_server_does_not_take_are_refused_before_they_are_sequenced() {
    let Some(w) = World::new().await else { return };
    let g = w.grants();
    let org = w.org.did();
    let identity = NodeRef::new("Identity", "ix");
    g.org_change(
        w.tenant,
        &[
            op(
                &org,
                &org,
                &w.org.manage,
                OpBody::NodeCreate {
                    node: identity.clone(),
                    parent: NodeRef::new("Account", "shared"),
                    owner: None,
                },
            ),
            op(
                &org,
                &org,
                &w.org.manage,
                body_grant(
                    &identity,
                    &w.carter.did(),
                    &["Identity.maySendAs", "Identity.mayShare"],
                ),
            ),
        ],
    )
    .await
    .unwrap();
    let before = g.snapshot(w.tenant).await.unwrap().seq();
    let who = w.asking(&w.carter);
    let as_carter = |body| op(&org, &w.carter.did(), &w.carter.device, body);
    let send = |subject: &str| body_grant(&identity, subject, &["Identity.maySendAs"]);
    // A set subject: its members are looked up as they are at replay, which this
    // server relies on nowhere.
    let set = as_carter(OpBody::GrantPut {
        node: identity.clone(),
        subject: Subject::set(&org, "Group::staff"),
        rights: vec!["Identity.maySendAs".into()],
        role: None,
        cond: None,
        base: None,
    });
    // A submitter acting for someone.
    let mut via = as_carter(send(&w.ada.did()));
    via.via = Some(w.ada.did());
    via.evidence = Some(kith_core::grants::Evidence {
        iss: "x".into(),
        jti: "y".into(),
    });
    // Signed by someone else's device, or in another's name.
    let forged = op(&org, &w.carter.did(), &w.ada.device, send(&w.ada.did()));
    let other = op(&org, &w.ada.did(), &w.ada.device, send(&w.ada.did()));
    // Making a manager is the organisation's.
    let manager = as_carter(body_grant(&identity, &w.ada.did(), &["Identity.mayShare"]));
    // A grant on a mailbox is not taken here, where no keys come with it.
    let mailbox = as_carter(body_grant(
        &inbox(),
        &w.ada.did(),
        &["Mailbox.mayReadItems"],
    ));
    for (name, bad) in [
        ("set", set),
        ("via", via),
        ("forged", forged),
        ("another's", other),
        ("manager", manager),
        ("mailbox", mailbox),
    ] {
        assert!(g.change_grants(&who, &[bad]).await.is_err(), "{name}");
    }
    // The same device, limited to something else.
    let mut limited = who.clone();
    limited.access = Access::Only(["inbox".to_owned()].into());
    let good = as_carter(send(&w.ada.did()));
    assert!(matches!(
        g.change_grants(&limited, std::slice::from_ref(&good)).await,
        Err(GrantError::DeviceScope)
    ));
    assert_eq!(g.snapshot(w.tenant).await.unwrap().seq(), before);
    // A good one is taken, and taken again changes nothing.
    g.change_grants(&who, std::slice::from_ref(&good))
        .await
        .unwrap();
    g.change_grants(&who, std::slice::from_ref(&good))
        .await
        .unwrap();
    assert_eq!(g.snapshot(w.tenant).await.unwrap().seq(), before + 1);
    // Its id with other content is a conflict.
    let mut reused = good.clone();
    reused.sigs.clear();
    reused.body = send(&w.carter.did());
    reused.sign(&w.carter.device).unwrap();
    assert!(g.change_grants(&who, &[reused]).await.is_err());
    w.end().await;
}

/// The residual of Kith's replay: it judges memberships, submitters and administrators
/// as they are now. This server grants to identities only, so after the actor's device
/// is revoked, the org's manage key rotated and the process restarted, a replay keeps
/// every operation.
#[tokio::test]
async fn a_replay_after_keys_change_and_a_restart_keeps_every_grant() {
    let Some(mut w) = World::new().await else {
        return;
    };
    let before = {
        let g = w.grants();
        let revoke = op(
            &w.org.did(),
            &w.carter.did(),
            &w.carter.device,
            OpBody::GrantRevoke {
                node: inbox(),
                subject: Subject::did(w.ada.did()),
            },
        );
        g.change_grants(&w.asking(&w.carter), &[revoke])
            .await
            .unwrap();
        let again = op(
            &w.org.did(),
            &w.carter.did(),
            &w.carter.device,
            body_grant(&inbox(), &w.ada.did(), &["Mailbox.mayReadItems"]),
        );
        let ring = op(
            &w.org.did(),
            &w.carter.did(),
            &w.carter.device,
            OpBody::NodeRekeyed {
                node: inbox(),
                ring: Some("inbox".into()),
                lineage: 0,
                reason: RekeyReason::Shared,
            },
        );
        sequence(&g, &[again, ring]).await;
        g.snapshot(w.tenant).await.unwrap().state()
    };
    // Carter's only device is revoked.
    let hub = w.hub.hub.clone();
    let manage = w.carter.manage.clone();
    w.carter.event(
        &hub,
        EventBody::RevokeDevice {
            device_id: "laptop".into(),
            reason: Some("lost".into()),
        },
        &[&manage],
    );
    // The org rotates its manage policy.
    let (new_manage, new_next) = (key(), key());
    let next = w.org.next.clone();
    w.org.event(
        &hub,
        EventBody::Rotate {
            rotation: SignerPolicy::single(&next.id),
            manage: SignerPolicy::single(&new_manage.id),
            next: SignerPolicy::single(&new_next.id).digest(),
            revoke_devices: false,
        },
        &[&next],
    );
    // A restart: the stored entries are replayed, with nothing carried over.
    let g = w.grants();
    let after = g.snapshot(w.tenant).await.unwrap();
    assert_eq!(after.state(), before);
    assert_eq!(w.reads(&g, &w.ada).await, Verdict::Allowed);
    // And the log goes on under the new key.
    let org = w.org.did();
    g.org_change(
        w.tenant,
        &[op(
            &org,
            &org,
            &new_manage,
            OpBody::NodeCreate {
                node: NodeRef::new("Mailbox", "second"),
                parent: NodeRef::new("Account", "shared"),
                owner: None,
            },
        )],
    )
    .await
    .unwrap();
    let state = w.grants().snapshot(w.tenant).await.unwrap();
    assert_eq!(state.seq(), after.seq() + 1);
    w.end().await;
}

#[tokio::test]
async fn a_hub_log_that_went_back_or_forked_and_a_changed_row_are_refused() {
    let Some(w) = World::new().await else { return };
    let running = w.grants();
    assert_eq!(w.reads(&running, &w.ada).await, Verdict::Allowed);
    // The hub loses its newest entry: the running process and a new one both refuse.
    w.hub.cut.store(1, Ordering::SeqCst);
    w.advance(10);
    for g in [&running, &w.grants()] {
        assert_eq!(w.reads(g, &w.ada).await, Verdict::Unavailable);
    }
    // Given it back, they follow again.
    w.hub.cut.store(0, Ordering::SeqCst);
    w.advance(10);
    assert_eq!(w.reads(&running, &w.ada).await, Verdict::Allowed);

    // Another history of the same length, properly signed by the sequencer.
    let org = w.org.did();
    let mut forged = w.hub.entries_after(&org, 0).unwrap();
    let last = forged.last_mut().unwrap();
    last.ts += 1;
    last.sigs.clear();
    last.sign(&w.hub.hub.grants.sequencer).unwrap();
    *w.hub.forged.lock().unwrap() = Some(forged);
    w.advance(10);
    let restarted = w.grants();
    for g in [&running, &restarted] {
        assert_eq!(w.reads(g, &w.ada).await, Verdict::Unavailable);
    }
    // A fork is for good: the true log again does not mend the running process.
    *w.hub.forged.lock().unwrap() = None;
    w.advance(10);
    assert_eq!(w.reads(&running, &w.ada).await, Verdict::Unavailable);

    // A stored entry changed by whoever writes to the database.
    w.clock.store(0, Ordering::SeqCst);
    execute(
        &w.db.url,
        "UPDATE grant_entry SET entry = replace(entry, 'Mailbox.mayReadItems', \
         'Mailbox.mayShare') WHERE seq = 2",
    )
    .await
    .unwrap();
    assert_eq!(w.reads(&w.grants(), &w.ada).await, Verdict::Unavailable);
    // An org row swapped for another.
    execute(
        &w.db.url,
        "UPDATE tenant_org SET org_did = 'did:kith:other'",
    )
    .await
    .unwrap();
    assert_eq!(w.reads(&w.grants(), &w.ada).await, Verdict::Denied);
    w.end().await;
}
