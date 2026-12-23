//! Logs a player in and prints where to send them.
//!
//! HUAY_API_BASE=… HUAY_TENANT=… HUAY_PARTNER_ID=… HUAY_PARTNER_SECRET=… \
//!     cargo run --example launch -- player_1001

use std::env;

use huayapi::{HuayClient, partner::LaunchRequest};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let player = env::args().nth(1).ok_or("usage: launch <externalUserId>")?;
    let huay = HuayClient::new(env::var("HUAY_API_BASE")?, env::var("HUAY_TENANT")?)?;
    let partner = huay.partner(
        env::var("HUAY_PARTNER_ID")?,
        env::var("HUAY_PARTNER_SECRET")?,
    );

    let currency = partner
        .wallet()
        .await?
        .currency
        .ok_or("wallet has no currency")?;
    let launch = partner
        .launch(&LaunchRequest::new(player, "", currency))
        .await?;
    println!("{} (expires in {} s)", launch.login_url, launch.expires_in);
    Ok(())
}
