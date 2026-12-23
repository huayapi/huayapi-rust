# huayapi-rust

ไลบรารี Rust สำหรับเชื่อมต่อ Huay Partner API ครอบคลุมทั้งฝั่งเรียกระบบและฝั่งรับ Callback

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
huayapi = { git = "https://github.com/huayapi/huayapi-rust", features = ["axum"] }
```

| Feature | |
|---|---|
| `rustls` (ค่าเริ่มต้น) | TLS ของ HTTP client |
| `rustls-no-provider` | ใช้เมื่อแอปติดตั้ง crypto provider เอง ใช้คู่กับ `default-features = false` |
| `axum` | `callback::router` สำหรับรับ Callback ด้วย axum |

ต้องใช้ Rust 1.88 ขึ้นไป และรันใน Tokio

## ส่งผู้เล่นเข้าเกม

```rust,no_run
use huayapi::{HuayClient, partner::LaunchRequest};

# async fn run() -> Result<(), huayapi::Error> {
let huay = HuayClient::new("https://api.example.com", "tenant")?;
let partner = huay.partner("partner-id", "partner-secret");

let launch = partner
    .launch(&LaunchRequest::new("player_1001", "สมชาย", "THB"))
    .await?;
// redirect ผู้เล่นไปที่ launch.login_url ภายใน 60 วินาที
# Ok(())
# }
```

ลายเซ็น, timestamp และ nonce ถูกสร้างให้ทุกคำขอ

## แทงหวย (ทำ UI เอง)

```rust,no_run
use huayapi::{BetCode, HuayClient};
use huayapi::member::{BetLine, IdempotencyKey, QuoteRequest};

# async fn run(huay: HuayClient, launch_token: &str) -> Result<(), Box<dyn std::error::Error>> {
let session = huay.exchange_session(launch_token).await?;
let member = huay.member(session.access_token);

let line = BetLine::new(BetCode::TwoTop, "42", "100".parse()?)?;
let request = QuoteRequest::new("round-id", vec![line]);
let quote = member.quote(&request).await?;

let key = IdempotencyKey::random(); // เก็บไว้ ถ้าต้องส่งซ้ำให้ใช้ key เดิม
let ticket = member.place_bet(&key, &request.accept(&quote)).await?;
println!("โพย {} ยอดคงเหลือ {}", ticket.id, ticket.balance);
# Ok(())
# }
```

## รับ Callback (Seamless Wallet)

สร้าง type ที่ implement `WalletHandler` แล้วส่งให้ `CallbackService` ซึ่งตรวจลายเซ็น เวลา และ nonce ซ้ำให้ก่อนเรียกโค้ดของคุณ

```rust,ignore
let service = CallbackService::new(secret, MyWallet::new(db))
    .on_error(|callback, e| tracing::warn!(?callback, "{e}"));
let app = axum::Router::new().nest("/huay", huayapi::callback::router(service));
```

ถ้าไม่ได้ใช้ axum ให้เรียก `service.handle(callback, &headers, &body)` เอง โดย `body` ต้องเป็น bytes ตามที่ได้รับ ตัวอย่างเต็มอยู่ที่ [`examples/callback_server.rs`](examples/callback_server.rs)

สิ่งที่ handler ต้องทำเอง:

- **Idempotent:** `transactionId` เดิมต้องได้ผลเดิมและไม่ขยับเงินซ้ำ ให้เก็บ id เป็น unique key ใน database transaction เดียวกับการแก้ยอด
- **ปฏิเสธกับระบบพังไม่เหมือนกัน:** `InsufficientFunds` / `Rejected` แปลว่าไม่ได้ขยับเงินแน่นอน ส่วน `Internal` ตอบ HTTP 500 เพราะยังไม่รู้ผล
- **หลาย process:** `MemoryNonceStore` จำ nonce ได้แค่ใน process เดียว ถ้ารันหลายตัวให้ implement `NonceStore` บนที่เก็บกลาง เช่น Redis

## จำนวนเงิน

ใช้ type `Amount` (ทศนิยมไม่เกิน 2 ตำแหน่ง) ซึ่งส่งเป็นสตริงเช่น `"100.00"` เสมอ ค่าที่เกิน 2 ตำแหน่งจะเป็น error ไม่ปัดเศษให้

## Error และการส่งซ้ำ

`Error::code()` คืนรหัสจาก API เช่น `ErrorCode::PriceChanged` ไลบรารี**ไม่ส่งซ้ำให้เอง** เพราะหลายคำสั่งขยับเงิน

ถ้า `error.outcome_unknown()` เป็น `true` (เช่น timeout หรือ 5xx) ระบบอาจทำรายการไปแล้ว:

- ส่งโพย / ยกเลิกโพย: ส่งซ้ำด้วย `IdempotencyKey` **เดิม**
- แอด / ลดเครดิต: API ไม่มี idempotency key ต้องเช็คยอดก่อนส่งใหม่

## ส่วนที่เอกสาร API ยังไม่ระบุฟิลด์

ส่วนต่อไปนี้รับและคืนเป็น JSON (`serde_json::Value`) แทนการเดาชื่อฟิลด์:

- ตั้งค่าหวยทุก endpoint และ `POST /v1/auth/login`
- body ของ `sets/buy` และผลลัพธ์ของ `sets/quote`, `sets/buy`
- ผลลัพธ์ของ `PUT /wallet`

เวลาและ `roundNo` คืนเป็น `String` ตามที่ API ส่งมา เพราะเอกสารไม่ได้ระบุรูปแบบ

## พัฒนา

```bash
cargo test --features axum
```

## License

MIT
