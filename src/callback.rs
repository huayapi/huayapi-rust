//! The five wallet callbacks a partner with a seamless wallet has to answer.
//!
//! Implement [`WalletHandler`] and give it to a [`CallbackService`], which checks signature,
//! clock and nonce before your code runs. Pass it requests from any web framework with
//! [`CallbackService::handle`], or use `router` (feature `axum`).
//!
//! Your handler must be idempotent: the same `transactionId` gets the same answer and never
//! moves money twice. Store the id under a unique key in the same database transaction as
//! the balance change. `AGENTS.md` in the repository shows how, in SQL.
//!
//! Answer within the `timeoutMs` of the wallet settings; later answers are lost.

use std::{
    collections::HashMap,
    fmt,
    future::Future,
    sync::{Mutex, PoisonError},
    time::Duration,
};

use reqwest::header::HeaderMap;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::{
    signature::{MAX_CLOCK_SKEW, unix_now, verify},
    types::{Amount, Operation, Secret},
};

/// Any error a handler or nonce store runs into.
pub type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// Body of `/balance`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BalanceRequest {
    /// The player's id on your side.
    pub external_user_id: String,
    /// Currency code.
    pub currency: String,
}

/// Body of `/debit`, `/credit`, `/refund` and `/transactions/status`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransactionRequest {
    /// Idempotency key.
    pub transaction_id: String,
    /// The player's id on your side.
    pub external_user_id: String,
    /// Currency code.
    pub currency: String,
    /// Always positive; the operation tells the direction.
    pub amount: Amount,
    /// `bet:<ticketId>`, `settle:<ticketId>…` or `refund:<ticketId>`.
    pub reference: String,
    /// What to do with the amount.
    pub operation: Operation,
}

impl TransactionRequest {
    /// The ticket id inside [`Self::reference`].
    pub fn ticket_id(&self) -> Option<&str> {
        let (prefix, rest) = self.reference.split_once(':')?;
        if !matches!(prefix, "bet" | "settle" | "refund") {
            return None;
        }
        // Ticket ids are UUIDs; settle references go on after it.
        let id = rest.get(..36)?;
        uuid::Uuid::try_parse(id).ok().map(|_| id)
    }
}

/// Answer to a debit, credit or refund that was carried out, now or by an earlier call with
/// the same `transactionId`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransactionReply {
    /// The player's balance afterwards.
    pub balance: Amount,
    /// Your own reference for it, which Huay shows as `providerReference`; optional.
    pub transaction_id: Option<String>,
}

impl From<Amount> for TransactionReply {
    fn from(balance: Amount) -> Self {
        Self {
            balance,
            transaction_id: None,
        }
    }
}

/// What became of a transaction on your side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TransactionStatus {
    /// Carried out.
    Succeeded,
    /// Rejected, or never received. After this answer to a debit, Huay drops the bet: refuse
    /// that `transactionId` from then on, as the original request may still be on its way.
    /// Do not refuse later credits and refunds, which the player is owed.
    Failed,
    /// Cannot tell yet; Huay may ask again.
    Unknown,
}

/// Answer to `/transactions/status`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusReply {
    /// What became of it.
    pub status: TransactionStatus,
    /// The player's balance; optional.
    pub balance: Option<Amount>,
    /// Your own reference for it, which Huay shows as `providerReference`; optional.
    pub transaction_id: Option<String>,
}

impl From<TransactionStatus> for StatusReply {
    fn from(status: TransactionStatus) -> Self {
        Self {
            status,
            balance: None,
            transaction_id: None,
        }
    }
}

/// Why a handler did not carry out a request.
#[derive(Debug)]
pub enum WalletError {
    /// The balance does not cover the debit. Answers `INSUFFICIENT_FUNDS`.
    InsufficientFunds,
    /// A definite no, with an error code of your own. Nothing was changed.
    Rejected(String),
    /// Something broke and the outcome is not certain.
    ///
    /// Huay takes any quick answer to a debit, credit or refund for a yes or a no; only a
    /// timeout makes it ask `/transactions/status` what happened. So those are held back
    /// until Huay gives up (see [`CallbackService::hold_unknown_for`]), and end in an
    /// HTTP 500. `/transactions/status` answers `unknown`, `/balance` an HTTP 500 at once.
    Internal(BoxError),
}

impl<E: std::error::Error + Send + Sync + 'static> From<E> for WalletError {
    fn from(e: E) -> Self {
        Self::Internal(Box::new(e))
    }
}

/// Your wallet. Write the methods as `async fn`.
pub trait WalletHandler: Send + Sync + 'static {
    /// The player's current balance.
    fn balance(
        &self,
        request: BalanceRequest,
    ) -> impl Future<Output = Result<Amount, WalletError>> + Send;

    /// Takes the stake of a bet.
    fn debit(
        &self,
        request: TransactionRequest,
    ) -> impl Future<Output = Result<TransactionReply, WalletError>> + Send;

    /// Pays winnings.
    fn credit(
        &self,
        request: TransactionRequest,
    ) -> impl Future<Output = Result<TransactionReply, WalletError>> + Send;

    /// Returns the stake of a cancelled or voided bet.
    fn refund(
        &self,
        request: TransactionRequest,
    ) -> impl Future<Output = Result<TransactionReply, WalletError>> + Send;

    /// Tells what became of a transaction, without changing anything.
    fn transaction_status(
        &self,
        request: TransactionRequest,
    ) -> impl Future<Output = Result<StatusReply, WalletError>> + Send;
}

/// Remembers nonces so that a captured request cannot be sent again.
pub trait NonceStore: Send + Sync + 'static {
    /// Records a nonce until `expires_at` (Unix seconds). Returns false when it is already
    /// there. Checking and recording must be one atomic step, like Redis `SET NX EXAT`.
    fn insert(
        &self,
        nonce: &str,
        expires_at: i64,
    ) -> impl Future<Output = Result<bool, BoxError>> + Send;
}

/// Keeps nonces in memory. Enough for one process; with several, share a store such as Redis.
#[derive(Default)]
pub struct MemoryNonceStore(Mutex<Nonces>);

#[derive(Default)]
struct Nonces {
    expiries: HashMap<String, i64>,
    next_cleanup: i64,
}

impl MemoryNonceStore {
    fn insert_at(&self, nonce: &str, expires_at: i64, now: i64) -> bool {
        let mut nonces = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if now >= nonces.next_cleanup {
            nonces.expiries.retain(|_, expiry| *expiry >= now);
            nonces.next_cleanup = now + 60;
        }
        if nonces.expiries.contains_key(nonce) {
            return false;
        }
        nonces.expiries.insert(nonce.to_owned(), expires_at);
        true
    }
}

impl NonceStore for MemoryNonceStore {
    async fn insert(&self, nonce: &str, expires_at: i64) -> Result<bool, BoxError> {
        Ok(self.insert_at(nonce, expires_at, unix_now()))
    }
}

/// Which callback a request is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Callback {
    /// `/balance`
    Balance,
    /// `/debit`
    Debit,
    /// `/credit`
    Credit,
    /// `/refund`
    Refund,
    /// `/transactions/status`
    TransactionStatus,
}

impl Callback {
    /// All callbacks.
    pub const ALL: [Self; 5] = [
        Self::Balance,
        Self::Debit,
        Self::Credit,
        Self::Refund,
        Self::TransactionStatus,
    ];

    /// Path below the callback URL.
    pub fn path(self) -> &'static str {
        match self {
            Self::Balance => "/balance",
            Self::Debit => "/debit",
            Self::Credit => "/credit",
            Self::Refund => "/refund",
            Self::TransactionStatus => "/transactions/status",
        }
    }

    /// The callback at a path below the callback URL.
    pub fn from_path(path: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.path() == path)
    }
}

/// What to answer to Huay, with content type `application/json`.
#[derive(Debug, Clone, PartialEq)]
pub struct CallbackResponse {
    /// HTTP status.
    pub status: u16,
    /// JSON body.
    pub body: Value,
}

impl CallbackResponse {
    fn error(status: u16, code: &str) -> Self {
        Self {
            status,
            body: json!({ "ok": false, "error": code }),
        }
    }
}

type ErrorHook = Box<dyn Fn(Callback, &(dyn std::error::Error + 'static)) + Send + Sync>;

/// Verifies callbacks and passes them to a [`WalletHandler`]. One service serves one partner
/// secret.
pub struct CallbackService<H, N = MemoryNonceStore> {
    handler: H,
    secret: Secret,
    nonces: N,
    on_error: Option<ErrorHook>,
    hold_unknown_for: Duration,
}

impl<H, N> fmt::Debug for CallbackService<H, N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CallbackService").finish_non_exhaustive()
    }
}

impl<H: WalletHandler> CallbackService<H> {
    /// A service that remembers nonces in memory.
    pub fn new(secret: impl Into<Secret>, handler: H) -> Self {
        Self::with_nonce_store(secret, handler, MemoryNonceStore::default())
    }
}

impl<H: WalletHandler, N: NonceStore> CallbackService<H, N> {
    /// A service with a nonce store of your own.
    pub fn with_nonce_store(secret: impl Into<Secret>, handler: H, nonces: N) -> Self {
        Self {
            handler,
            secret: secret.into(),
            nonces,
            on_error: None,
            hold_unknown_for: Duration::from_secs(11),
        }
    }

    /// How long to hold back the answer to a debit, credit or refund that ended in
    /// [`WalletError::Internal`]. It must be longer than the `timeoutMs` of the wallet
    /// settings. The default of 11 seconds is longer than the largest one, 10 seconds.
    pub fn hold_unknown_for(mut self, duration: Duration) -> Self {
        self.hold_unknown_for = duration;
        self
    }

    /// Called with everything that is answered with a 4xx or 5xx, for logging: the answer
    /// itself does not carry the details.
    pub fn on_error(
        mut self,
        hook: impl Fn(Callback, &(dyn std::error::Error + 'static)) + Send + Sync + 'static,
    ) -> Self {
        self.on_error = Some(Box::new(hook));
        self
    }

    /// Answers one callback request. `body` must be the bytes as received.
    pub async fn handle(
        &self,
        callback: Callback,
        headers: &HeaderMap,
        body: &[u8],
    ) -> CallbackResponse {
        let verified = match verify(&self.secret, headers, body, unix_now()) {
            Ok(verified) => verified,
            Err(e) => {
                self.report(callback, &e);
                return CallbackResponse::error(401, "INVALID_SIGNATURE");
            }
        };
        let expires_at = verified.timestamp + MAX_CLOCK_SKEW;
        match self.nonces.insert(&verified.nonce, expires_at).await {
            Ok(true) => {}
            Ok(false) => {
                self.report(callback, &Refused("nonce was used before"));
                return CallbackResponse::error(401, "REPLAY");
            }
            Err(e) => return self.internal(callback, &*e).await,
        }

        let result = match callback {
            Callback::Balance => match self.parse::<BalanceRequest>(callback, verified.body) {
                Ok(request) => self
                    .handler
                    .balance(request)
                    .await
                    .map(|balance| json!({ "ok": true, "balance": balance })),
                Err(response) => return response,
            },
            _ => match self.parse_transaction(callback, verified.body) {
                Ok(request) => self.transaction(callback, request).await,
                Err(response) => return response,
            },
        };
        match result {
            Ok(body) => CallbackResponse { status: 200, body },
            Err(WalletError::InsufficientFunds) => {
                CallbackResponse::error(200, "INSUFFICIENT_FUNDS")
            }
            Err(WalletError::Rejected(code)) => CallbackResponse::error(200, &code),
            Err(WalletError::Internal(e)) => self.internal(callback, &*e).await,
        }
    }

    async fn transaction(
        &self,
        callback: Callback,
        request: TransactionRequest,
    ) -> Result<Value, WalletError> {
        let reply = match callback {
            Callback::Debit => self.handler.debit(request).await?,
            Callback::Credit => self.handler.credit(request).await?,
            Callback::Refund => self.handler.refund(request).await?,
            Callback::Balance | Callback::TransactionStatus => {
                let reply = self.handler.transaction_status(request).await?;
                let mut body = json!({ "ok": true, "status": reply.status });
                if let Some(balance) = reply.balance {
                    body["balance"] = json!(balance);
                }
                if let Some(id) = reply.transaction_id {
                    body["transactionId"] = json!(id);
                }
                return Ok(body);
            }
        };
        let mut body = json!({ "ok": true, "balance": reply.balance });
        if let Some(id) = reply.transaction_id {
            body["transactionId"] = json!(id);
        }
        Ok(body)
    }

    fn parse<T: DeserializeOwned>(
        &self,
        callback: Callback,
        body: Value,
    ) -> Result<T, CallbackResponse> {
        serde_json::from_value(body).map_err(|e| {
            self.report(callback, &e);
            CallbackResponse::error(400, "INVALID_REQUEST")
        })
    }

    fn parse_transaction(
        &self,
        callback: Callback,
        body: Value,
    ) -> Result<TransactionRequest, CallbackResponse> {
        let request: TransactionRequest = self.parse(callback, body)?;
        let expected = match callback {
            Callback::Debit => Some(Operation::Debit),
            Callback::Credit => Some(Operation::Credit),
            Callback::Refund => Some(Operation::Refund),
            Callback::Balance | Callback::TransactionStatus => None,
        };
        let problem = if !request.amount.is_positive() {
            "amount is not positive"
        } else if expected.is_some_and(|o| o != request.operation) {
            "operation does not match the path"
        } else {
            return Ok(request);
        };
        self.report(callback, &Refused(problem));
        Err(CallbackResponse::error(400, "INVALID_REQUEST"))
    }

    async fn internal(
        &self,
        callback: Callback,
        e: &(dyn std::error::Error + Send + Sync + 'static),
    ) -> CallbackResponse {
        self.report(callback, e);
        match callback {
            Callback::TransactionStatus => {
                return CallbackResponse {
                    status: 200,
                    body: json!({ "ok": true, "status": TransactionStatus::Unknown }),
                };
            }
            Callback::Balance => {}
            Callback::Debit | Callback::Credit | Callback::Refund => {
                tokio::time::sleep(self.hold_unknown_for).await;
            }
        }
        // No "ok": false, which would mean that nothing was changed.
        CallbackResponse {
            status: 500,
            body: json!({ "error": "INTERNAL_ERROR" }),
        }
    }

    fn report(&self, callback: Callback, e: &(dyn std::error::Error + 'static)) {
        if let Some(hook) = &self.on_error {
            hook(callback, e);
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct Refused(&'static str);

/// Routes the five callbacks to a service. Nest it under the path of your callback URL.
#[cfg(feature = "axum")]
pub fn router<H: WalletHandler, N: NonceStore>(service: CallbackService<H, N>) -> axum::Router {
    use axum::{
        body::Bytes,
        http::{HeaderMap, StatusCode, header},
        routing::post,
    };

    let service = std::sync::Arc::new(service);
    Callback::ALL
        .into_iter()
        .fold(axum::Router::new(), |router, callback| {
            let service = service.clone();
            let handler = move |headers: HeaderMap, body: Bytes| async move {
                let response = service.handle(callback, &headers, &body).await;
                (
                    StatusCode::from_u16(response.status)
                        .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
                    [(header::CONTENT_TYPE, "application/json")],
                    response.body.to_string(),
                )
            };
            router.route(callback.path(), post(handler))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nonces_are_refused_until_they_expire() {
        let store = MemoryNonceStore::default();
        assert!(store.insert_at("a", 400, 100));
        assert!(!store.insert_at("a", 400, 100));
        assert!(!store.insert_at("a", 700, 400));
        assert!(store.insert_at("a", 900, 500));
        assert_eq!(store.0.lock().unwrap().expiries.len(), 1);
    }

    #[test]
    fn ticket_ids_come_out_of_references() {
        const ID: &str = "0192f0c1-7a3b-7c4d-8e5f-0123456789ab";
        let ticket = |reference: String| {
            let request = TransactionRequest {
                transaction_id: "t".into(),
                external_user_id: "u".into(),
                currency: "THB".into(),
                amount: Amount::from_minor(1),
                reference,
                operation: Operation::Credit,
            };
            request.ticket_id().map(str::to_owned)
        };
        for reference in [
            format!("bet:{ID}"),
            format!("refund:{ID}"),
            format!("settle:{ID}:1"),
        ] {
            assert_eq!(ticket(reference).as_deref(), Some(ID));
        }
        for reference in [format!("other:{ID}"), "bet:short".into(), ID.into()] {
            assert_eq!(ticket(reference), None);
        }
    }
}
