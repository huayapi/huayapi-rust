# huayapi-rust

ไลบรารี Rust สำหรับเชื่อมต่อ Huay Partner API ครอบคลุมทั้งฝั่งเรียกระบบและฝั่งรับ Callback

> **อ่าน [AGENTS.md](AGENTS.md) ก่อนใช้จริง** ไฟล์นั้นรวมกฎเรื่องเงิน การส่งซ้ำ และการตอบ Callback ที่ถ้าทำผิดแล้วเงินหายหรือจ่ายซ้ำได้ เหมาะให้ทั้งคนและ AI coding agent อ่าน

| ส่วนของ API | ใช้ผ่าน | ยืนยันตัวตน |
|---|---|---|
| เว็บเอเย่นต์ → ระบบ: Launch, สมาชิก, Wallet, เครดิต, เช็คโพย, ธุรกรรม | `huay.partner(id, secret)` | HMAC |
| แลก token, ต่ออายุ token, รอบและผลรางวัลสาธารณะ | `huay` (`HuayClient`) | ไม่มี |
| UI ผู้เล่น: Lobby, รอบ/เรท, Quote, ส่งโพย, หวยชุด, โพย, ยอด | `huay.member(access_token)` | Bearer |
| ตั้งค่าหวย (แอดมิน / ผู้ช่วย) | `huay.admin(access_token)` | Bearer |
| ระบบ → เว็บเอเย่นต์: Callback 5 ตัว | `callback::CallbackService` | HMAC |

## ติดตั้ง

```toml
[dependencies]
huayapi = { version = "0.2", features = ["axum"] }
```

| Feature | |
|---|---|
| `rustls` (ค่าเริ่มต้น) | TLS ของ HTTP client |
| `rustls-no-provider` | ใช้เมื่อแอปติดตั้ง crypto provider เอง ใช้คู่กับ `default-features = false` |
| `axum` | `callback::router` สำหรับรับ Callback ด้วย axum |

ต้องใช้ Rust 1.88 ขึ้นไป และรันใน Tokio

## สิ่งที่ต้องเตรียม

จากหน้า API Explorer และหน้าตั้งค่า Wallet ในหลังบ้าน:

| ค่า | ใช้ที่ |
|---|---|
| API Base และ Tenant | `HuayClient::new` |
| Partner ID และ Secret (32–128 ตัว) | `huay.partner(...)` และ `CallbackService::new` |
| Callback URL (HTTPS) และ Timeout | เซิร์ฟเวอร์ของคุณที่รับ Callback |
| Player UI URL และ Allowed Origins | เฉพาะเมื่อทำ UI ผู้เล่นเอง |

เก็บ Secret ใน environment variable หรือ secret manager ห้ามใส่ในโค้ดหรือ frontend

## บัญชีมีสองโหมด

| | Seamless Wallet | สายเครดิต |
|---|---|---|
| เงินผู้เล่นอยู่ที่ | เว็บของคุณ | ระบบ Huay |
| ต้องทำ Callback 5 ตัว | ใช่ | ไม่ต้อง |
| `Partner::credit` | ใช้ไม่ได้ | ใช้แอด/ลดเครดิต |
| `Me::wallet_mode` | `Partner` | `Native` |

## ส่งผู้เล่นเข้าเกม

```rust,no_run
use huayapi::{HuayClient, partner::LaunchRequest};

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let huay = HuayClient::new("https://api.example.com", "tenant")?;
    let partner = huay.partner("partner-id", std::env::var("HUAY_PARTNER_SECRET")?);

    let launch = partner
        .launch(&LaunchRequest::new("player_1001", "สมชาย", "THB"))
        .await?;
    // redirect ผู้เล่นไปที่ launch.login_url ทันที ใช้ได้ครั้งเดียวภายใน 60 วินาที
    Ok(())
}
```

ลายเซ็น, timestamp และ nonce ถูกสร้างให้ทุกคำขอ `externalUserId` เดิมได้บัญชีเดิมเสมอ จึงเรียก `launch` ทุกครั้งที่ผู้เล่นกดเข้าเล่นได้เลย ถ้าไม่ได้ทำ UI เอง ฝั่งเรียกระบบมีเท่านี้

## ทำ UI ผู้เล่นเอง

```rust,no_run
use huayapi::{BetCode, HuayClient, PublicRoundsQuery, business_date};
use huayapi::member::{BetLine, IdempotencyKey, QuoteRequest};

async fn run(huay: HuayClient, launch_token: &str) -> Result<(), Box<dyn std::error::Error>> {
    // token มาจาก ?token= ของ loginUrl ใช้ได้ครั้งเดียว
    let session = huay.exchange_session(launch_token).await?;
    let member = huay.member(session.access_token);

    // Lobby: ตลาดที่ผู้เล่นเห็น กับรอบของวันธุรกิจนี้ (วันเปลี่ยนตอน 06:00 น.)
    let markets = member.markets().await?;
    let today = business_date(std::time::SystemTime::now());
    let rounds = huay.public_rounds(&PublicRoundsQuery::new(today)).await?;

    let Some(open) = rounds
        .items
        .iter()
        .find(|r| r.status == "open" && markets.iter().any(|m| m.id == r.market_id))
    else {
        return Ok(()); // ไม่มีรอบที่เปิดรับ
    };

    // หน้าเล่น: rates คือประเภทที่รอบนี้รับแทง
    let round = member.round(&open.id).await?;

    // quote แล้วแทงด้วยราคาที่ quote ได้
    let line = BetLine::new(BetCode::TwoTop, "42", "100".parse()?)?;
    let request = QuoteRequest::new(&round.id, vec![line]);
    let quote = member.quote(&request).await?;
    let key = IdempotencyKey::random(); // เก็บไว้ ถ้าต้องส่งซ้ำให้ใช้ key เดิม
    let ticket = member.place_bet(&key, &request.accept(&quote)).await?;
    println!("โพย {} ยอดคงเหลือ {}", ticket.id, ticket.balance);
    Ok(())
}
```

access token หมดอายุใน `expires_in` วินาที (ปกติ 900) ต่ออายุด้วย `huay.refresh_token(...)` ถ้าคำตอบมี refresh token ใหม่ให้เก็บแทนตัวเดิม

## รับ Callback (Seamless Wallet)

สร้าง type ที่ implement `WalletHandler` แล้วส่งให้ `CallbackService` ซึ่งตรวจลายเซ็น เวลา และ nonce ซ้ำให้ก่อนเรียกโค้ดของคุณ

```rust,no_run
use huayapi::{Amount, callback::*};

struct MyWallet { /* connection pool */ }

impl WalletHandler for MyWallet {
    async fn balance(&self, request: BalanceRequest) -> Result<Amount, WalletError> {
        todo!("อ่านยอดของ request.external_user_id")
    }
    async fn debit(&self, request: TransactionRequest) -> Result<TransactionReply, WalletError> {
        todo!("ตัดเงิน ครั้งเดียวต่อ request.transaction_id")
    }
    async fn credit(&self, request: TransactionRequest) -> Result<TransactionReply, WalletError> {
        todo!("จ่ายรางวัล ครั้งเดียวต่อ request.transaction_id")
    }
    async fn refund(&self, request: TransactionRequest) -> Result<TransactionReply, WalletError> {
        todo!("คืนเงิน ครั้งเดียวต่อ request.transaction_id")
    }
    async fn transaction_status(&self, request: TransactionRequest) -> Result<StatusReply, WalletError> {
        todo!("บอกว่ารายการนี้เคยทำสำเร็จหรือไม่")
    }
}

fn build(secret: String) {
    let service = CallbackService::new(secret, MyWallet {})
        .on_error(|callback, e| eprintln!("{callback:?}: {e}"));

    // ใน axum (feature `axum`): Callback URL คือ https://your-site.com/huay
    // let app = axum::Router::new().nest("/huay", huayapi::callback::router(service));
}
```

ถ้าไม่ได้ใช้ axum ให้เรียก `service.handle(callback, &headers, &body)` เอง โดย `body` ต้องเป็น bytes ตามที่ได้รับ และตอบกลับด้วย `status` กับ `body` ที่ได้

ตัวอย่างที่รันได้อยู่ที่ [`examples/callback_server.rs`](examples/callback_server.rs) ส่วนวิธีเก็บรายการในฐานข้อมูลไม่ให้ตัดเงินซ้ำ อยู่ในหัวข้อ Callback ของ [AGENTS.md](AGENTS.md)

## ตั้งค่าหวย

```rust,no_run
use huayapi::{HuayClient, Login, admin::{DefaultRateUpdate, DefaultRatesQuery}};

async fn run(huay: HuayClient, username: &str, password: &str) -> Result<(), Box<dyn std::error::Error>> {
    let Login::Done(session) = huay.admin_login(username, password).await? else {
        return Err("บัญชีนี้เปิด 2FA ให้ต่อด้วย admin_login_2fa".into());
    };
    let admin = huay.admin(session.access_token);

    let query = DefaultRatesQuery {
        market_key: Some("game_27".into()),
        agent_id: Some("agent-id".into()), // ไม่ใส่ = ค่าของทั้งระบบ (แอดมิน)
        ..Default::default()
    };
    let rates = admin.default_rates(&query).await?;
    if rates.access.can_edit {
        let mut update = DefaultRateUpdate::from(&rates.rows[0]);
        update.maximum_play = 1000.into();
        admin.update_default_rate(&update).await?;
    }
    Ok(())
}
```

ผู้ช่วยต้องมีสิทธิ์ `settings_huay_*` เพื่อดู และ `settings_huay_*_edit` เพื่อแก้ ถ้าไม่มีจะได้ `ErrorCode::Forbidden`

## เมธอดทั้งหมด

**`HuayClient`**

| เมธอด | Endpoint |
|---|---|
| `session`, `exchange_session` | `GET /v1/partner/session`, `POST /v1/partner/session/exchange` |
| `refresh_token` | `POST /v1/auth/token` |
| `admin_login`, `admin_login_2fa` | `POST /v1/auth/login`, `POST /v1/auth/login/2fa` |
| `public_rounds`, `latest_result` | `GET /v1/public/{tenant}/rounds`, `.../results/latest` |

**`Partner`** ใต้ `/v1/partners/{partnerId}`

| เมธอด | Endpoint |
|---|---|
| `launch` | `POST /launch` |
| `members`, `member`, `create_member`, `update_member` | `GET`, `POST /members`; `GET`, `PUT /members/{id}` |
| `set_member_password`, `set_member_active`, `revoke_sessions` | `POST /members/{id}/password`, `/status`, `/sessions/revoke` |
| `wallet`, `update_wallet` | `GET`, `PUT /wallet` |
| `wallet_transactions`, `recheck_transaction` | `POST /wallet-transactions`, `/{id}/recheck` |
| `credit` | `POST /credit` |
| `record_by_ticket`, `record_by_transaction`, `records` | `POST /records` |

**`Member`**

| เมธอด | Endpoint |
|---|---|
| `markets`, `round` | `GET /v1/markets`, `/v1/rounds/{id}` |
| `quote`, `place_bet` | `POST /v1/bets/quote`, `/v1/bets` |
| `quote_set`, `buy_set` | `POST /v1/sets/quote`, `/v1/sets/buy` |
| `tickets`, `ticket`, `cancel_ticket` | `GET /v1/tickets`, `/{id}`; `POST /{id}/cancel` |
| `me` | `GET /v1/me` |

**`Admin`** ใต้ `/v1/admin/backoffice/huay`

| เมธอด | Endpoint |
|---|---|
| `default_rates`, `update_default_rate` | `/default-rate` |
| `step_rates`, `update_step_rate` | `/step-rate` |
| `set_rates`, `update_set_rate` | `/set-rate` |
| `lock_rates`, `rate_action` | ทั้งสามเรทด้านบน |
| `game_list` | `/game-list` |
| `limited_numbers`, `limit_numbers`, `delete_limited_number`, `close_limited_number`, `limited_number_action` | `/set-number/{id}` |
| `smlot_pull`, `save_smlot_pull` | `/smlot-pull` |
| `check_number_summary`, `check_number`, `export_check_number` | `/check-number/{id}`, `/check-number/export` |
| `announcements`, `announcement`, `create_announcement`, `update_announcement`, `delete_announcement` | `/announce`, `/announce/{id}` |
| `game_rules`, `save_game_rule`, `update_game_rule`, `delete_game_rule`, `scheduler` | `/game-rules`, `/scheduler` |
| `games`, `set_game_active`, `game_types`, `save_game_types` | `/games`, `/game-types` |

รายการที่แบ่งหน้าคืน `next` ให้ส่งกลับเป็น `after` (หรือ `cursor` ใน `records`) ของคำขอเดิมจนกว่าจะเป็น `None`

## จำนวนเงิน

`Amount` คือเงินที่มีทศนิยมไม่เกิน 2 ตำแหน่ง ส่งเป็นสตริงเช่น `"100.00"` เสมอ ค่าที่เกิน 2 ตำแหน่งจะเป็น error ไม่ปัดเศษให้

```rust
use huayapi::Amount;

let amount: Amount = "100.5".parse().unwrap();
assert_eq!(amount.to_string(), "100.50");
assert_eq!(Amount::from_minor(10050), amount); // หน่วยสตางค์
assert!("1.005".parse::<Amount>().is_err());
```

คำนวณด้วย `amount.decimal()` แล้วแปลงกลับด้วย `Amount::new(...)`

## Error และการส่งซ้ำ

ไลบรารี**ไม่ส่งซ้ำให้เอง** เพราะหลายคำสั่งขยับเงิน `Error::code()` คืนรหัสจาก API เช่น `ErrorCode::PriceChanged`

ถ้า `error.outcome_unknown()` เป็น `true` (เช่น timeout หรือ 5xx) ระบบอาจทำรายการไปแล้ว:

- ส่งโพย / ยกเลิกโพย: ส่งซ้ำด้วยข้อมูลเดิมและ `IdempotencyKey` **เดิม**
- แอด / ลดเครดิต: ไม่มี idempotency key ต้องตรวจยอดก่อนส่งใหม่

ตารางเต็มและโค้ดตัวอย่างอยู่ใน [AGENTS.md](AGENTS.md)

## สถานะการทดสอบ

- **ลองกับ API จริงแล้ว:** รอบสาธารณะ, ผลรางวัลล่าสุด และรูปแบบ error
- **ทดสอบกับ mock server เท่านั้น:** ส่วนที่ใช้ Partner Secret, token ผู้เล่น และ token แอดมิน ควรลองกับบัญชีทดสอบก่อนใช้จริง
- **เอกสาร Huay ยังไม่ระบุ:** เช่นฟิลด์ของการซื้อหวยชุดและ 2FA ส่วนเหล่านี้รับและคืนเป็น JSON รายการทั้งหมดอยู่ในหัวข้อ "สิ่งที่ยังไม่มีคำตอบ" ของ [AGENTS.md](AGENTS.md)

## อัปเกรดจาก 0.1

- Callback ที่คืน `WalletError::Internal` จะดึงคำตอบไว้จนเลย timeout แทนการตอบ 500 ทันที
- `admin_login` รับ `username`, `password` และคืน `Login`; `update_wallet` คืน `WalletUpdated`
- เมธอดของ `Admin` รับและคืนเป็น type แล้ว และบางตัวเปลี่ยนชื่อ เช่น `default_rate` เป็น `default_rates`
- `export_check_number` คืน `ExportTable` และไม่มี `RawResponse` แล้ว
- `PlaceBetRequest::template` เป็น `Option<String>`
- `TicketStatus`, `MarketKind` และ `ErrorCode` มีค่าใหม่ ซึ่งเดิมเป็น `Other(...)`

## พัฒนา

```bash
cargo test --features axum
```

## License

MIT
