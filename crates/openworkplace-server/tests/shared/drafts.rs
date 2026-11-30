//! Drafts over HTTP, as browsers use them: sealed records and attachments, revisions,
//! and the draft that goes when it is sent. The client side is
//! `openworkplace_types::{drafts, seal}`.

use openworkplace_types::drafts::{AttachedFile, DraftRecord};
use openworkplace_types::seal::{self, PartKind, Sealed};
use openworkplace_types::vault::hpke::X25519Secret;

use super::*;

fn b64(bytes: &[u8]) -> String {
    BASE64URL_NOPAD.encode(bytes)
}

fn wraps_json(objects: &[&Sealed]) -> Vec<Value> {
    objects
        .iter()
        .flat_map(|s| &s.wraps)
        .map(|w| json!({"objectId": w.object_id, "wrap": b64(&w.wrap)}))
        .collect()
}

fn record(draft: ObjectId, subject: &str, files: &[&Sealed]) -> DraftRecord {
    DraftRecord {
        v: 1,
        draft,
        kind: "new".into(),
        identity: "i".into(),
        to: format!("{CANARY}@remote.example"),
        cc: String::new(),
        bcc: String::new(),
        subject: subject.into(),
        body: format!("Body {CANARY}"),
        in_reply_to: None,
        references: Vec::new(),
        attachments: files
            .iter()
            .map(|f| AttachedFile {
                content: f.object_id,
                name: format!("{CANARY}.txt"),
                media_type: "text/plain".into(),
                size: 1,
            })
            .collect(),
    }
}

impl Member {
    async fn draft_keys(&mut self) -> Vec<[u8; 32]> {
        let found: Keys = serde_json::from_value(self.get("/api/files/keys").await.ok()).unwrap();
        let state = sharing::verified_identity(&self.did(), &found.key_log).unwrap();
        recipients(
            &state,
            &found.receive_keys,
            &mut HighWater::default(),
            now(),
        )
        .unwrap()
        .iter()
        .map(|r| r.key)
        .collect()
    }

    async fn attach(&mut self, file: &Sealed) -> Reply {
        let origin = self.person.browser.origin.clone();
        self.person
            .browser
            .send(
                Method::PUT,
                &format!("/api/drafts/attachments/{}", file.object_id),
                &[
                    ("content-type", "application/octet-stream"),
                    ("x-openworkplace-request", "1"),
                    ("origin", &origin),
                ],
                Some(file.bytes.clone()),
            )
            .await
    }

    /// Save `record` as draft `id`, wrapping the `new` files.
    async fn save(
        &mut self,
        record: &DraftRecord,
        base: Option<u32>,
        new: &[&Sealed],
        keys: &[[u8; 32]],
    ) -> Reply {
        let sealed = record.seal(self.account.parse().unwrap(), keys).unwrap();
        let mut objects = vec![&sealed];
        objects.extend(new);
        let attachments: Vec<ObjectId> = record.attachments.iter().map(|a| a.content).collect();
        let body = json!({
            "base": base,
            "record": {"objectId": sealed.object_id, "data": b64(&sealed.bytes)},
            "attachments": attachments,
            "wraps": wraps_json(&objects),
        });
        self.put(&format!("/api/drafts/{}", record.draft), body)
            .await
    }

    async fn drafts(&mut self) -> Vec<Value> {
        self.get("/api/drafts").await.ok()["drafts"]
            .as_array()
            .unwrap()
            .clone()
    }

    /// The record of a listed draft, if this device can open it.
    fn open_draft(&self, listed: &Value) -> Option<DraftRecord> {
        DraftRecord::open(
            &self.device.receive,
            self.account.parse().unwrap(),
            listed["id"].as_str().unwrap().parse().unwrap(),
            listed["record"]["objectId"]
                .as_str()
                .unwrap()
                .parse()
                .unwrap(),
            &decoded(&listed["record"]["data"]),
            &listed_wraps(listed),
        )
        .ok()
    }

    async fn remove_draft(&mut self, id: ObjectId, revision: u32) -> Reply {
        let origin = self.person.browser.origin.clone();
        self.person
            .browser
            .send(
                Method::DELETE,
                &format!("/api/drafts/{id}?revision={revision}"),
                &[("x-openworkplace-request", "1"), ("origin", &origin)],
                None,
            )
            .await
    }
}

fn listed_wraps(listed: &Value) -> Vec<ObjectWrap> {
    listed["wraps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| ObjectWrap {
            object_id: w["objectId"].as_str().unwrap().parse().unwrap(),
            wrap: ByteBuf::from(decoded(&w["wrap"])),
        })
        .collect()
}

#[tokio::test]
async fn drafts_are_kept_sealed_taken_up_elsewhere_and_go_when_sent() {
    let Some(server) = Server::start(true).await else {
        return;
    };
    let mut ada = Member::new(&server).await;
    let mut eve = Member::new(&server).await;
    let me: AccountId = ada.account.parse().unwrap();
    let keys = ada.draft_keys().await;
    let content = format!("attached {CANARY}").into_bytes();
    let file = seal::seal(me, PartKind::Attachment, &content, &keys).unwrap();
    let id = ObjectId::random().unwrap();
    let first = record(id, &format!("Plans {CANARY}"), &[&file]);

    // A file is there to take only once it is uploaded, whole and once.
    ada.save(&first, None, &[&file], &keys)
        .await
        .refused(409, "attachment_gone");
    assert_eq!(ada.attach(&file).await.status, 201);
    ada.attach(&file).await.refused(409, "attachment_exists");

    // Wraps are exactly for the current keys, the new file's among them.
    ada.save(&first, None, &[], &keys)
        .await
        .refused(409, "recipients_changed");
    ada.save(&first, None, &[&file], &[eve.device.receive.public()])
        .await
        .refused(409, "recipients_changed");
    assert_eq!(
        ada.save(&first, None, &[&file], &keys).await.ok()["revision"],
        1
    );

    let listed = ada.drafts().await;
    assert_eq!(listed.len(), 1);
    assert_eq!(ada.open_draft(&listed[0]).unwrap(), first);
    let got = ada
        .get(&format!("/api/drafts/attachments/{}", file.object_id))
        .await;
    assert_eq!(got.status, 200, "{}", got.text());
    let opened = seal::open(
        &ada.device.receive,
        me,
        PartKind::Attachment,
        file.object_id,
        &got.body,
        &listed_wraps(&listed[0]),
    )
    .unwrap();
    assert_eq!(opened.as_slice(), content);

    // Another person sees and changes nothing of it.
    assert!(eve.drafts().await.is_empty());
    eve.get(&format!("/api/drafts/attachments/{}", file.object_id))
        .await
        .refused(404, "not_found");
    eve.remove_draft(id, 1).await.ok();
    assert_eq!(ada.drafts().await.len(), 1);

    // Nothing readable is stored.
    assert!(!database_text(&server).await.contains(CANARY));
    for blob in files_under(&server.dir.join("blobs")) {
        let bytes = std::fs::read(blob).unwrap();
        assert!(!bytes.windows(CANARY.len()).any(|w| w == CANARY.as_bytes()));
    }

    // A browser added later opens it once the draft is saved again.
    let mut laptop = ada.second_device(&server).await;
    let listed = laptop.drafts().await;
    assert!(laptop.open_draft(&listed[0]).is_none());
    let keys = ada.draft_keys().await;
    let second = record(id, "Again", &[&file]);
    // The file the draft has needs no new wrap.
    assert_eq!(
        ada.save(&second, Some(1), &[], &keys).await.ok()["revision"],
        2
    );
    let listed = laptop.drafts().await;
    assert_eq!(laptop.open_draft(&listed[0]).unwrap(), second);

    // A save from an older revision changes nothing.
    laptop
        .save(&first, Some(1), &[], &keys)
        .await
        .refused(409, "conflict");
    laptop
        .save(&first, None, &[], &keys)
        .await
        .refused(409, "conflict");
    laptop.remove_draft(id, 1).await.refused(409, "conflict");

    // A file a save leaves out is gone.
    let third = record(id, "Without", &[]);
    laptop.save(&third, Some(2), &[], &keys).await.ok();
    ada.get(&format!("/api/drafts/attachments/{}", file.object_id))
        .await
        .refused(404, "not_found");

    // Sending removes the draft it names, if it is still that revision.
    let account = ada.account.clone();
    let found = submission(
        &mut ada.person.browser,
        json!([["Identity/get", {"accountId": account}, "i"]]),
    )
    .await;
    let identity = found["methodResponses"][0][1]["list"][0]["id"].clone();
    let from = ada.address.clone();
    for (revision, left) in [(2, 1), (3, 0)] {
        let blob = upload(
            &mut ada.person.browser,
            &account,
            &format!(
                "From: {from}\r\nTo: {}\r\nSubject: sent\r\n\r\nHello.\r\n",
                eve.address
            ),
        )
        .await;
        let create = json!({"accountId": account, "create": {"c1": {
            "identityId": identity, "blobId": blob.json()["blobId"],
            "sealedDraft": {"id": id, "revision": revision},
        }}});
        let reply = submission(
            &mut ada.person.browser,
            json!([["EmailSubmission/set", create, "s"]]),
        )
        .await;
        assert!(
            reply["methodResponses"][0][1]["created"]["c1"].is_object(),
            "{reply}"
        );
        assert_eq!(ada.drafts().await.len(), left);
    }

    // Removing a draft removes it; again is the same.
    let id = ObjectId::random().unwrap();
    ada.save(&record(id, "Short", &[]), None, &[], &keys)
        .await
        .ok();
    ada.remove_draft(id, 1).await.ok();
    ada.remove_draft(id, 1).await.ok();
    assert!(ada.drafts().await.is_empty());
    server.stop().await;
}
