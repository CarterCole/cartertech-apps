//! Files over HTTP, as browsers use them: sealed names and content, parts, versions,
//! trash, and folders shared through Kith grants with a new key on removal. The client
//! side is `openworkplace_types::{files, sharing}`.

use openworkplace_types::FileNodeId;
use openworkplace_types::files::{
    ContentKey, FilePart, InfoRecord, NameRecord, PART_BYTES, open_info, open_name, seal_record,
};
use openworkplace_types::shared::InboundRecord;
use openworkplace_types::vault::hpke::X25519Secret;

use super::*;

const FILES: &str = "https://apps.cartercole.net/ns/jmap/sealed/files";

/// Where something is written: the account to name, the account the files are in, and
/// the keys to wrap to.
#[derive(Clone)]
struct Place {
    view: String,
    owner: AccountId,
    keys: Vec<[u8; 32]>,
}

fn node_id() -> FileNodeId {
    let bytes = ObjectId::random().unwrap().0;
    let n = i64::from_be_bytes(bytes[..8].try_into().unwrap());
    FileNodeId((n & i64::MAX).max(1))
}

fn b64(bytes: &[u8]) -> String {
    BASE64URL_NOPAD.encode(bytes)
}

fn wraps_json(wraps: &[ObjectWrap]) -> Vec<Value> {
    wraps
        .iter()
        .map(|w| json!({"objectId": w.object_id, "wrap": b64(&w.wrap)}))
        .collect()
}

/// The wraps of a node or version as listed.
fn listed_wraps(sealed: &Value) -> Vec<ObjectWrap> {
    sealed["wraps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| ObjectWrap {
            object_id: w["objectId"].as_str().unwrap().parse().unwrap(),
            wrap: ByteBuf::from(decoded(&w["wrap"])),
        })
        .collect()
}

fn object(value: &Value) -> ObjectId {
    value.as_str().unwrap().parse().unwrap()
}

fn owner_of(sealed: &Value) -> AccountId {
    sealed["account"].as_str().unwrap().parse().unwrap()
}

/// A sealed name or info, and its wraps added to `wraps`.
fn record<T: serde::Serialize>(
    place: &Place,
    part: FilePart,
    value: &T,
    wraps: &mut Vec<ObjectWrap>,
) -> Value {
    let s = seal_record(place.owner, part, value, &place.keys).unwrap();
    wraps.extend(s.wraps);
    json!({"objectId": s.object_id, "data": b64(&s.bytes)})
}

impl Member {
    /// This identity's own files, wrapped to its own receive keys.
    async fn own_place(&mut self) -> Place {
        let found: Keys = serde_json::from_value(self.get("/api/files/keys").await.ok()).unwrap();
        let state = sharing::verified_identity(&self.did(), &found.key_log).unwrap();
        let keys = recipients(
            &state,
            &found.receive_keys,
            &mut HighWater::default(),
            now(),
        )
        .unwrap()
        .into_iter()
        .filter(|r| r.receive_only || r.n > 0)
        .map(|r| r.key)
        .collect();
        Place {
            view: self.account.clone(),
            owner: self.account.parse().unwrap(),
            keys,
        }
    }

    async fn files(&mut self, method: &str, arguments: Value) -> Value {
        let response = self
            .person
            .browser
            .post(
                "/jmap/api",
                &json!({"using": [CORE, FILES], "methodCalls": [[method, arguments, "f"]]}),
            )
            .await
            .ok();
        let call = response["methodResponses"][0].clone();
        if call[0] == "error" {
            return call[1].clone();
        }
        assert_eq!(call[0], method, "{call}");
        call[1].clone()
    }

    async fn nodes(&mut self, account: &str) -> Vec<Value> {
        let got = self
            .files("FileNode/get", json!({"accountId": account}))
            .await;
        got["list"]
            .as_array()
            .unwrap_or_else(|| panic!("{got}"))
            .clone()
    }

    async fn node(&mut self, account: &str, id: FileNodeId) -> Value {
        let nodes = self.nodes(account).await;
        nodes
            .into_iter()
            .find(|n| n["id"] == id.to_string().as_str())
            .unwrap_or_else(|| panic!("no node {id}"))
    }

    async fn put_part(&mut self, view: &str, content: ObjectId, idx: u32, part: Vec<u8>) -> Reply {
        let origin = self.person.browser.origin.clone();
        self.person
            .browser
            .send(
                Method::PUT,
                &format!("/jmap/files/{view}/{content}/{idx}"),
                &[
                    ("content-type", "application/octet-stream"),
                    ("x-openworkplace-request", "1"),
                    ("origin", &origin),
                ],
                Some(part),
            )
            .await
    }

    /// Seal and upload content; its object id, with its wraps added.
    async fn content(
        &mut self,
        place: &Place,
        data: &[u8],
        wraps: &mut Vec<ObjectWrap>,
    ) -> ObjectId {
        let key = ContentKey::random().unwrap();
        let mut sealer = key.part_sealer(place.owner, data.len() as u64).unwrap();
        let mut parts = sealer.push(data).unwrap();
        parts.extend(sealer.finish().unwrap());
        for (idx, part) in parts.into_iter().enumerate() {
            let sent = self
                .put_part(&place.view, key.object, u32::try_from(idx).unwrap(), part)
                .await;
            assert_eq!(sent.status, 201, "{}", sent.text());
        }
        wraps.extend(key.wrap(place.owner, FilePart::Data, &place.keys).unwrap());
        key.object
    }

    /// The `create` object of a folder.
    fn folder(
        &self,
        place: &Place,
        id: FileNodeId,
        parent: Option<FileNodeId>,
        name: &str,
    ) -> Value {
        let mut wraps = Vec::new();
        let name = record(
            place,
            FilePart::Name,
            &NameRecord::new(id, name).unwrap(),
            &mut wraps,
        );
        json!({"id": id, "parentId": parent, "nodeType": "directory", "name": name,
            "wraps": wraps_json(&wraps)})
    }

    /// Upload content and make the `create` object of a file.
    async fn file(
        &mut self,
        place: &Place,
        id: FileNodeId,
        parent: Option<FileNodeId>,
        name: &str,
        data: &[u8],
    ) -> Value {
        let mut wraps = Vec::new();
        let content = self.content(place, data, &mut wraps).await;
        let name = record(
            place,
            FilePart::Name,
            &NameRecord::new(id, name).unwrap(),
            &mut wraps,
        );
        let info = InfoRecord::new(id, content, data.len() as u64, "text/plain", now());
        let info = record(place, FilePart::Info, &info, &mut wraps);
        json!({"id": id, "parentId": parent, "nodeType": "file", "name": name,
            "version": {"info": info, "content": content}, "wraps": wraps_json(&wraps)})
    }

    /// The patch that writes a new version over `base`.
    async fn rewrite(&mut self, place: &Place, id: FileNodeId, base: u32, data: &[u8]) -> Value {
        let mut wraps = Vec::new();
        let content = self.content(place, data, &mut wraps).await;
        let info = InfoRecord::new(id, content, data.len() as u64, "text/plain", now());
        let info = record(place, FilePart::Info, &info, &mut wraps);
        json!({"version": {"info": info, "content": content, "base": base},
            "wraps": wraps_json(&wraps)})
    }

    async fn create(&mut self, view: &str, node: Value) -> Value {
        self.files(
            "FileNode/set",
            json!({"accountId": view, "create": {"n": node}}),
        )
        .await
    }

    async fn made(&mut self, view: &str, node: Value) {
        let done = self.create(view, node).await;
        assert!(done["created"]["n"].is_object(), "{done}");
    }

    async fn update(&mut self, view: &str, id: FileNodeId, patch: Value) -> Value {
        self.files(
            "FileNode/set",
            json!({"accountId": view, "update": {id.to_string(): patch}}),
        )
        .await
    }

    async fn updated(&mut self, view: &str, id: FileNodeId, patch: Value) {
        let done = self.update(view, id, patch).await;
        assert_eq!(done["notUpdated"], json!({}), "{done}");
    }

    /// Why a change was refused.
    async fn refused(&mut self, view: &str, id: FileNodeId, patch: Value) -> String {
        let done = self.update(view, id, patch).await;
        done["notUpdated"][id.to_string()]["type"]
            .as_str()
            .unwrap_or_else(|| panic!("not refused: {done}"))
            .to_owned()
    }

    async fn destroy(&mut self, view: &str, id: FileNodeId) -> Value {
        self.files(
            "FileNode/set",
            json!({"accountId": view, "destroy": [id.to_string()]}),
        )
        .await
    }

    /// The keys this device can unwrap with: its own, and the ring keys `held` has for
    /// the wraps listed.
    fn openers(&self, sealed: &Value, held: &Keyring) -> Vec<ExchangeKey> {
        let mut out = vec![self.device.receive.clone()];
        for wrap in sealed["wraps"].as_array().unwrap() {
            let ring = &wrap["ring"];
            if let (Some(account), Some(lineage), Some(epoch)) = (
                ring["account"].as_str(),
                ring["lineage"].as_u64(),
                ring["epoch"].as_u64(),
            ) {
                let lineage = u32::try_from(lineage).unwrap();
                out.extend(held.inbound_key(account, lineage, epoch));
            }
        }
        out
    }

    /// A node's name, if this device can open it.
    fn name(&self, node: &Value, held: &Keyring) -> Option<String> {
        let sealed = &node["sealed"];
        let keys = self.openers(sealed, held);
        let keys: Vec<&dyn X25519Secret> = keys.iter().map(|k| k as &dyn X25519Secret).collect();
        open_name(
            owner_of(sealed),
            node["id"].as_str().unwrap().parse().unwrap(),
            object(&sealed["name"]["objectId"]),
            &decoded(&sealed["name"]["data"]),
            &listed_wraps(sealed),
            &keys,
        )
        .ok()
        .map(|r| r.name)
    }

    /// The content of the file or version `sealed` describes, downloaded part by part.
    async fn read(
        &mut self,
        view: &str,
        node: &str,
        sealed: &Value,
        held: &Keyring,
    ) -> Option<Vec<u8>> {
        let owner = owner_of(sealed);
        let keys = self.openers(sealed, held);
        let keys: Vec<&dyn X25519Secret> = keys.iter().map(|k| k as &dyn X25519Secret).collect();
        let wraps = listed_wraps(sealed);
        let content = object(&sealed["content"]["objectId"]);
        let info = open_info(
            owner,
            node.parse().unwrap(),
            content,
            object(&sealed["info"]["objectId"]),
            &decoded(&sealed["info"]["data"]),
            &wraps,
            &keys,
        )
        .ok()?;
        let key = ContentKey::unwrap(owner, FilePart::Data, content, &wraps, &keys).ok()?;
        let mut opener = key.part_opener(owner);
        let mut data = Vec::new();
        for (idx, size) in sealed["content"]["parts"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
        {
            let got = self
                .get(&format!("/jmap/files/{view}/{content}/{idx}"))
                .await;
            assert_eq!(got.status, 200, "{}", got.text());
            assert_eq!(got.body.len() as u64, size.as_u64().unwrap());
            data.extend(opener.push(&got.body).unwrap());
        }
        data.extend(opener.finish().unwrap());
        assert_eq!(data.len() as u64, info.size);
        Some(data)
    }

    async fn contents(&mut self, view: &str, id: FileNodeId, held: &Keyring) -> Option<Vec<u8>> {
        let node = self.node(view, id).await;
        self.read(view, &id.to_string(), &node["sealed"], held)
            .await
    }
}

#[tokio::test]
async fn files_are_kept_sealed_versioned_and_in_the_trash_until_removed() {
    let Some(server) = Server::start(true).await else {
        return;
    };
    let mut ada = Member::new(&server).await;
    let mut eve = Member::new(&server).await;
    let held = Keyring::default();
    let mine = ada.own_place().await;
    let me = mine.view.clone();

    // The session offers the capability and the account.
    let session = ada.session().await;
    assert_eq!(session["primaryAccounts"][FILES], me.as_str());
    assert!(session["capabilities"][FILES]["maxPartSize"].is_u64());

    let (docs, sub, note) = (node_id(), node_id(), node_id());
    let folder = ada.folder(&mine, docs, None, &format!("Docs {CANARY}"));
    ada.made(&me, folder).await;
    let folder = ada.folder(&mine, sub, Some(docs), "Drafts");
    ada.made(&me, folder).await;
    // Larger than a part, so that it is stored and read in two.
    let big: Vec<u8> = CANARY.bytes().cycle().take(PART_BYTES + 300_000).collect();
    let file = ada
        .file(&mine, note, Some(docs), &format!("{CANARY}.txt"), &big)
        .await;
    ada.made(&me, file).await;

    let node = ada.node(&me, note).await;
    assert_eq!(node["version"], 1);
    assert_eq!(node["parentId"], docs.to_string().as_str());
    assert_eq!(
        node["sealed"]["content"]["parts"].as_array().unwrap().len(),
        2
    );
    assert_eq!(ada.name(&node, &held).unwrap(), format!("{CANARY}.txt"));
    assert!(ada.contents(&me, note, &held).await.unwrap() == big);

    // Versions: a write names what it replaces; restoring appends.
    let second = ada.rewrite(&mine, note, 1, b"second").await;
    ada.updated(&me, note, second).await;
    let late = ada.rewrite(&mine, note, 1, b"late").await;
    assert_eq!(ada.refused(&me, note, late).await, "conflict");
    ada.updated(&me, note, json!({"restore": {"version": 1, "base": 2}}))
        .await;
    assert!(ada.contents(&me, note, &held).await.unwrap() == big);
    let versions = ada
        .files(
            "FileVersion/get",
            json!({"accountId": me, "ids": [note.to_string()]}),
        )
        .await;
    let list = versions["list"].as_array().unwrap();
    assert_eq!(list.len(), 3);
    assert_eq!(list[2]["restoredFrom"], 1);
    assert_eq!(list[2]["current"], true);
    assert_eq!(
        ada.read(&me, &note.to_string(), &list[1]["sealed"], &held)
            .await
            .unwrap(),
        b"second"
    );

    // Rename and move; a folder cannot go into itself.
    let mut wraps = Vec::new();
    let name = record(
        &mine,
        FilePart::Name,
        &NameRecord::new(note, "Renamed.txt").unwrap(),
        &mut wraps,
    );
    ada.updated(
        &me,
        note,
        json!({"name": name, "wraps": wraps_json(&wraps)}),
    )
    .await;
    ada.updated(&me, note, json!({"parentId": sub})).await;
    let node = ada.node(&me, note).await;
    assert_eq!(ada.name(&node, &held).unwrap(), "Renamed.txt");
    assert_eq!(node["parentId"], sub.to_string().as_str());
    assert_eq!(
        ada.refused(&me, docs, json!({"parentId": sub})).await,
        "invalidProperties"
    );

    // Wraps are exactly for the current keys.
    let other = Place {
        keys: vec![eve.device.receive.public()],
        ..mine.clone()
    };
    let forged = ada.folder(&other, node_id(), None, "Eve reads this");
    let done = ada.create(&me, forged).await;
    assert_eq!(
        done["notCreated"]["n"]["type"], "recipientsChanged",
        "{done}"
    );
    // A state that is not the current one changes nothing.
    let folder = ada.folder(&mine, node_id(), None, "Later");
    let stale = ada
        .files(
            "FileNode/set",
            json!({"accountId": me, "ifInState": "0", "create": {"n": folder}}),
        )
        .await;
    assert_eq!(stale["type"], "stateMismatch");

    // Parts: written once, beginning with their object's header, by whoever may.
    let content = ContentKey::random().unwrap();
    let wrong = ada.put_part(&me, content.object, 0, b"junk".to_vec()).await;
    assert_eq!(wrong.status, 400);
    let listed = ada.node(&me, note).await;
    let used = object(&listed["sealed"]["content"]["objectId"]);
    ada.put_part(&me, used, 5, b"more".to_vec())
        .await
        .refused(409, "part_exists");
    eve.put_part(&me, content.object, 1, b"more".to_vec())
        .await
        .refused(404, "not_found");

    // Another person sees nothing of it.
    let got = eve.files("FileNode/get", json!({"accountId": me})).await;
    assert_eq!(got["type"], "accountNotFound");
    eve.get(&format!("/jmap/files/{me}/{used}/0"))
        .await
        .refused(404, "not_found");

    // Nothing readable is stored.
    assert!(!database_text(&server).await.contains(CANARY));
    let blobs = files_under(&server.dir.join("blobs"));
    for blob in &blobs {
        let bytes = std::fs::read(blob).unwrap();
        assert!(!bytes.windows(CANARY.len()).any(|w| w == CANARY.as_bytes()));
    }

    // Trash hides what is under it from changes; only then may it be removed for good.
    let done = ada.destroy(&me, docs).await;
    assert_eq!(done["notDestroyed"][docs.to_string()]["type"], "forbidden");
    ada.updated(&me, docs, json!({"trashed": true})).await;
    assert_eq!(
        ada.refused(&me, note, json!({"parentId": null})).await,
        "forbidden"
    );
    ada.updated(&me, docs, json!({"trashed": false})).await;
    ada.updated(&me, docs, json!({"trashed": true})).await;
    let before = files_under(&server.dir.join("blobs")).len();
    let done = ada.destroy(&me, docs).await;
    assert_eq!(done["destroyed"], json!([docs.to_string()]), "{done}");
    assert!(ada.nodes(&me).await.is_empty());
    // Two parts of the first version and one of the second.
    assert_eq!(files_under(&server.dir.join("blobs")).len(), before - 3);
    ada.get(&format!("/jmap/files/{me}/{used}/0"))
        .await
        .refused(404, "not_found");
    server.stop().await;
}

/// A shared folder as its owner made it, in the shape the key code takes.
async fn share_folder(owner: &mut Member, held: &mut Keyring, folder: FileNodeId) -> Shared {
    let made = owner
        .post("/api/files/share", json!({"nodeId": folder}))
        .await
        .ok();
    assert_eq!(made["active"], false);
    let account = made["accountId"].as_str().unwrap().to_owned();
    let org = made["org"].as_str().unwrap().to_owned();
    let node: NodeRef = serde_json::from_value(made["node"].clone()).unwrap();
    let parent: NodeRef = serde_json::from_value(made["parent"].clone()).unwrap();
    let mine = owner.own_place().await;
    let own: Keys = serde_json::from_value(owner.get("/api/files/keys").await.ok()).unwrap();
    let own: Vec<Recipient> = recipients(
        &sharing::verified_identity(&owner.did(), &own.key_log).unwrap(),
        &own.receive_keys,
        &mut HighWater::default(),
        now(),
    )
    .unwrap()
    .into_iter()
    .filter(|r| r.n > 0)
    .collect();
    let ring = GroupKeyring::new(account.clone());
    let change = owner
        .signing()
        .folder_ring(&org, account.parse().unwrap(), parent, true, &ring, &own)
        .unwrap();
    let change = serde_json::to_value(change).unwrap();
    owner
        .post(&format!("/api/files/shared/{account}/ring"), change.clone())
        .await
        .ok();
    // Again changes nothing.
    owner
        .post(&format!("/api/files/shared/{account}/ring"), change)
        .await
        .ok();
    let team = Shared {
        address: String::new(),
        identity: node.clone(),
        version: String::new(),
        ring,
        account,
        org,
        node,
    };
    owner.take(&team, held).await;

    // Everything under the folder is wrapped to the ring.
    let to = ring_place(owner, &team, &mine.owner.to_string()).await;
    let got = owner
        .files("FileNode/get", json!({"accountId": mine.view}))
        .await;
    let nodes = got["list"].as_array().unwrap();
    let mut inside = vec![folder.to_string()];
    loop {
        let more: Vec<String> = nodes
            .iter()
            .filter(|n| {
                n["parentId"]
                    .as_str()
                    .is_some_and(|p| inside.iter().any(|i| i == p))
            })
            .map(|n| n["id"].as_str().unwrap().to_owned())
            .filter(|id| !inside.contains(id))
            .collect();
        if more.is_empty() {
            break;
        }
        inside.extend(more);
    }
    let mut sealed: Vec<(Value, bool)> = nodes
        .iter()
        .filter(|n| inside.iter().any(|i| n["id"] == i.as_str()))
        .map(|n| (n["sealed"].clone(), true))
        .collect();
    let files: Vec<&Value> = nodes
        .iter()
        .filter(|n| n["nodeType"] == "file" && inside.iter().any(|i| n["id"] == i.as_str()))
        .map(|n| &n["id"])
        .collect();
    let versions = owner
        .files(
            "FileVersion/get",
            json!({"accountId": mine.view, "ids": files}),
        )
        .await;
    sealed.extend(
        versions["list"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| (v["sealed"].clone(), false)),
    );
    let mut done = BTreeSet::new();
    let mut wraps = Vec::new();
    for (sealed, with_name) in sealed {
        let listed = listed_wraps(&sealed);
        for (property, part) in [
            ("name", FilePart::Name),
            ("info", FilePart::Info),
            ("content", FilePart::Data),
        ] {
            if sealed[property].is_null() || (property == "name" && !with_name) {
                continue;
            }
            let id = object(&sealed[property]["objectId"]);
            if !done.insert(id) {
                continue;
            }
            let key = ContentKey::unwrap(
                to.owner,
                part,
                id,
                &listed,
                &[&owner.device.receive as &dyn X25519Secret],
            )
            .unwrap();
            wraps.extend(key.wrap(to.owner, part, &to.keys).unwrap());
        }
    }
    let path = format!("/api/files/shared/{}/wraps", team.account);
    // From another state, or leaving something out, nothing is shared.
    owner
        .post(
            &path,
            json!({"ifInState": "0", "wraps": wraps_json(&wraps)}),
        )
        .await
        .refused(409, "state_changed");
    owner
        .post(
            &path,
            json!({"ifInState": got["state"], "wraps": wraps_json(&wraps[1..])}),
        )
        .await
        .refused(409, "recipients_changed");
    owner
        .post(
            &path,
            json!({"ifInState": got["state"], "wraps": wraps_json(&wraps)}),
        )
        .await
        .ok();
    team
}

/// Where a member writes in a shared folder: wrapped to its newest published key.
async fn ring_place(member: &mut Member, team: &Shared, owner: &str) -> Place {
    let state = member.get(&team.path("state")).await.ok();
    let ring = &state["ring"];
    let record: InboundRecord = serde_json::from_value(
        state["inbound"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| {
                r["record"]["lineage"] == ring["lineage"] && r["record"]["epoch"] == ring["epoch"]
            })
            .unwrap()["record"]
            .clone(),
    )
    .unwrap();
    Place {
        view: if member.account == owner {
            owner.to_owned()
        } else {
            team.account.clone()
        },
        owner: owner.parse().unwrap(),
        keys: vec![record.public_key().unwrap()],
    }
}

async fn add_to_folder(
    owner: &mut Member,
    team: &Shared,
    held: &mut Keyring,
    to: &Member,
    role: &str,
) {
    owner.take(team, held).await;
    let state = owner.get(&team.path("state")).await.ok();
    let published: Vec<Published> = serde_json::from_value(state["inbound"].clone()).unwrap();
    let replica = owner.log(&team.org).await;
    let found: Keys = serde_json::from_value(
        owner
            .get(&format!("/api/directory?address={}", to.address))
            .await
            .ok(),
    )
    .unwrap();
    let recipients = found
        .recipients(&to.did(), &replica, &team.node, now())
        .unwrap();
    let change = owner
        .signing()
        .add_member(
            held,
            &AddMember {
                org: &team.org,
                mailbox: MailboxKeys {
                    account: team.account.parse().unwrap(),
                    current: (
                        u32::try_from(state["ring"]["lineage"].as_u64().unwrap()).unwrap(),
                        state["ring"]["epoch"].as_u64().unwrap(),
                    ),
                    published: &published,
                    fresh: None,
                },
                member: &to.did(),
                role,
                version: None,
                send: None,
                past: Past::Everything,
                to: &recipients,
            },
        )
        .unwrap();
    owner
        .post(&team.path("members"), serde_json::to_value(change).unwrap())
        .await
        .ok();
}

#[tokio::test]
async fn a_folder_is_shared_by_grants_and_gets_a_new_key_when_someone_is_removed() {
    let Some(server) = Server::start(true).await else {
        return;
    };
    let mut ada = Member::new(&server).await;
    let mut bob = Member::new(&server).await;
    let mut carol = Member::new(&server).await;
    let mut eve = Member::new(&server).await;
    let (mut adas, mut bobs, mut carols) =
        (Keyring::default(), Keyring::default(), Keyring::default());
    let mine = ada.own_place().await;
    let me = mine.view.clone();
    let (plans, old, private) = (node_id(), node_id(), node_id());
    let folder = ada.folder(&mine, plans, None, "Plans");
    ada.made(&me, folder).await;
    let file = ada
        .file(&mine, old, Some(plans), "Old.txt", b"before")
        .await;
    ada.made(&me, file).await;
    let file = ada.file(&mine, private, None, "Private.txt", b"mine").await;
    ada.made(&me, file).await;
    let rewrite = ada.rewrite(&mine, old, 1, b"before, again").await;
    ada.updated(&me, old, rewrite).await;

    // Sharing takes an organisation, which signs the owner's container once.
    ada.post("/api/files/share", json!({"nodeId": plans}))
        .await
        .refused(409, "no_org");
    create_org(&mut ada).await;
    let team = share_folder(&mut ada, &mut adas, plans).await;
    let shared = team.account.clone();
    let node = ada.node(&me, plans).await;
    assert_eq!(
        node["sharedAs"],
        json!({"accountId": shared, "active": true})
    );
    assert_eq!(ada.name(&node, &adas).unwrap(), "Plans");
    assert!(
        ada.name(&node, &Keyring::default()).is_none(),
        "wrapped to the ring alone"
    );
    assert_eq!(
        ada.contents(&me, old, &adas).await.unwrap(),
        b"before, again"
    );
    // No folder in or around a shared one is shared.
    let inner = node_id();
    let to = ring_place(&mut ada, &team, &me).await;
    let folder = ada.folder(&to, inner, Some(plans), "Inner");
    ada.made(&me, folder).await;
    ada.post("/api/files/share", json!({"nodeId": inner}))
        .await
        .refused(409, "nested_share");
    // The organisation makes nobody its manager.
    ada.post(&team.path("managers"), json!({"did": bob.did()}))
        .await
        .refused(404, "not_found");

    // Nobody sees it without a grant.
    let got = bob
        .files("FileNode/get", json!({"accountId": shared}))
        .await;
    assert_eq!(got["type"], "accountNotFound");
    add_to_folder(&mut ada, &team, &mut adas, &bob, "editor").await;
    add_to_folder(&mut ada, &team, &mut adas, &carol, "viewer").await;
    bob.take(&team, &mut bobs).await;
    carol.take(&team, &mut carols).await;
    let session = bob.session().await;
    let account = &session["accounts"][&shared];
    assert_eq!(account["isReadOnly"], false);
    assert_eq!(
        account["accountCapabilities"][FILES]["root"],
        plans.to_string().as_str()
    );
    assert!(
        account["accountCapabilities"][SEALED].is_null(),
        "not a mailbox"
    );
    assert_eq!(
        carol.session().await["accounts"][&shared]["isReadOnly"],
        true
    );

    // A member sees the folder and what is in it, history included, and nothing else.
    let nodes = bob.nodes(&shared).await;
    assert_eq!(nodes.len(), 3);
    let root = bob.node(&shared, plans).await;
    assert_eq!(root["parentId"], Value::Null);
    assert_eq!(bob.name(&root, &bobs).unwrap(), "Plans");
    assert_eq!(
        bob.contents(&shared, old, &bobs).await.unwrap(),
        b"before, again"
    );
    let versions = bob
        .files(
            "FileVersion/get",
            json!({"accountId": shared, "ids": [old.to_string()]}),
        )
        .await;
    let first = versions["list"][0]["sealed"].clone();
    assert_eq!(
        bob.read(&shared, &old.to_string(), &first, &bobs)
            .await
            .unwrap(),
        b"before"
    );
    let hidden = bob
        .files(
            "FileNode/get",
            json!({"accountId": shared, "ids": [private.to_string()]}),
        )
        .await;
    assert_eq!(hidden["notFound"], json!([private.to_string()]));
    let private_node = ada.node(&me, private).await;
    let content = object(&private_node["sealed"]["content"]["objectId"]);
    bob.get(&format!("/jmap/files/{shared}/{content}/0"))
        .await
        .refused(404, "not_found");

    // An editor writes, wrapped to the ring; the owner and the viewer read it.
    let theirs = node_id();
    let to = ring_place(&mut bob, &team, &me).await;
    let file = bob
        .file(&to, theirs, Some(plans), "From Bob.txt", b"bob wrote")
        .await;
    bob.made(&shared, file).await;
    assert_eq!(
        ada.contents(&me, theirs, &adas).await.unwrap(),
        b"bob wrote"
    );
    assert_eq!(
        carol.contents(&shared, theirs, &carols).await.unwrap(),
        b"bob wrote"
    );
    // Within its bounds.
    assert_eq!(
        bob.refused(&shared, plans, json!({"trashed": true})).await,
        "forbidden"
    );
    assert_eq!(
        bob.refused(&shared, theirs, json!({"parentId": null}))
            .await,
        "forbidden"
    );
    let done = bob
        .create(&shared, bob.folder(&to, node_id(), None, "Top"))
        .await;
    assert_eq!(done["notCreated"]["n"]["type"], "forbidden");
    bob.updated(&shared, theirs, json!({"trashed": true})).await;
    assert_eq!(
        carol.nodes(&shared).await.len(),
        3,
        "a viewer sees no trash"
    );
    let done = bob.destroy(&shared, theirs).await;
    assert_eq!(
        done["notDestroyed"][theirs.to_string()]["type"],
        "forbidden"
    );
    bob.updated(&shared, theirs, json!({"trashed": false}))
        .await;
    assert_eq!(
        carol
            .refused(&shared, theirs, json!({"trashed": true}))
            .await,
        "forbidden"
    );
    let part = carol
        .put_part(&shared, ObjectId::random().unwrap(), 1, b"x".to_vec())
        .await;
    part.refused(403, "forbidden");
    eve.get(&team.path("state")).await.refused(404, "not_found");

    // The owner moves a file in, wrapping it again for the folder.
    let moved = ada.refused(&me, private, json!({"parentId": plans})).await;
    assert_eq!(moved, "recipientsChanged", "it must be wrapped to the ring");
    let node = ada.node(&me, private).await;
    let to = ring_place(&mut ada, &team, &me).await;
    let mut wraps = Vec::new();
    for (property, part) in [
        ("name", FilePart::Name),
        ("info", FilePart::Info),
        ("content", FilePart::Data),
    ] {
        let id = object(&node["sealed"][property]["objectId"]);
        let key = ContentKey::unwrap(
            to.owner,
            part,
            id,
            &listed_wraps(&node["sealed"]),
            &[&ada.device.receive as &dyn X25519Secret],
        )
        .unwrap();
        wraps.extend(key.wrap(to.owner, part, &to.keys).unwrap());
    }
    ada.updated(
        &me,
        private,
        json!({"parentId": plans, "wraps": wraps_json(&wraps)}),
    )
    .await;
    assert_eq!(
        bob.contents(&shared, private, &bobs).await.unwrap(),
        b"mine"
    );
    // A shared folder is not destroyed while others hold grants.
    ada.updated(&me, plans, json!({"trashed": true})).await;
    assert!(bob.nodes(&shared).await.is_empty());
    let done = ada.destroy(&me, plans).await;
    assert_eq!(
        done["notDestroyed"][plans.to_string()]["type"],
        "stillShared"
    );
    ada.updated(&me, plans, json!({"trashed": false})).await;

    // Bob goes. Revoking alone makes writing wait for a new key.
    let revoke = ada
        .signing()
        .revoke(&team.org, team.node.clone(), &bob.did())
        .unwrap();
    ada.post("/api/grants", json!({"ops": [revoke]})).await.ok();
    let got = bob
        .files("FileNode/get", json!({"accountId": shared}))
        .await;
    assert_eq!(got["type"], "accountNotFound");
    bob.get(&format!("/jmap/files/{shared}/{content}/0"))
        .await
        .refused(404, "not_found");
    let to = ring_place(&mut ada, &team, &me).await;
    let folder = ada.folder(&to, node_id(), Some(plans), "Too soon");
    let done = ada.create(&me, folder).await;
    assert_eq!(done["notCreated"]["n"]["type"], "rekeyRequired", "{done}");

    let replica = ada.log(&team.org).await;
    let mut readers = Vec::new();
    for grant in sharing::grants_on(&replica, &team.node, now()) {
        let recipients = ada
            .by_did(&grant.did)
            .await
            .recipients(&grant.did, &replica, &team.node, now())
            .unwrap();
        readers.push(Reader {
            version: grant.version,
            recipients,
        });
    }
    assert_eq!(readers.len(), 1);
    let own: Keys = serde_json::from_value(ada.get("/api/files/keys").await.ok()).unwrap();
    let own = own
        .recipients(&ada.did(), &replica, &team.node, now())
        .unwrap();
    let change = ada
        .signing()
        .folder_rekey(
            &team.org,
            shared.parse().unwrap(),
            1,
            RekeyReason::Revoked,
            Vec::new(),
            &readers,
            &own,
        )
        .unwrap();
    ada.post(&team.path("rekey"), serde_json::to_value(change).unwrap())
        .await
        .ok();
    ada.take(&team, &mut adas).await;
    carol.take(&team, &mut carols).await;

    // What is written now, Bob's keys do not reach; those who remain read old and new.
    let new = node_id();
    let to = ring_place(&mut ada, &team, &me).await;
    let file = ada
        .file(&to, new, Some(plans), "After.txt", b"without bob")
        .await;
    ada.made(&me, file).await;
    let node = carol.node(&shared, new).await;
    assert_eq!(node["sealed"]["wraps"][0]["ring"]["lineage"], 1);
    assert_eq!(bobs.reach(&shared, 1, 0), Reach::Waiting);
    assert!(bob.name(&node, &bobs).is_none());
    assert_eq!(
        carol.contents(&shared, new, &carols).await.unwrap(),
        b"without bob"
    );
    assert_eq!(
        carol.contents(&shared, old, &carols).await.unwrap(),
        b"before, again"
    );

    // Someone added later gets the whole history, both lineages.
    let mut eves = Keyring::default();
    add_to_folder(&mut ada, &team, &mut adas, &eve, "viewer").await;
    eve.take(&team, &mut eves).await;
    assert_eq!(
        eve.contents(&shared, new, &eves).await.unwrap(),
        b"without bob"
    );
    assert_eq!(
        eve.contents(&shared, old, &eves).await.unwrap(),
        b"before, again"
    );

    // The owner's second browser is offered the folder's keys.
    let other = ada.second_device(&server).await;
    drop(other);
    let pending = ada.get("/api/shares/pending").await.ok();
    assert!(
        pending["pending"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["accountId"] == shared.as_str() && p["own"] == true),
        "{pending}"
    );
    server.stop().await;
}
