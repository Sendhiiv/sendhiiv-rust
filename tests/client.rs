use sendhiiv::params::{CheckVerification, ImportSuppressions, SendEmail, SendSms};
use sendhiiv::{Client, Error};
use serde_json::{json, Value};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

async fn setup() -> (MockServer, Client) {
    let server = MockServer::start().await;
    let client = Client::builder("sh_test_123")
        .base_url(format!("{}/api/v1", server.uri()))
        .no_retry_delay()
        .build();
    (server, client)
}

async fn received(server: &MockServer) -> Vec<Request> {
    server.received_requests().await.unwrap_or_default()
}

fn header(r: &Request, name: &str) -> Option<String> {
    r.headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}

fn body(r: &Request) -> Value {
    serde_json::from_slice(&r.body).unwrap_or(Value::Null)
}

fn email() -> SendEmail {
    SendEmail {
        to: vec!["a@b.com".into()],
        text: Some("x".into()),
        ..Default::default()
    }
}

#[tokio::test]
async fn sends_email_with_auth_and_idempotency() {
    let (server, client) = setup().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/messages"))
        .respond_with(
            ResponseTemplate::new(202).set_body_json(
                json!({"success": true, "data": [{"id": "msg_1", "to": "a@b.com"}]}),
            ),
        )
        .mount(&server)
        .await;
    let res = client
        .messages()
        .send(
            &SendEmail {
                to: vec!["a@b.com".into()],
                subject: Some("Hi".into()),
                html: Some("<p>Hi</p>".into()),
                reply_to: Some("help@x.com".into()),
                ..Default::default()
            },
            Some("order-1"),
        )
        .await
        .unwrap();
    let r = &received(&server).await[0];
    assert_eq!(
        header(r, "authorization").as_deref(),
        Some("Bearer sh_test_123")
    );
    assert_eq!(header(r, "idempotency-key").as_deref(), Some("order-1"));
    assert!(header(r, "user-agent")
        .unwrap()
        .starts_with("sendhiiv-rust/"));
    let b = body(r);
    assert_eq!(b["reply_to"], "help@x.com");
    assert!(b.get("text").is_none() && b.get("attachments").is_none());
    assert_eq!(res["data"][0]["id"], "msg_1");
}

#[tokio::test]
async fn email_has_no_key_unless_given() {
    let (server, client) = setup().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(202).set_body_json(json!({"success": true})))
        .mount(&server)
        .await;
    client.messages().send(&email(), None).await.unwrap();
    assert!(header(&received(&server).await[0], "idempotency-key").is_none());
}

#[tokio::test]
async fn errors_carry_code_and_compliance() {
    let (server, client) = setup().await;
    Mock::given(method("POST")).respond_with(ResponseTemplate::new(400).set_body_json(json!({
        "error": "Content blocked", "code": "CONTENT_COMPLIANCE_BLOCKED", "compliance": {"reasons": ["High-risk terms"]}
    }))).mount(&server).await;
    let e = client.messages().send(&email(), None).await.unwrap_err();
    assert_eq!(e.status(), 400);
    assert_eq!(e.code(), Some("CONTENT_COMPLIANCE_BLOCKED"));
    assert_eq!(e.compliance().unwrap()["reasons"][0], "High-risk terms");
    match e {
        Error::Api { message, .. } => assert_eq!(message, "Content blocked"),
        _ => panic!("want Api"),
    }
}

#[tokio::test]
async fn quota_errors_read_msg() {
    let (server, client) = setup().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(402).set_body_json(
                json!({"msg": "Top up to continue", "code": "INSUFFICIENT_CREDITS"}),
            ),
        )
        .mount(&server)
        .await;
    let e = client.messages().send(&email(), None).await.unwrap_err();
    assert_eq!(
        e.to_string(),
        "sendhiiv: Top up to continue (HTTP 402, INSUFFICIENT_CREDITS)"
    );
}

#[tokio::test]
async fn rate_limit_is_retried() {
    let (server, client) = setup().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("retry-after", "2")
                .set_body_json(json!({"error": "slow"})),
        )
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(202).set_body_json(json!({"success": true})))
        .mount(&server)
        .await;
    client.messages().send(&email(), None).await.unwrap();
    assert_eq!(received(&server).await.len(), 2);
}

#[tokio::test]
async fn email_not_retried_on_5xx() {
    let (server, client) = setup().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(503).set_body_json(json!({"error": "down"})))
        .mount(&server)
        .await;
    let e = client.messages().send(&email(), None).await.unwrap_err();
    assert_eq!(e.status(), 503);
    assert_eq!(received(&server).await.len(), 1);
}

#[tokio::test]
async fn network_failures_are_status_zero() {
    // Nothing listens on port 1.
    let client = Client::builder("sh_test_123")
        .base_url("http://127.0.0.1:1/api/v1")
        .no_retry_delay()
        .build();
    let e = client.messages().send(&email(), None).await.unwrap_err();
    assert_eq!(e.status(), 0);
    assert!(matches!(e, Error::Network(_)));
}

#[tokio::test]
async fn sms_always_keyed_and_retried_with_same_key() {
    let (server, client) = setup().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/sms/messages"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/sms/messages"))
        .respond_with(ResponseTemplate::new(202).set_body_json(json!({"success": true})))
        .mount(&server)
        .await;
    client
        .sms()
        .send(
            &SendSms {
                to: vec!["08031234567".into()],
                message: "Hi".into(),
                ..Default::default()
            },
            None,
        )
        .await
        .unwrap();
    let reqs = received(&server).await;
    assert_eq!(reqs.len(), 2);
    let k = header(&reqs[0], "idempotency-key").unwrap();
    assert!(k.starts_with("sdk_"));
    assert_eq!(header(&reqs[1], "idempotency-key").unwrap(), k);
}

#[tokio::test]
async fn verify_check_never_retried() {
    let (server, client) = setup().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    assert!(client
        .verify()
        .check(&CheckVerification {
            id: Some("vrf_1".into()),
            code: "123456".into(),
            ..Default::default()
        })
        .await
        .is_err());
    assert_eq!(received(&server).await.len(), 1);
}

#[tokio::test]
async fn list_all_follows_cursors() {
    let (server, client) = setup().await;
    Mock::given(method("GET")).respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": [{"id": "sms_1"}, {"id": "sms_2"}], "has_more": true, "next_cursor": "c2"})))
        .up_to_n_times(1).mount(&server).await;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"data": [{"id": "sms_3"}], "has_more": false})),
        )
        .mount(&server)
        .await;
    let all = client
        .sms()
        .list_all(&[("status", "failed".into())])
        .await
        .unwrap();
    let ids: Vec<&str> = all.iter().filter_map(|s| s["id"].as_str()).collect();
    assert_eq!(ids, vec!["sms_1", "sms_2", "sms_3"]);
    let reqs = received(&server).await;
    assert_eq!(reqs[0].url.query(), Some("status=failed"));
    assert!(reqs[1].url.query().unwrap().contains("cursor=c2"));
}

#[tokio::test]
async fn paths_are_encoded_and_none_dropped() {
    let (server, client) = setup().await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"success": true})))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"success": true})))
        .mount(&server)
        .await;
    client.suppressions().remove("a+b@x.com").await.unwrap();
    client
        .suppressions()
        .import(&ImportSuppressions {
            csv: "email".into(),
            reason: None,
        })
        .await
        .unwrap();
    let reqs = received(&server).await;
    assert_eq!(reqs[0].url.path(), "/api/v1/suppressions/a%2Bb%40x.com");
    assert!(body(&reqs[1]).get("reason").is_none());
}
