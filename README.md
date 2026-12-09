# Sendhiiv Rust SDK

The official Rust library for [Sendhiiv](https://sendhiiv.com): send transactional email and SMS, verify one-time codes, and manage suppressions.

- Async, on Tokio and `reqwest` (with rustls, so no OpenSSL needed).

```bash
cargo add sendhiiv
```

## Send an email

```rust
use sendhiiv::{params::SendEmail, Client, Error};

#[tokio::main]
async fn main() {
    let client = Client::new(std::env::var("SENDHIIV_API_KEY").unwrap());

    let result = client.messages().send(&SendEmail {
        // from is optional: leave it out to send from the shared address
        // until your own domain is verified
        from: Some("Acme <hello@yourdomain.com>".into()),
        to: vec!["customer@example.com".into()],
        subject: Some("Welcome aboard".into()),
        html: Some("<p>Your account is ready.</p>".into()),
        ..Default::default()
    }, Some("welcome-42")).await;

    match result {
        Ok(res) => println!("{}", res["data"][0]["id"]), // store it: webhooks carry it as message_id
        Err(Error::Api { status, code, message, .. }) => eprintln!("{status} {code:?} {message}"),
        Err(e) => eprintln!("{e}"),
    }
}
```

## SMS and one-time codes

```rust
use sendhiiv::params::{CheckVerification, SendSms, StartVerification};

client.sms().send(&SendSms {
    to: vec!["08031234567".into()],
    message: "Your order has shipped.".into(),
    ..Default::default()
}, None).await?;

let v = client.verify().send(&StartVerification {
    to: "08031234567".into(),
    app_name: Some("Acme".into()),
    ..Default::default()
}, None).await?;

// later, when the user types the code:
let check = client.verify().check(&CheckVerification {
    id: v["data"]["id"].as_str().map(String::from),
    code: typed_code,
    ..Default::default()
}).await?;
if check["data"]["valid"] != true {
    println!("{}", check["data"]["result"]); // "incorrect", "expired", ...
}
```

## Everything else

```rust
client.messages().get("msg_...").await?;
client.sms().get("sms_...").await?;
let failed = client.sms().list_all(&[("status", "failed".into())]).await?;
client.sms().balance().await?;
client.verify().cancel("vrf_...").await?;
client.suppressions().list(&[("reason", "bounce".into())]).await?;
client.suppressions().remove("jane@example.com").await?;
```

Options: `Client::builder(key).timeout(Duration::from_secs(10)).max_retries(3).build()`. `Client` is cheap to clone; create one and share it.

## Retries

A `429` rate limit is always retried: it's rejected before anything is queued, so it can't send twice. A timeout, network error or `5xx` is retried only where it can't cause a duplicate:

| Call | Retried on timeout or 5xx? |
| --- | --- |
| Reads (`get`, `list`, `balance`) | Yes |
| `sms().send`, `verify().send` | Yes, always with the same idempotency key (generated if you don't pass one) |
| `messages().send` | No. Pass an idempotency key and retry it yourself |
| `verify().check` | No. A retry would use up one of the user's attempts |

## Test mode

Use a `sh_test_` key while you build: every check runs, nothing is sent, nothing is charged, and webhooks still fire with `"mode": "test"`. See [Test mode](https://sendhiiv.com/docs/test-mode/).

## Links

- [Docs](https://sendhiiv.com/docs/) · [API reference](https://sendhiiv.com/docs/api/) · [docs.rs](https://docs.rs/sendhiiv)
- Support: support@sendhiiv.com

MIT licensed.
