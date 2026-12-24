//! Client and callback toolkit for the Huay Partner API.
//!
//! | Part of the API | Entry point | Auth |
//! |---|---|---|
//! | Partner site → Huay (launch, members, wallet, credit, records) | [`HuayClient::partner`] | HMAC |
//! | Launch token exchange, public rounds and results | [`HuayClient`] | none |
//! | Custom player UI (markets, bets, tickets) | [`HuayClient::member`] | Bearer |
//! | Lottery settings | [`HuayClient::admin`] | Bearer |
//! | Huay → partner site (wallet callbacks) | [`callback::CallbackService`] | HMAC |
//!
//! ```no_run
//! use huayapi::{HuayClient, partner::LaunchRequest};
//!
//! # async fn run() -> Result<(), huayapi::Error> {
//! let huay = HuayClient::new("https://api.example.com", "my-tenant")?;
//! let partner = huay.partner("partner-id", "partner-secret");
//! let launch = partner
//!     .launch(&LaunchRequest::new("player_1001", "Somchai", "THB"))
//!     .await?;
//! println!("redirect the player to {}", launch.login_url);
//! # Ok(())
//! # }
//! ```
//!
//! # Retries
//!
//! Nothing is retried automatically, because most of these calls move money. When
//! [`Error::outcome_unknown`] is true the server may have applied the request: repeat
//! bets and cancellations with the *same* idempotency key, and look at the player's
//! balance before repeating [`partner::Partner::credit`], which has no such key.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod admin;
pub mod callback;
mod client;
mod error;
pub mod member;
pub mod partner;
pub mod signature;
mod types;

pub use chrono::NaiveDate;
pub use client::{
    AdminSession, ClientBuilder, HuayClient, Login, PublicRoundsQuery, TwoFactorChallenge,
    business_date,
};
pub use error::{ApiError, Error, ErrorCode, Result};
pub use reqwest;
pub use rust_decimal::Decimal;
pub use serde_json::{Value, json};
pub use types::{
    Amount, BetCode, InvalidAmount, LotteryResult, MarketKind, Operation, Page, Secret,
    TicketStatus, WalletMode, WalletTransactionState,
};

/// Compiles the examples of the README as tests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;

/// Compiles the examples of AGENTS.md as tests.
#[cfg(doctest)]
#[doc = include_str!("../AGENTS.md")]
struct Agents;
