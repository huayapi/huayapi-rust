//! A seamless wallet in memory, answering the five callbacks at http://127.0.0.1:8080/huay.
//!
//! HUAY_PARTNER_SECRET=… cargo run --example callback_server --features axum
//!
//! It shows the rules a real wallet has to follow, not how to store money: use a database,
//! with the transaction id under a unique key in the same transaction as the balance.

use std::{
    collections::{HashMap, HashSet},
    env,
    sync::Mutex,
};

use huayapi::{
    Amount, Decimal, Operation,
    callback::{
        BalanceRequest, CallbackService, StatusReply, TransactionReply, TransactionRequest,
        TransactionStatus, WalletError, WalletHandler, router,
    },
};

#[derive(Default)]
struct DemoWallet(Mutex<State>);

#[derive(Default)]
struct State {
    balances: HashMap<String, Decimal>,
    /// Balance after each finished transaction, by transaction id.
    done: HashMap<String, Amount>,
    /// Debits that Huay was told have failed.
    refused: HashSet<String>,
}

impl DemoWallet {
    fn apply(
        &self,
        request: TransactionRequest,
        change: Decimal,
    ) -> Result<TransactionReply, WalletError> {
        let mut state = self.0.lock().unwrap();
        // The same transaction again: same answer, no second move.
        if let Some(balance) = state.done.get(&request.transaction_id) {
            return Ok((*balance).into());
        }
        // Huay was told that this one failed, so it must not happen after all.
        if state.refused.contains(&request.transaction_id) {
            return Err(WalletError::Rejected("TRANSACTION_REFUSED".into()));
        }
        let balance = state
            .balances
            .get_mut(&request.external_user_id)
            .ok_or_else(|| WalletError::Rejected("PLAYER_NOT_FOUND".into()))?;
        let after = *balance + change;
        if after < Decimal::ZERO {
            return Err(WalletError::InsufficientFunds);
        }
        *balance = after;
        let after = Amount::new(after)?;
        state.done.insert(request.transaction_id, after);
        Ok(after.into())
    }
}

impl WalletHandler for DemoWallet {
    async fn balance(&self, request: BalanceRequest) -> Result<Amount, WalletError> {
        let state = self.0.lock().unwrap();
        match state.balances.get(&request.external_user_id) {
            Some(balance) => Ok(Amount::new(*balance)?),
            None => Err(WalletError::Rejected("PLAYER_NOT_FOUND".into())),
        }
    }

    async fn debit(&self, request: TransactionRequest) -> Result<TransactionReply, WalletError> {
        let change = -request.amount.decimal();
        self.apply(request, change)
    }

    async fn credit(&self, request: TransactionRequest) -> Result<TransactionReply, WalletError> {
        let change = request.amount.decimal();
        self.apply(request, change)
    }

    async fn refund(&self, request: TransactionRequest) -> Result<TransactionReply, WalletError> {
        let change = request.amount.decimal();
        self.apply(request, change)
    }

    async fn transaction_status(
        &self,
        request: TransactionRequest,
    ) -> Result<StatusReply, WalletError> {
        let mut state = self.0.lock().unwrap();
        if let Some(balance) = state.done.get(&request.transaction_id) {
            return Ok(StatusReply {
                status: TransactionStatus::Succeeded,
                balance: Some(*balance),
                transaction_id: None,
            });
        }
        // Never carried out. Huay now drops the bet, so a debit that still arrives must not
        // take the money. Winnings and refunds are owed either way and stay possible.
        if request.operation == Operation::Debit {
            state.refused.insert(request.transaction_id);
        }
        Ok(TransactionStatus::Failed.into())
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let wallet = DemoWallet::default();
    wallet
        .0
        .lock()
        .unwrap()
        .balances
        .insert("player_1001".into(), Decimal::from(1500));

    let service = CallbackService::new(env::var("HUAY_PARTNER_SECRET")?, wallet)
        .on_error(|callback, e| eprintln!("{callback:?}: {e}"));
    let app = axum::Router::new().nest("/huay", router(service));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:8080").await?;
    println!("callback URL: http://{}/huay", listener.local_addr()?);
    axum::serve(listener, app).await?;
    Ok(())
}
