//! The callback service, called the way Huay calls it.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use huayapi::{
    Amount, Secret, Value,
    callback::{
        BalanceRequest, BoxError, Callback, CallbackResponse, CallbackService, NonceStore,
        StatusReply, TransactionReply, TransactionRequest, TransactionStatus, WalletError,
        WalletHandler,
    },
    json,
    reqwest::header::HeaderMap,
    signature::{canonical_json, sign},
};

const SECRET: &str = "callback-secret";

/// Answers by player id and remembers which methods ran.
#[derive(Default, Clone)]
struct Wallet(Arc<Mutex<Vec<&'static str>>>);

impl Wallet {
    fn answer(&self, method: &'static str, player: &str) -> Result<Amount, WalletError> {
        self.0.lock().unwrap().push(method);
        match player {
            "poor" => Err(WalletError::InsufficientFunds),
            "banned" => Err(WalletError::Rejected("PLAYER_BANNED".into())),
            "broken" => Err(std::io::Error::other("database password is hunter2").into()),
            _ => Ok(Amount::from_minor(150_000)),
        }
    }
}

impl WalletHandler for Wallet {
    async fn balance(&self, r: BalanceRequest) -> Result<Amount, WalletError> {
        self.answer("balance", &r.external_user_id)
    }
    async fn debit(&self, r: TransactionRequest) -> Result<TransactionReply, WalletError> {
        let balance = self.answer("debit", &r.external_user_id)?;
        Ok(TransactionReply {
            balance,
            transaction_id: Some(r.transaction_id),
        })
    }
    async fn credit(&self, r: TransactionRequest) -> Result<TransactionReply, WalletError> {
        Ok(self.answer("credit", &r.external_user_id)?.into())
    }
    async fn refund(&self, r: TransactionRequest) -> Result<TransactionReply, WalletError> {
        Ok(self.answer("refund", &r.external_user_id)?.into())
    }
    async fn transaction_status(&self, r: TransactionRequest) -> Result<StatusReply, WalletError> {
        let balance = self.answer("status", &r.external_user_id)?;
        Ok(StatusReply {
            status: TransactionStatus::Succeeded,
            balance: Some(balance),
            transaction_id: None,
        })
    }
}

fn signed(body: &Value) -> HeaderMap {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let nonce = format!("nonce-{:04}", COUNTER.fetch_add(1, Ordering::Relaxed));
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let signature = sign(&Secret::new(SECRET), now, &nonce, &canonical_json(body));
    let mut headers = HeaderMap::new();
    headers.insert("x-huay-timestamp", now.into());
    headers.insert("x-huay-nonce", nonce.parse().unwrap());
    headers.insert("x-huay-signature", signature.parse().unwrap());
    headers
}

fn transaction(player: &str, operation: &str) -> Value {
    json!({"transactionId": "tx1", "externalUserId": player, "currency": "THB",
           "amount": "100.00", "reference": "bet:k1", "operation": operation})
}

async fn call(callback: Callback, body: Value) -> CallbackResponse {
    CallbackService::new(SECRET, Wallet::default())
        .handle(callback, &signed(&body), body.to_string().as_bytes())
        .await
}

fn ok(body: Value) -> CallbackResponse {
    CallbackResponse { status: 200, body }
}

#[tokio::test]
async fn answers_each_callback() {
    let balance = json!({"externalUserId": "u1", "currency": "THB"});
    assert_eq!(
        call(Callback::Balance, balance).await,
        ok(json!({"ok": true, "balance": "1500.00"}))
    );
    assert_eq!(
        call(Callback::Debit, transaction("u1", "debit")).await,
        ok(json!({"ok": true, "balance": "1500.00", "transactionId": "tx1"}))
    );
    assert_eq!(
        call(Callback::Credit, transaction("u1", "credit")).await,
        ok(json!({"ok": true, "balance": "1500.00"}))
    );
    assert_eq!(
        call(Callback::Refund, transaction("u1", "refund")).await,
        ok(json!({"ok": true, "balance": "1500.00"}))
    );
    // The status callback carries the body of the original transaction, whatever it was.
    assert_eq!(
        call(Callback::TransactionStatus, transaction("u1", "refund")).await,
        ok(json!({"ok": true, "status": "succeeded", "balance": "1500.00"}))
    );
}

#[tokio::test]
async fn rejections_are_answers_but_failures_are_not() {
    let debit = |player| call(Callback::Debit, transaction(player, "debit"));
    assert_eq!(
        debit("poor").await,
        ok(json!({"ok": false, "error": "INSUFFICIENT_FUNDS"}))
    );
    assert_eq!(
        debit("banned").await,
        ok(json!({"ok": false, "error": "PLAYER_BANNED"}))
    );
}

/// Huay asks what happened only after a timeout, so an uncertain outcome must neither be
/// answered quickly nor look like a rejection.
#[tokio::test]
async fn uncertain_outcomes_are_held_back() {
    let hold = Duration::from_millis(200);
    let service = CallbackService::new(SECRET, Wallet::default()).hold_unknown_for(hold);
    for (callback, operation) in [
        (Callback::Debit, "debit"),
        (Callback::Credit, "credit"),
        (Callback::Refund, "refund"),
    ] {
        let body = transaction("broken", operation);
        let start = Instant::now();
        let response = service
            .handle(callback, &signed(&body), body.to_string().as_bytes())
            .await;
        assert!(start.elapsed() >= hold);
        assert_eq!(response.status, 500);
        assert_eq!(response.body, json!({"error": "INTERNAL_ERROR"}));
    }

    // These two have an answer of their own and need not wait.
    let start = Instant::now();
    let status = call(Callback::TransactionStatus, transaction("broken", "debit")).await;
    assert_eq!(status, ok(json!({"ok": true, "status": "unknown"})));
    let balance = json!({"externalUserId": "broken", "currency": "THB"});
    assert_eq!(call(Callback::Balance, balance).await.status, 500);
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn bad_requests_never_reach_the_wallet() {
    let wallet = Wallet::default();
    let errors = Arc::new(AtomicU32::new(0));
    let counter = errors.clone();
    let service = CallbackService::new(SECRET, wallet.clone()).on_error(move |_, _| {
        counter.fetch_add(1, Ordering::Relaxed);
    });
    let good = transaction("u1", "debit");
    let raw = good.to_string();

    // Tampered amount.
    let tampered = raw.replace("100.00", "1.00");
    let headers = signed(&good);
    assert_eq!(
        service
            .handle(Callback::Debit, &headers, tampered.as_bytes())
            .await
            .status,
        401
    );
    // No headers.
    assert_eq!(
        service
            .handle(Callback::Debit, &HeaderMap::new(), raw.as_bytes())
            .await
            .status,
        401
    );
    // A debit sent to /credit.
    assert_eq!(
        service
            .handle(Callback::Credit, &signed(&good), raw.as_bytes())
            .await
            .status,
        400
    );
    // Amounts that would move money the wrong way or cannot be represented.
    for amount in [json!("-5.00"), json!("0.00"), json!("1.005"), json!(100)] {
        let mut body = good.clone();
        body["amount"] = amount;
        let response = service
            .handle(Callback::Debit, &signed(&body), body.to_string().as_bytes())
            .await;
        assert_eq!(response.status, 400, "{body}");
    }
    assert!(wallet.0.lock().unwrap().is_empty());
    assert_eq!(errors.load(Ordering::Relaxed), 7);

    // The failed forgery did not use the nonce up; the real request works once.
    assert_eq!(
        service
            .handle(Callback::Debit, &headers, raw.as_bytes())
            .await
            .status,
        200
    );
    assert_eq!(
        service
            .handle(Callback::Debit, &headers, raw.as_bytes())
            .await
            .status,
        401
    );
    assert_eq!(*wallet.0.lock().unwrap(), ["debit"]);
}

#[tokio::test]
async fn a_failing_nonce_store_stops_the_request() {
    struct Down;
    impl NonceStore for Down {
        async fn insert(&self, _: &str, _: i64) -> Result<bool, BoxError> {
            Err("store is down".into())
        }
    }
    let wallet = Wallet::default();
    let service = CallbackService::with_nonce_store(SECRET, wallet.clone(), Down)
        .hold_unknown_for(Duration::ZERO);
    let body = transaction("u1", "debit");
    let response = service
        .handle(Callback::Debit, &signed(&body), body.to_string().as_bytes())
        .await;
    assert_eq!(response.status, 500);
    assert!(wallet.0.lock().unwrap().is_empty());
}

#[test]
fn paths_round_trip() {
    for callback in Callback::ALL {
        assert_eq!(Callback::from_path(callback.path()), Some(callback));
    }
    assert_eq!(Callback::from_path("/other"), None);
}

#[cfg(feature = "axum")]
#[tokio::test]
async fn router_serves_all_callbacks() {
    let service = CallbackService::new(SECRET, Wallet::default());
    let app = axum::Router::new().nest("/huay", huayapi::callback::router(service));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/huay", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });

    let http = huayapi::reqwest::Client::new();
    for (callback, body) in [
        (
            Callback::Balance,
            json!({"externalUserId": "u1", "currency": "THB"}),
        ),
        (Callback::Debit, transaction("u1", "debit")),
        (Callback::Credit, transaction("u1", "credit")),
        (Callback::Refund, transaction("u1", "refund")),
        (Callback::TransactionStatus, transaction("u1", "debit")),
    ] {
        let url = format!("{base}{}", callback.path());
        let response = http
            .post(url)
            .headers(signed(&body))
            .body(body.to_string())
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers()["content-type"], "application/json");
        let answer: Value = serde_json::from_slice(&response.bytes().await.unwrap()).unwrap();
        assert_eq!(
            (&answer["ok"], &answer["balance"]),
            (&json!(true), &json!("1500.00"))
        );
    }
}
