//! Tracking pixel and known tracker classification.
#![cfg_attr(
    test,
    allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)
)]

use openworkplace_sanitizer::{Options, RemoteRef, Signal, sanitize_html};

fn first(html: &str) -> RemoteRef {
    sanitize_html(html, &Options::default())
        .unwrap()
        .remote_refs()[0]
        .clone()
}

#[test]
fn known_open_pixels() {
    let cases = [
        (
            "https://abc.r.us-east-1.awstrack.me/I0/x/1x1.gif",
            "Amazon SES",
        ),
        ("https://u1.ct.sendgrid.net/wf/open?upn=abc", "SendGrid"),
        ("https://links.shop.example/wf/open?upn=abc", "SendGrid"),
        ("https://email.mg.shop.example/o/eJwVzEsOwiAQ", "Mailgun"),
        (
            "https://x.us1.list-manage.com/track/open.php?u=1&id=2&e=3",
            "Mailchimp",
        ),
        ("https://t.hubspotemail.net/e2t/o/abc", "HubSpot"),
        (
            "https://pixel.inbox.exacttarget.com/pixel.gif?x=1",
            "Salesforce Marketing Cloud",
        ),
        ("https://trk.klaviyomail.com/o/abc", "Klaviyo"),
        ("https://x.sendibtd.com/a.png", "Brevo"),
        ("https://pstmrk.it/open?m=1", "Postmark"),
        ("https://rs6.net/on.jsp?x=1", "Constant Contact"),
        ("https://r.superhuman.com/abc.gif", "Superhuman"),
        ("https://mailtrack.io/trace/mail/abc.png", "Mailtrack"),
        ("https://t.yesware.com/t/abc", "Yesware"),
        ("https://track.mixmax.com/api/track/v2/abc", "Mixmax"),
        ("https://mailfoogae.appspot.com/t?x=1", "Streak"),
        ("https://track.customer.io/e/o/abc", "Customer.io"),
        ("https://substack.com/o/abc", "Substack"),
        ("https://emltrk.com/abc", "Litmus"),
    ];
    for (url, vendor) in cases {
        let r = first(&format!(r#"<img src="{url}">"#));
        let t = r.tracker.unwrap_or_else(|| panic!("no tracker for {url}"));
        assert_eq!(t.vendor, vendor, "{url}");
        assert!(r.tracking_pixel, "{url}");
    }
}

#[test]
fn look_alike_hosts_are_not_matched() {
    for url in [
        "https://notsendgrid.example/logo.png",
        "https://awstrack.me.example.com/logo.png",
        "https://example.com/rs6.net/on.png",
        "https://images.example.com/open-day.png",
    ] {
        let r = first(&format!(r#"<img src="{url}" width="300" height="100">"#));
        assert!(r.tracker.is_none(), "{url}: {:?}", r.tracker);
        assert!(!r.tracking_pixel, "{url}");
    }
}

#[test]
fn structural_pixels() {
    for html in [
        r#"<img src="https://x.example/a" width="1" height="1">"#,
        r#"<img src="https://x.example/a" width="0" height="0">"#,
        r#"<img src="https://x.example/a" style="width:1px;height:1px">"#,
        r#"<img src="https://x.example/a" style="display:none">"#,
        r#"<div style="visibility:hidden"><img src="https://x.example/a"></div>"#,
        r#"<div style="opacity:0"><p><img src="https://x.example/a"></p></div>"#,
        r#"<div style="width:1px;height:1px;background-image:url(https://x.example/a)"></div>"#,
    ] {
        assert!(first(html).tracking_pixel, "{html}");
    }
    let r = first(r#"<img src="https://x.example/a" width="600" height="1">"#);
    assert!(!r.tracking_pixel, "a one pixel high rule is not a pixel");
}

#[test]
fn recipient_address_in_url() {
    let options = Options {
        recipient: Some("Reader@Example.com".into()),
        ..Options::default()
    };
    for url in [
        "https://x.example/a?e=reader@example.com",
        "https://x.example/a?e=reader%40example.com",
        "https://x.example/a?e=cmVhZGVyQGV4YW1wbGUuY29t",
    ] {
        let doc = sanitize_html(&format!(r#"<img src="{url}">"#), &options).unwrap();
        let r = &doc.remote_refs()[0];
        assert!(r.signals.contains(&Signal::Recipient), "{url}");
        assert!(r.tracking_pixel);
    }
}

#[test]
fn click_trackers_are_marked_on_links() {
    let doc = sanitize_html(
        r#"<a href="https://x.us1.list-manage.com/track/click?u=1">a</a>"#,
        &Options::default(),
    )
    .unwrap();
    assert_eq!(doc.links()[0].tracker.as_ref().unwrap().vendor, "Mailchimp");
}

#[test]
fn one_entry_per_url_and_kind() {
    let doc = sanitize_html(
        r#"<img src="https://x.example/a"><img src="https://x.example/a" width=1 height=1>"#,
        &Options::default(),
    )
    .unwrap();
    assert_eq!(doc.remote_refs().len(), 1);
    assert!(doc.remote_refs()[0].tracking_pixel);
}
