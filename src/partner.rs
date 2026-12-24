//! Signed calls from a partner's server: players, wallet settings, credit and records.

use chrono::NaiveDate;
use reqwest::Method;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize, Serializer, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::{
    client::{HuayClient, Query},
    error::{Error, Result},
    types::{
        Amount, BetCode, LotteryResult, MarketKind, Operation, Page, Secret, TicketStatus,
        WalletTransactionState, opt_text,
    },
};

/// Calls signed with a partner's secret. Made by [`HuayClient::partner`].
#[derive(Debug, Clone)]
pub struct Partner {
    client: HuayClient,
    id: String,
    secret: Secret,
}

/// A player to launch or create.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchRequest {
    /// The player's id on your side, 1–128 characters.
    pub external_user_id: String,
    /// Name to show, up to 160 characters; may be empty.
    pub display_name: String,
    /// Must equal the currency of the wallet settings.
    pub currency: String,
}

impl LaunchRequest {
    /// All three fields are required by the API.
    pub fn new(
        external_user_id: impl Into<String>,
        display_name: impl Into<String>,
        currency: impl Into<String>,
    ) -> Self {
        Self {
            external_user_id: external_user_id.into(),
            display_name: display_name.into(),
            currency: currency.into(),
        }
    }
}

/// Where to send a player who logs in.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Launch {
    /// Redirect the player here; works once.
    pub login_url: String,
    /// Seconds until the URL expires.
    pub expires_in: u64,
    /// The player's account at Huay.
    pub account_id: String,
}

/// A player of this partner.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartnerMember {
    /// Account at Huay.
    pub account_id: String,
    /// The player's id on your side.
    pub external_user_id: String,
    /// Username at Huay.
    pub username: Option<String>,
    /// Name to show.
    pub display_name: Option<String>,
    /// False when suspended.
    pub active: bool,
    /// Creation time as the API sent it.
    #[serde(default, deserialize_with = "opt_text")]
    pub created_at: Option<String>,
}

/// Filter of [`Partner::members`].
#[derive(Debug, Clone, Default)]
pub struct MembersQuery {
    /// `next` of the previous page.
    pub after: Option<String>,
    /// Page size, 1–100.
    pub limit: Option<u32>,
    /// Only active (`true`) or suspended (`false`) members.
    pub active: Option<bool>,
    /// Search text.
    pub q: Option<String>,
}

/// Outcome of [`Partner::create_member`].
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatedMember {
    /// Account at Huay.
    pub account_id: String,
    /// The player's id on your side.
    pub external_user_id: String,
    /// False when the member already existed.
    pub created: bool,
}

/// Outcome of [`Partner::set_member_active`].
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberStatus {
    /// The new state.
    pub active: bool,
    /// How many sessions ended.
    pub sessions_revoked: Option<u64>,
}

/// Wallet settings; the secret is never included.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WalletSettings {
    /// Base URL of the wallet callbacks.
    pub callback_url: Option<String>,
    /// Currency code.
    pub currency: Option<String>,
    /// How long Huay waits for a callback.
    pub timeout_ms: Option<u64>,
    /// Whether the wallet is on.
    pub active: bool,
    /// Your own player UI, which `loginUrl` points to.
    pub player_base_url: Option<String>,
    /// Origins allowed by CORS.
    pub allowed_origins: Option<Vec<String>>,
    /// Whether a secret has been set.
    pub secret_configured: Option<bool>,
}

/// Outcome of [`Partner::update_wallet`].
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WalletUpdated {
    /// True when saved.
    pub updated: bool,
    /// Whether the wallet is on. Without a callback URL it is always off.
    pub active: bool,
    /// Whether a callback URL is still missing.
    pub callback_pending: Option<bool>,
    /// Your own player UI, which `loginUrl` points to.
    pub player_base_url: Option<String>,
    /// Origins allowed by CORS.
    pub allowed_origins: Option<Vec<String>>,
    /// Whether a secret has been set.
    pub secret_configured: Option<bool>,
}

/// Changes to the wallet settings; `None` fields are left out of the request.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WalletUpdate {
    /// Base URL of the wallet callbacks, HTTPS. An empty one turns the wallet off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub callback_url: Option<String>,
    /// New secret of 32–128 characters; `None` keeps the current one. This [`Partner`] keeps signing with the old
    /// secret, so make a new one after changing it.
    #[serde(
        skip_serializing_if = "Option::is_none",
        serialize_with = "expose_secret"
    )]
    pub secret: Option<Secret>,
    /// Currency code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    /// How long Huay waits for a callback, 250–10000.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    /// Turns the wallet on or off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active: Option<bool>,
    /// Your own player UI, which `loginUrl` points to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub player_base_url: Option<String>,
    /// Origins allowed by CORS, up to 20.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_origins: Option<Vec<String>>,
}

fn expose_secret<S: Serializer>(secret: &Option<Secret>, s: S) -> Result<S::Ok, S::Error> {
    secret.as_ref().map(Secret::expose).serialize(s)
}

/// Filter of [`Partner::wallet_transactions`].
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WalletTransactionsQuery {
    /// Only this state; `Failed`, `Unknown` and `Pending` find the stuck ones.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<WalletTransactionState>,
    /// First business day (Bangkok); the range may span 31 days.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<NaiveDate>,
    /// Last business day (Bangkok).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<NaiveDate>,
    /// Only this player.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_user_id: Option<String>,
    /// `next` of the previous page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// Page size, 1–100; 50 by default. Always sent, because Huay may check the signature
    /// against the body with its defaults filled in.
    #[serde(serialize_with = "or_default_limit")]
    pub limit: Option<u32>,
}

fn or_default_limit<S: Serializer>(limit: &Option<u32>, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_u32(limit.unwrap_or(50))
}

/// A wallet transaction and how its callback went.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WalletTransaction {
    /// The id sent to the callback.
    pub transaction_id: String,
    /// The player's id on your side.
    pub external_user_id: Option<String>,
    /// The ticket it belongs to.
    pub ticket_id: Option<String>,
    /// Debit, credit or refund.
    pub operation: Operation,
    /// Amount, always positive.
    pub amount: Amount,
    /// How far it got.
    pub state: WalletTransactionState,
    /// `bet:…`, `settle:…` or `refund:…`.
    pub reference: Option<String>,
    /// Your own transaction id.
    pub provider_reference: Option<String>,
    /// How often the callback was tried.
    pub attempts: Option<u64>,
    /// Last error.
    #[serde(default, deserialize_with = "opt_text")]
    pub error: Option<String>,
    /// Creation time as the API sent it.
    #[serde(default, deserialize_with = "opt_text")]
    pub created_at: Option<String>,
    /// Time of the last change as the API sent it.
    #[serde(default, deserialize_with = "opt_text")]
    pub updated_at: Option<String>,
}

/// Outcome of [`Partner::recheck_transaction`].
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recheck {
    /// The transaction.
    pub transaction_id: String,
    /// State after the recheck.
    pub state: WalletTransactionState,
    /// The player's balance, when the callback told it.
    pub balance: Option<Amount>,
}

/// Adding or taking credit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CreditDirection {
    /// แอดเครดิต
    Deposit,
    /// ลดเครดิต
    Withdraw,
}

/// The account whose credit changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CreditTarget {
    /// By account id at Huay.
    AccountId(String),
    /// By username at Huay.
    Username(String),
}

/// A credit change. Only for credit-line accounts, not seamless ones.
#[derive(Debug, Clone, Serialize)]
pub struct CreditRequest {
    /// Whose credit.
    #[serde(flatten)]
    pub target: CreditTarget,
    /// Must be greater than zero.
    pub amount: Amount,
    /// Add or take.
    pub direction: CreditDirection,
    /// Your own reference; may be empty.
    pub reference: String,
}

impl CreditRequest {
    /// Adds credit.
    pub fn deposit(target: CreditTarget, amount: Amount, reference: impl Into<String>) -> Self {
        Self {
            target,
            amount,
            direction: CreditDirection::Deposit,
            reference: reference.into(),
        }
    }

    /// Takes credit back.
    pub fn withdraw(target: CreditTarget, amount: Amount, reference: impl Into<String>) -> Self {
        Self {
            direction: CreditDirection::Withdraw,
            ..Self::deposit(target, amount, reference)
        }
    }
}

/// Outcome of [`Partner::credit`].
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreditResult {
    /// Balance of the partner's own account.
    pub balance: Amount,
    /// Balance of the target account.
    pub child_balance: Amount,
    /// The target account.
    pub account_id: String,
    /// The target's username.
    pub username: Option<String>,
    /// What was done.
    pub direction: CreditDirection,
    /// How much.
    pub amount: Amount,
}

/// Filter of [`Partner::records`]: one player's bets within a date range.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordsQuery {
    /// The player's id on your side.
    pub external_user_id: String,
    /// First betting day; the range may span 31 days.
    pub from: NaiveDate,
    /// Last betting day.
    pub to: NaiveDate,
    /// Only this status.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<TicketStatus>,
    /// `next` of the previous page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    /// Page size, 1–100; 50 by default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

impl RecordsQuery {
    /// All bets of a player between two days.
    pub fn new(external_user_id: impl Into<String>, from: NaiveDate, to: NaiveDate) -> Self {
        Self {
            external_user_id: external_user_id.into(),
            from,
            to,
            status: None,
            cursor: None,
            limit: None,
        }
    }
}

/// A ticket with its round, lines and wallet transactions. Huay keeps the details for about
/// 15 days after the draw date.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    /// The ticket.
    pub ticket_id: String,
    /// The player's id on your side.
    pub external_user_id: String,
    /// Ticket status.
    pub status: TicketStatus,
    /// Ordinary lottery or set.
    pub kind: Option<MarketKind>,
    /// Market id.
    pub market_id: Option<String>,
    /// Market name.
    pub market_title: Option<String>,
    /// Round id.
    pub round_id: Option<String>,
    /// Business date of the round.
    #[serde(default, deserialize_with = "opt_text")]
    pub session_date: Option<String>,
    /// Number of the round within its day.
    #[serde(default, deserialize_with = "opt_text")]
    pub round_no: Option<String>,
    /// When betting closes, as the API sent it.
    #[serde(default, deserialize_with = "opt_text")]
    pub closes_at: Option<String>,
    /// Round status.
    pub round_status: Option<String>,
    /// Winning numbers once settled.
    pub result: Option<LotteryResult>,
    /// Total bet.
    pub stake: Amount,
    /// Total taken from the balance.
    pub debit: Amount,
    /// Total winnings.
    pub payout: Option<Amount>,
    /// The player's note.
    pub remark: Option<String>,
    /// Betting time as the API sent it.
    #[serde(default, deserialize_with = "opt_text")]
    pub created_at: Option<String>,
    /// Settlement time as the API sent it.
    #[serde(default, deserialize_with = "opt_text")]
    pub settled_at: Option<String>,
    /// The bets.
    #[serde(default)]
    pub lines: Vec<RecordLine>,
    /// Wallet transactions of the ticket.
    #[serde(default)]
    pub transactions: Vec<RecordTransaction>,
}

/// One bet of a [`Record`].
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordLine {
    /// Position on the ticket.
    pub line_no: u32,
    /// Bet type.
    pub code: BetCode,
    /// Name of the bet type.
    pub code_title: Option<String>,
    /// The number bet on.
    pub number: String,
    /// Amount bet.
    pub stake: Amount,
    /// Amount taken from the balance.
    pub debit: Amount,
    /// Payout rate.
    pub rate: Option<Decimal>,
    /// Number of units, for sets.
    pub units: Option<u64>,
    /// `None` until the result is out.
    pub won: Option<bool>,
    /// Winnings.
    pub payout: Option<Amount>,
}

/// One wallet transaction of a [`Record`].
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordTransaction {
    /// The id sent to the callback. The reference's own sample leaves it out.
    pub transaction_id: Option<String>,
    /// Debit, credit or refund.
    pub operation: Operation,
    /// Amount, always positive.
    pub amount: Amount,
    /// How far it got.
    pub state: WalletTransactionState,
    /// `bet:…`, `settle:…` or `refund:…`.
    pub reference: Option<String>,
    /// Your own transaction id.
    pub provider_reference: Option<String>,
    /// Creation time as the API sent it.
    #[serde(default, deserialize_with = "opt_text")]
    pub created_at: Option<String>,
}

#[derive(Deserialize)]
struct RecordEnvelope {
    record: Record,
}

impl Partner {
    pub(crate) fn new(client: HuayClient, id: String, secret: Secret) -> Self {
        Self { client, id, secret }
    }

    /// The partner id.
    pub fn id(&self) -> &str {
        &self.id
    }

    async fn call<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &[&str],
        query: Query,
        body: Option<Value>,
    ) -> Result<T> {
        let mut segments = vec!["v1", "partners", &self.id];
        segments.extend(path);
        let url = self.client.url(&segments, query)?;
        self.client.signed(&self.secret, method, url, body).await
    }

    async fn post<T: DeserializeOwned>(&self, path: &[&str], body: &impl Serialize) -> Result<T> {
        self.call(Method::POST, path, Query::new(), Some(to_value(body)?))
            .await
    }

    /// `POST /launch`: registers the player if needed and returns a login URL.
    pub async fn launch(&self, player: &LaunchRequest) -> Result<Launch> {
        self.post(&["launch"], player).await
    }

    /// `GET /members`: one page of players.
    pub async fn members(&self, query: &MembersQuery) -> Result<Page<PartnerMember>> {
        let status = query.active.map(|a| if a { "active" } else { "inactive" });
        let params = Query::new()
            .maybe("after", query.after.as_ref())
            .maybe("limit", query.limit)
            .maybe("status", status)
            .maybe("q", query.q.as_ref());
        self.call(Method::GET, &["members"], params, None).await
    }

    /// `GET /members/{externalUserId}`
    pub async fn member(&self, external_user_id: &str) -> Result<PartnerMember> {
        self.call(
            Method::GET,
            &["members", external_user_id],
            Query::new(),
            None,
        )
        .await
    }

    /// `POST /members`: creates a player without logging them in.
    pub async fn create_member(&self, player: &LaunchRequest) -> Result<CreatedMember> {
        self.post(&["members"], player).await
    }

    /// `PUT /members/{externalUserId}`: changes the display name.
    pub async fn update_member(&self, external_user_id: &str, display_name: &str) -> Result<()> {
        let body = json!({ "displayName": display_name });
        let path = ["members", external_user_id];
        self.call::<Value>(Method::PUT, &path, Query::new(), Some(body))
            .await?;
        Ok(())
    }

    /// `POST /members/{externalUserId}/password`: 12–128 characters. Ends the player's
    /// sessions.
    pub async fn set_member_password(&self, external_user_id: &str, password: &str) -> Result<()> {
        let body = json!({ "password": password });
        self.post::<Value>(&["members", external_user_id, "password"], &body)
            .await?;
        Ok(())
    }

    /// `POST /members/{externalUserId}/status`: suspends or reopens a player. Either way the
    /// player has to be launched again.
    pub async fn set_member_active(
        &self,
        external_user_id: &str,
        active: bool,
    ) -> Result<MemberStatus> {
        let body = json!({ "active": active });
        self.post(&["members", external_user_id, "status"], &body)
            .await
    }

    /// `POST /members/{externalUserId}/sessions/revoke`: ends one session, or all of them
    /// with `None`. Returns how many ended.
    pub async fn revoke_sessions(
        &self,
        external_user_id: &str,
        session_id: Option<&str>,
    ) -> Result<u64> {
        #[derive(Deserialize)]
        struct Revoked {
            revoked: u64,
        }
        let body = match session_id {
            Some(id) => json!({ "sessionId": id }),
            None => json!({}),
        };
        let path = ["members", external_user_id, "sessions", "revoke"];
        Ok(self.post::<Revoked>(&path, &body).await?.revoked)
    }

    /// `GET /wallet`: works even while the wallet is off.
    pub async fn wallet(&self) -> Result<WalletSettings> {
        self.call(Method::GET, &["wallet"], Query::new(), None)
            .await
    }

    /// `PUT /wallet`
    pub async fn update_wallet(&self, update: &WalletUpdate) -> Result<WalletUpdated> {
        let body = Some(to_value(update)?);
        self.call(Method::PUT, &["wallet"], Query::new(), body)
            .await
    }

    /// `POST /wallet-transactions`: one page of wallet transactions.
    pub async fn wallet_transactions(
        &self,
        query: &WalletTransactionsQuery,
    ) -> Result<Page<WalletTransaction>> {
        self.post(&["wallet-transactions"], query).await
    }

    /// `POST /wallet-transactions/{transactionId}/recheck`: asks your `transactions/status`
    /// callback about an unclear transaction. Never moves money twice.
    pub async fn recheck_transaction(&self, transaction_id: &str) -> Result<Recheck> {
        let path = ["wallet-transactions", transaction_id, "recheck"];
        self.post(&path, &json!({})).await
    }

    /// `POST /credit`: moves credit to or from an account.
    ///
    /// There is no idempotency key: when [`Error::outcome_unknown`] is true, check the
    /// balance before trying again.
    pub async fn credit(&self, request: &CreditRequest) -> Result<CreditResult> {
        if !request.amount.is_positive() {
            return Err(Error::Invalid("credit amount must be positive".into()));
        }
        self.post(&["credit"], request).await
    }

    /// `POST /records` with `ticketId`.
    pub async fn record_by_ticket(&self, ticket_id: &str) -> Result<Record> {
        let body = json!({ "ticketId": ticket_id });
        Ok(self
            .post::<RecordEnvelope>(&["records"], &body)
            .await?
            .record)
    }

    /// `POST /records` with the `transactionId` of a callback.
    pub async fn record_by_transaction(&self, transaction_id: &str) -> Result<Record> {
        let body = json!({ "transactionId": transaction_id });
        Ok(self
            .post::<RecordEnvelope>(&["records"], &body)
            .await?
            .record)
    }

    /// `POST /records` for one player and a date range.
    pub async fn records(&self, query: &RecordsQuery) -> Result<Page<Record>> {
        self.post(&["records"], query).await
    }
}

fn to_value(body: &impl Serialize) -> Result<Value> {
    serde_json::to_value(body).map_err(|e| Error::Invalid(e.to_string()))
}
