//! Every endpoint against a mock server: method, path, query, body and authentication go
//! out as the reference says, and its answers parse.

use std::time::Duration;

use huayapi::{
    Amount, BetCode, Decimal, Error, ErrorCode, HuayClient, MarketKind, NaiveDate, Operation,
    PublicRoundsQuery, Secret, TicketStatus, Value, WalletMode, WalletTransactionState,
    admin::Admin,
    json,
    member::{BetLine, IdempotencyKey, Member, QuoteRequest, SetLine, TicketsQuery},
    partner::{
        CreditDirection, CreditRequest, CreditTarget, LaunchRequest, MembersQuery, Partner,
        RecordsQuery, WalletTransactionsQuery, WalletUpdate,
    },
    signature,
};
use wiremock::{Mock, MockServer, Request, ResponseTemplate, matchers::any};

const SECRET: &str = "partner-secret";

struct Api {
    server: MockServer,
    client: HuayClient,
}

/// A server that gives every request the same answer.
async fn api(status: u16, answer: Value) -> Api {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(status).set_body_json(answer))
        .mount(&server)
        .await;
    let client = HuayClient::new(server.uri(), "t1").unwrap();
    Api { server, client }
}

impl Api {
    fn partner(&self) -> Partner {
        self.client.partner("p1", SECRET)
    }

    fn member(&self) -> Member {
        self.client.member("player-token")
    }

    fn admin(&self) -> Admin {
        self.client.admin("admin-token")
    }

    /// The only request received.
    async fn request(&self) -> Request {
        let mut requests = self.server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 1);
        requests.pop().unwrap()
    }

    /// Checks the request line and body; returns the request for further checks.
    async fn sent(&self, line: &str, body: Value) -> Request {
        let request = self.request().await;
        let mut target = request.url.path().to_owned();
        if let Some(query) = request.url.query() {
            target = format!("{target}?{query}");
        }
        assert_eq!(format!("{} {target}", request.method), line);
        let sent = match &request.body[..] {
            [] => Value::Null,
            bytes => serde_json::from_slice(bytes).unwrap(),
        };
        assert_eq!(sent, body, "{line}");
        request
    }

    async fn signed(&self, line: &str, body: Value) {
        let request = self.sent(line, body).await;
        assert_eq!(request.headers["x-huay-tenant"], "t1");
        assert_eq!(request.headers["content-type"], "application/json");
        assert!(!request.headers.contains_key("authorization"));
        let now = request.headers["x-huay-timestamp"]
            .to_str()
            .unwrap()
            .parse()
            .unwrap();
        let body: &[u8] = if request.body.is_empty() {
            b"{}"
        } else {
            &request.body
        };
        signature::verify(&Secret::new(SECRET), &request.headers, body, now).unwrap();
        assert!(!format!("{request:?}").contains(SECRET));
    }

    async fn bearer(&self, token: &str, line: &str, body: Value) -> Request {
        let request = self.sent(line, body).await;
        assert_eq!(request.headers["authorization"], format!("Bearer {token}"));
        assert!(!request.headers.contains_key("x-huay-signature"));
        request
    }

    async fn unsigned(&self, line: &str, body: Value) {
        let request = self.sent(line, body).await;
        assert!(!request.headers.contains_key("authorization"));
        assert!(!request.headers.contains_key("x-huay-signature"));
    }
}

fn amount(s: &str) -> Amount {
    s.parse().unwrap()
}

fn day(s: &str) -> NaiveDate {
    s.parse().unwrap()
}

// ---- partner ----

#[tokio::test]
async fn launch() {
    let api = api(
        200,
        json!({"loginUrl": "https://play.test/?token=x", "expiresIn": 60, "accountId": "a1"}),
    )
    .await;
    let request = LaunchRequest::new("player_1001", "", "THB");
    let launch = api.partner().launch(&request).await.unwrap();
    assert_eq!((launch.expires_in, launch.account_id.as_str()), (60, "a1"));
    api.signed(
        "POST /v1/partners/p1/launch",
        json!({"externalUserId": "player_1001", "displayName": "", "currency": "THB"}),
    )
    .await;
}

fn member_json() -> Value {
    json!({"accountId": "a1", "externalUserId": "u/1", "username": "u1", "displayName": "U",
           "active": true, "createdAt": "2026-12-01T00:00:00Z"})
}

#[tokio::test]
async fn members() {
    let api = api(200, json!({"items": [member_json()], "next": "c2"})).await;
    let query = MembersQuery {
        after: Some("c1".into()),
        limit: Some(20),
        active: Some(false),
        q: Some("a b".into()),
    };
    let page = api.partner().members(&query).await.unwrap();
    assert_eq!(page.next.as_deref(), Some("c2"));
    assert_eq!(
        page.items[0].created_at.as_deref(),
        Some("2026-12-01T00:00:00Z")
    );
    api.signed(
        "GET /v1/partners/p1/members?after=c1&limit=20&status=inactive&q=a+b",
        Value::Null,
    )
    .await;
}

#[tokio::test]
async fn member() {
    let api = api(200, member_json()).await;
    assert!(api.partner().member("u/1").await.unwrap().active);
    api.signed("GET /v1/partners/p1/members/u%2F1", Value::Null)
        .await;
}

#[tokio::test]
async fn create_member() {
    let api = api(
        200,
        json!({"accountId": "a1", "externalUserId": "u1", "created": false}),
    )
    .await;
    let request = LaunchRequest::new("u1", "U", "THB");
    assert!(!api.partner().create_member(&request).await.unwrap().created);
    api.signed(
        "POST /v1/partners/p1/members",
        json!({"externalUserId": "u1", "displayName": "U", "currency": "THB"}),
    )
    .await;
}

#[tokio::test]
async fn update_member() {
    let api = api(200, json!({"updated": true})).await;
    api.partner().update_member("u1", "ใหม่").await.unwrap();
    api.signed(
        "PUT /v1/partners/p1/members/u1",
        json!({"displayName": "ใหม่"}),
    )
    .await;
}

#[tokio::test]
async fn set_member_password() {
    let api = api(200, json!({"updated": true})).await;
    api.partner()
        .set_member_password("u1", "long-password")
        .await
        .unwrap();
    api.signed(
        "POST /v1/partners/p1/members/u1/password",
        json!({"password": "long-password"}),
    )
    .await;
}

#[tokio::test]
async fn set_member_active() {
    let api = api(200, json!({"active": false, "sessionsRevoked": 2})).await;
    let status = api.partner().set_member_active("u1", false).await.unwrap();
    assert_eq!((status.active, status.sessions_revoked), (false, Some(2)));
    api.signed(
        "POST /v1/partners/p1/members/u1/status",
        json!({"active": false}),
    )
    .await;
}

#[tokio::test]
async fn revoke_sessions() {
    for (session, body) in [(None, json!({})), (Some("s1"), json!({"sessionId": "s1"}))] {
        let api = api(200, json!({"revoked": 3})).await;
        assert_eq!(
            api.partner().revoke_sessions("u1", session).await.unwrap(),
            3
        );
        api.signed("POST /v1/partners/p1/members/u1/sessions/revoke", body)
            .await;
    }
}

#[tokio::test]
async fn wallet() {
    let api = api(200, json!({
        "callbackUrl": "https://me.test/huay", "currency": "THB", "timeoutMs": 5000, "active": false,
        "playerBaseUrl": null, "allowedOrigins": ["https://me.test"], "secretConfigured": true
    }))
    .await;
    let wallet = api.partner().wallet().await.unwrap();
    assert_eq!((wallet.timeout_ms, wallet.active), (Some(5000), false));
    api.signed("GET /v1/partners/p1/wallet", Value::Null).await;
}

#[tokio::test]
async fn update_wallet() {
    let api = api(200, json!({"ok": true})).await;
    let update = WalletUpdate {
        secret: Some("new-secret".into()),
        active: Some(true),
        ..Default::default()
    };
    assert!(!format!("{update:?}").contains("new-secret"));
    api.partner().update_wallet(&update).await.unwrap();
    api.signed(
        "PUT /v1/partners/p1/wallet",
        json!({"secret": "new-secret", "active": true}),
    )
    .await;
}

#[tokio::test]
async fn wallet_transactions() {
    let api = api(
        200,
        json!({"items": [{
        "transactionId": "tx1", "externalUserId": "u1", "ticketId": "k1", "operation": "refund",
        "amount": "10.00", "state": "unknown", "reference": "refund:k1", "providerReference": null,
        "attempts": 3, "error": "timeout", "createdAt": 1767225600, "updatedAt": null
    }], "next": null}),
    )
    .await;
    let query = WalletTransactionsQuery {
        state: Some(WalletTransactionState::Unknown),
        from: Some(day("2026-12-01")),
        to: Some(day("2026-12-23")),
        ..Default::default()
    };
    let page = api.partner().wallet_transactions(&query).await.unwrap();
    let item = &page.items[0];
    assert_eq!(
        (item.operation, item.amount),
        (Operation::Refund, amount("10"))
    );
    assert_eq!(item.state, WalletTransactionState::Unknown);
    assert_eq!(item.created_at.as_deref(), Some("1767225600"));
    api.signed(
        "POST /v1/partners/p1/wallet-transactions",
        json!({"state": "unknown", "from": "2026-12-01", "to": "2026-12-23"}),
    )
    .await;
}

#[tokio::test]
async fn recheck_transaction() {
    let api = api(
        200,
        json!({"transactionId": "tx1", "state": "succeeded", "balance": "5.00"}),
    )
    .await;
    let recheck = api.partner().recheck_transaction("tx1").await.unwrap();
    assert_eq!(recheck.balance, Some(amount("5")));
    api.signed(
        "POST /v1/partners/p1/wallet-transactions/tx1/recheck",
        json!({}),
    )
    .await;
}

#[tokio::test]
async fn credit() {
    let answer = json!({"balance": "900.00", "childBalance": "100.00", "accountId": "a1",
                        "username": "u1", "direction": "withdraw", "amount": "50.50"});
    let api = api(200, answer).await;
    let target = CreditTarget::Username("u1".into());
    let request = CreditRequest::withdraw(target, amount("50.5"), "ref-1");
    let result = api.partner().credit(&request).await.unwrap();
    assert_eq!(result.direction, CreditDirection::Withdraw);
    assert_eq!(result.child_balance, amount("100"));
    api.signed(
        "POST /v1/partners/p1/credit",
        json!({"username": "u1", "amount": "50.50", "direction": "withdraw", "reference": "ref-1"}),
    )
    .await;

    let by_id = CreditRequest::deposit(CreditTarget::AccountId("a1".into()), amount("1"), "");
    assert_eq!(
        serde_json::to_value(by_id).unwrap(),
        json!({"accountId": "a1", "amount": "1.00", "direction": "deposit", "reference": ""})
    );
}

#[tokio::test]
async fn credit_of_nothing_is_not_sent() {
    let api = api(200, json!({})).await;
    let request = CreditRequest::deposit(CreditTarget::Username("u1".into()), Amount::ZERO, "");
    let error = api.partner().credit(&request).await.unwrap_err();
    assert!(matches!(error, Error::Invalid(_)) && !error.outcome_unknown());
    assert!(api.server.received_requests().await.unwrap().is_empty());
}

/// The sample of the reference, word for word.
fn sample_record() -> Value {
    json!({
        "ticketId": "…",
        "externalUserId": "player_1001",
        "status": "settled",
        "marketTitle": "หวยรัฐบาลไทย",
        "stake": "100.00",
        "debit": "100.00",
        "payout": "9000.00",
        "result": { "two_top": ["42"], "two_under": ["17"] },
        "lines": [{
            "lineNo": 1, "code": "two_top", "codeTitle": "2ตัวบน", "number": "42",
            "stake": "100.00", "debit": "100.00", "rate": "90", "units": 1,
            "won": true, "payout": "9000.00"
        }],
        "transactions": [
            { "operation": "debit", "amount": "100.00", "state": "succeeded", "reference": "bet:…" },
            { "operation": "credit", "amount": "9000.00", "state": "succeeded", "reference": "settle:…" }
        ]
    })
}

#[tokio::test]
async fn one_record() {
    let by_ticket = api(200, json!({"record": sample_record()})).await;
    let record = by_ticket.partner().record_by_ticket("k1").await.unwrap();
    assert_eq!(record.status, TicketStatus::Settled);
    assert_eq!(record.payout, Some(amount("9000")));
    assert_eq!(record.result.unwrap().numbers(&BetCode::TwoUnder), ["17"]);
    assert_eq!(record.lines[0].rate, Some(Decimal::from(90)));
    assert_eq!(record.transactions[1].operation, Operation::Credit);
    by_ticket
        .signed("POST /v1/partners/p1/records", json!({"ticketId": "k1"}))
        .await;

    let by_transaction = api(200, json!({"record": sample_record()})).await;
    by_transaction
        .partner()
        .record_by_transaction("tx1")
        .await
        .unwrap();
    by_transaction
        .signed(
            "POST /v1/partners/p1/records",
            json!({"transactionId": "tx1"}),
        )
        .await;
}

#[tokio::test]
async fn records() {
    let mut open = sample_record();
    open["status"] = json!("accepted");
    open["payout"] = Value::Null;
    open["result"] = Value::Null;
    open["lines"][0]["won"] = Value::Null;
    open["lines"][0]["payout"] = Value::Null;
    let api = api(200, json!({"items": [open], "next": "c2"})).await;
    let mut query = RecordsQuery::new("u1", day("2026-12-01"), day("2026-12-02"));
    query.limit = Some(100);
    let page = api.partner().records(&query).await.unwrap();
    assert_eq!(page.items[0].status, TicketStatus::Other("accepted".into()));
    assert_eq!(page.items[0].lines[0].won, None);
    api.signed(
        "POST /v1/partners/p1/records",
        json!({"externalUserId": "u1", "from": "2026-12-01", "to": "2026-12-02", "limit": 100}),
    )
    .await;
}

// ---- sessions and public ----

#[tokio::test]
async fn sessions() {
    let answer = json!({"accessToken": "jwt-a", "refreshToken": "jwt-r", "expiresIn": 900,
                        "balance": "1500.00", "partnerId": "p1"});
    let get = api(200, answer.clone()).await;
    let session = get.client.session("a+b/c").await.unwrap();
    assert_eq!(session.balance, amount("1500"));
    assert_eq!(session.access_token.expose(), "jwt-a");
    assert!(!format!("{session:?}").contains("jwt-"));
    get.unsigned("GET /v1/partner/session?token=a%2Bb%2Fc", Value::Null)
        .await;

    let post = api(200, answer).await;
    post.client.exchange_session("tok").await.unwrap();
    post.unsigned("POST /v1/partner/session/exchange", json!({"token": "tok"}))
        .await;
}

#[tokio::test]
async fn auth() {
    let refresh = api(200, json!({"accessToken": "jwt-b"})).await;
    let tokens = refresh.client.refresh_token("jwt-r").await.unwrap();
    assert!(tokens.refresh_token.is_none());
    refresh
        .unsigned("POST /v1/auth/token", json!({"refreshToken": "jwt-r"}))
        .await;

    let login = api(200, json!({"accessToken": "jwt-c"})).await;
    login
        .client
        .admin_login(&json!({"username": "x"}))
        .await
        .unwrap();
    login
        .unsigned("POST /v1/auth/login", json!({"username": "x"}))
        .await;
}

fn round_json() -> Value {
    json!({"id": "r1", "market_id": "game_27", "round_no": 1, "opens_at": "a", "closes_at": "b",
           "status": "settled", "result": {"three_top": ["482"], "two_under": ["17"]}})
}

#[tokio::test]
async fn public_rounds() {
    let api = api(200, json!({"items": [round_json()]})).await;
    let mut query = PublicRoundsQuery::new(day("2026-12-23"));
    query.market_id = Some("game_27".into());
    let page = api.client.public_rounds(&query).await.unwrap();
    assert_eq!(page.items[0].round_no.as_deref(), Some("1"));
    api.unsigned(
        "GET /v1/public/t1/rounds?date=2026-12-23&marketId=game_27",
        Value::Null,
    )
    .await;
}

#[tokio::test]
async fn latest_result() {
    let found = api(200, json!({"item": round_json()})).await;
    let round = found
        .client
        .latest_result("game_27", day("2026-12-23"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(round.result.unwrap().numbers(&BetCode::ThreeTop), ["482"]);
    found
        .unsigned(
            "GET /v1/public/t1/results/latest?marketId=game_27&before=2026-12-23",
            Value::Null,
        )
        .await;

    let none = api(200, json!({"item": null})).await;
    assert!(
        none.client
            .latest_result("m", day("2026-12-23"))
            .await
            .unwrap()
            .is_none()
    );
}

// ---- member ----

#[tokio::test]
async fn markets() {
    let api = api(
        200,
        json!({"items": [{"id": "game_27", "title": "หวย", "kind": "set"}]}),
    )
    .await;
    let markets = api.member().markets().await.unwrap();
    assert_eq!(markets[0].kind, MarketKind::Set);
    api.bearer("player-token", "GET /v1/markets", Value::Null)
        .await;
}

#[tokio::test]
async fn round() {
    let api = api(200, json!({
        "id": "r1", "marketId": "game_27", "title": "หวย", "kind": "normal", "opensAt": "a",
        "closesAt": "b", "shootClosesAt": null, "status": "open", "result": null, "config": {},
        "rates": [{"code": "two_top", "config": {"rate": "90", "min": 1, "max": 0.5, "step": [1]}}]
    }))
    .await;
    let round = api.member().round("r1").await.unwrap();
    let config = &round.rates[0].config;
    assert_eq!(config.rate, Some(Decimal::from(90)));
    assert_eq!(config.max, Some(Decimal::new(5, 1)));
    assert_eq!(config.extra["step"], json!([1]));
    api.bearer("player-token", "GET /v1/rounds/r1", Value::Null)
        .await;
}

#[tokio::test]
async fn quote_and_bet() {
    let line = BetLine::new(BetCode::TwoTop, "42", amount("100")).unwrap();
    let request = QuoteRequest::new("r1", vec![line]);
    let lines = json!([{"code": "two_top", "number": "42", "amount": "100.00"}]);

    let quoting = api(
        200,
        json!({"quoteHash": "ab12", "stake": "100.00", "debit": "95.00", "lines": [
        {"code": "two_top", "number": "42", "stake": "100.00", "debit": "95.00", "rate": "90"}]}),
    )
    .await;
    let quote = quoting.member().quote(&request).await.unwrap();
    assert_eq!(quote.debit, amount("95"));
    quoting
        .bearer(
            "player-token",
            "POST /v1/bets/quote",
            json!({"roundId": "r1", "lines": lines}),
        )
        .await;

    let betting = api(
        201,
        json!({"id": "k1", "status": "accepted", "balance": "1405.00"}),
    )
    .await;
    let key = IdempotencyKey::from("key-1");
    let bet = betting
        .member()
        .place_bet(&key, &request.accept(&quote))
        .await
        .unwrap();
    assert_eq!((bet.balance, bet.stake), (amount("1405"), None));
    let sent = betting
        .bearer(
            "player-token",
            "POST /v1/bets",
            json!({"roundId": "r1", "lines": lines, "quoteHash": "ab12"}),
        )
        .await;
    assert_eq!(sent.headers["idempotency-key"], "key-1");
}

#[tokio::test]
async fn line_count_is_checked_before_sending() {
    let api = api(200, json!({})).await;
    let line = BetLine::new(BetCode::RunTop, "1", amount("1")).unwrap();
    for count in [0, 201] {
        let request = QuoteRequest::new("r1", vec![line.clone(); count]);
        assert!(matches!(
            api.member().quote(&request).await,
            Err(Error::Invalid(_))
        ));
    }
    assert!(api.server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn sets() {
    let quoting = api(200, json!({"any": 1})).await;
    let lines = [SetLine::new("0123", 2).unwrap()];
    assert_eq!(
        quoting.member().quote_set("r1", &lines).await.unwrap(),
        json!({"any": 1})
    );
    let body = json!({"roundId": "r1", "lines": [{"number": "0123", "units": 2}]});
    quoting
        .bearer("player-token", "POST /v1/sets/quote", body.clone())
        .await;

    let buying = api(200, json!({})).await;
    buying
        .member()
        .buy_set(&"key-2".into(), &body)
        .await
        .unwrap();
    let sent = buying
        .bearer("player-token", "POST /v1/sets/buy", body)
        .await;
    assert_eq!(sent.headers["idempotency-key"], "key-2");
}

fn ticket_json() -> Value {
    json!({"id": "k1", "round_id": "r1", "status": "settled", "kind": "normal", "stake": "1.00",
           "debit": "1.00", "payout": "0.00", "created_at": "a", "settled_at": null})
}

#[tokio::test]
async fn tickets() {
    let api = api(200, json!({"items": [ticket_json()], "next": null})).await;
    let query = TicketsQuery {
        round_id: Some("r1".into()),
        status: Some(TicketStatus::Settled),
        limit: Some(10),
        after: Some("c1".into()),
    };
    assert_eq!(
        api.member().tickets(&query).await.unwrap().items[0].payout,
        Some(Amount::ZERO)
    );
    let line = "GET /v1/tickets?roundId=r1&status=settled&limit=10&after=c1";
    api.bearer("player-token", line, Value::Null).await;
}

#[tokio::test]
async fn ticket() {
    let mut answer = ticket_json();
    answer["lines"] = json!([{"line_no": 1, "code": "run_top", "number": "4", "stake": "1.00",
                              "debit": "1.00", "rate": "3.2", "units": null}]);
    let api = api(200, answer).await;
    let detail = api.member().ticket("k1").await.unwrap();
    assert_eq!(detail.ticket.id, "k1");
    assert_eq!(detail.lines[0].rate, Some(Decimal::new(32, 1)));
    api.bearer("player-token", "GET /v1/tickets/k1", Value::Null)
        .await;
}

#[tokio::test]
async fn cancel_ticket() {
    let api = api(
        200,
        json!({"id": "k1", "status": "cancelled", "balance": "1.00"}),
    )
    .await;
    let cancelled = api
        .member()
        .cancel_ticket(&"key-3".into(), "k1")
        .await
        .unwrap();
    assert_eq!(cancelled.status, TicketStatus::Cancelled);
    let sent = api
        .bearer("player-token", "POST /v1/tickets/k1/cancel", Value::Null)
        .await;
    assert_eq!(sent.headers["idempotency-key"], "key-3");
}

#[tokio::test]
async fn me() {
    let api = api(
        200,
        json!({"id": "a1", "username": "u1", "role": "member", "display_name": null,
                              "balance": "1.00", "walletMode": "partner"}),
    )
    .await;
    assert_eq!(
        api.member().me().await.unwrap().wallet_mode,
        WalletMode::Partner
    );
    api.bearer("player-token", "GET /v1/me", Value::Null).await;
}

// ---- admin ----

#[tokio::test]
async fn admin_endpoints() {
    macro_rules! check {
        ($line:literal, $body:expr, |$admin:ident| $call:expr) => {{
            let api = api(200, json!({"items": []})).await;
            let $admin = api.admin();
            assert_eq!($call.await.unwrap(), json!({"items": []}));
            let (method, path) = $line.split_once(' ').unwrap();
            let line = format!("{method} /v1/admin/backoffice/huay{path}");
            api.bearer("admin-token", &line, $body.clone()).await;
        }};
    }
    let body = json!({"a": 1});
    let none = Value::Null;

    check!("GET /default-rate", none, |a| a.default_rate(&[]));
    check!("POST /default-rate", body, |a| a.save_default_rate(&body));
    check!("GET /step-rate?level=1", none, |a| a
        .step_rate(&[("level", "1")]));
    check!("POST /step-rate", body, |a| a.save_step_rate(&body));
    check!("GET /set-rate", none, |a| a.set_rate(&[]));
    check!("POST /set-rate", body, |a| a.save_set_rate(&body));
    check!("GET /game-list", none, |a| a.game_list(&[]));
    check!("GET /set-number/7", none, |a| a.limited_numbers("7", &[]));
    check!("POST /set-number/7", body, |a| a
        .save_limited_numbers("7", &body));
    check!("GET /smlot-pull", none, |a| a.smlot_pull(&[]));
    check!("PUT /smlot-pull", body, |a| a.save_smlot_pull(&body));
    check!("GET /check-number/7?view=all", none, |a| a
        .check_number("7", Some("all")));
    check!("GET /check-number/7", none, |a| a.check_number("7", None));
    check!("GET /announce", none, |a| a.announcements(&[]));
    check!("POST /announce", body, |a| a.create_announcement(&body));
    check!("GET /announce/7", none, |a| a.announcement("7"));
    check!("PUT /announce/7", body, |a| a
        .update_announcement("7", &body));
    check!("DELETE /announce/7", none, |a| a.delete_announcement("7"));
    check!("GET /game-rules", none, |a| a.game_rules(&[]));
    check!("POST /game-rules", body, |a| a.create_game_rule(&body));
    check!("PUT /game-rules", body, |a| a.update_game_rule(&body));
    check!("DELETE /game-rules?id=7", none, |a| a
        .delete_game_rule(&[("id", "7")], None));
    check!("DELETE /game-rules", body, |a| a
        .delete_game_rule(&[], Some(&body)));
    check!("GET /games", none, |a| a.games(&[]));
    check!("PUT /games", body, |a| a.save_games(&body));
    check!("GET /game-types", none, |a| a.game_types(&[]));
    check!("PUT /game-types", body, |a| a.save_game_types(&body));
}

#[tokio::test]
async fn exports_come_as_they_are() {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(200).set_body_raw("เลข,ยอด\n", "text/csv"))
        .mount(&server)
        .await;
    let client = HuayClient::new(server.uri(), "t1").unwrap();
    let file = client
        .admin("x")
        .export_check_number(&json!({}))
        .await
        .unwrap();
    assert_eq!(file.content_type.as_deref(), Some("text/csv"));
    assert_eq!(file.body, "เลข,ยอด\n".as_bytes());
    assert!(matches!(file.json::<Value>(), Err(Error::Decode { .. })));
}

// ---- failures ----

#[tokio::test]
async fn api_errors_carry_their_code() {
    let rejected = api(409, json!({"error": "PRICE_CHANGED"})).await;
    let error = rejected.member().me().await.unwrap_err();
    assert_eq!(error.code(), Some(&ErrorCode::PriceChanged));
    assert!(!error.outcome_unknown());

    let broken = api(502, json!({})).await;
    assert!(broken.member().me().await.unwrap_err().outcome_unknown());
}

#[tokio::test]
async fn unreadable_answers_keep_the_body_but_do_not_print_it() {
    let api = api(200, json!({"accessToken": "jwt-a"})).await;
    let error = api.client.exchange_session("t").await.unwrap_err();
    assert!(error.outcome_unknown());
    assert!(!format!("{error:?} {error}").contains("jwt-a"));
    let Error::Decode { body, .. } = error else {
        panic!("{error:?}")
    };
    assert!(body.expose().contains("jwt-a"));
}

#[tokio::test]
async fn timeouts_are_unknown_outcomes_and_hide_the_token() {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(5)))
        .mount(&server)
        .await;
    let client = HuayClient::builder(server.uri(), "t1")
        .timeout(Duration::from_millis(50))
        .build()
        .unwrap();
    let error = client.session("launch-token").await.unwrap_err();
    assert!(matches!(error, Error::Http(_)) && error.outcome_unknown());
    assert!(!format!("{error:?} {error}").contains("launch-token"));
}

#[tokio::test]
async fn refused_connections_are_known_outcomes() {
    // Port 9 (discard) is closed on ordinary machines.
    let client = HuayClient::new("http://127.0.0.1:9", "t1").unwrap();
    let error = client.member("x").me().await.unwrap_err();
    assert!(matches!(error, Error::Http(_)) && !error.outcome_unknown());
}

#[tokio::test]
async fn redirects_are_not_followed() {
    let elsewhere = api(200, json!({})).await;
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(307).insert_header("location", elsewhere.server.uri()))
        .mount(&server)
        .await;
    let client = HuayClient::new(server.uri(), "t1").unwrap();
    let error = client.partner("p1", SECRET).wallet().await.unwrap_err();
    assert!(matches!(error, Error::Api(e) if e.status == 307));
    assert!(
        elsewhere
            .server
            .received_requests()
            .await
            .unwrap()
            .is_empty()
    );
}
