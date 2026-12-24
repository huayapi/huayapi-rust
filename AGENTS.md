# คู่มือสำหรับผู้ที่นำ `huayapi` ไปพัฒนาต่อ

ไฟล์นี้เขียนให้นักพัฒนาและ AI coding agent อ่านก่อนเขียนโค้ดที่เรียกไลบรารีนี้ เน้นจุดที่ใช้ผิดแล้วเงินหายหรือจ่ายซ้ำ ส่วนวิธีเริ่มต้นและรายการเมธอดทั้งหมดอยู่ใน [README.md](README.md)

## กฎที่ห้ามพลาด

1. **ห้ามส่งคำสั่งที่ขยับเงินซ้ำโดยไม่ดู `Error::outcome_unknown()`** ถ้าเป็น `true` ระบบอาจทำรายการไปแล้ว ดู [เมื่อเกิด error](#เมื่อเกิด-error)
2. **Callback ต้อง idempotent** `transactionId` เดิมต้องได้ผลเดิมและขยับเงินแค่ครั้งเดียว แม้มาพร้อมกันหลายคำขอ
3. **ถ้าไม่แน่ใจว่าเงินขยับหรือยัง ให้คืน `WalletError::Internal`** ห้ามคืน `Rejected` หรือ `InsufficientFunds` เพราะ Huay จะถือว่าไม่ได้ขยับเงินแน่นอน
4. **Partner Secret อยู่บนเซิร์ฟเวอร์เท่านั้น** ห้ามอยู่ใน frontend, แอปมือถือ, log หรือ repository
5. **ใช้ `Amount` กับเงิน ห้ามใช้ `f64`**
6. **ห้ามเรียก `Partner::credit` กับผู้เล่น Seamless** จะได้ `PARTNER_WALLET_ACCOUNT` เงินของผู้เล่นกลุ่มนี้อยู่ที่เว็บของคุณ
7. **แอดมินที่ไม่ส่ง agent จะแก้ค่าของทั้งระบบ** ไม่ใช่ของเอเย่นต์คนเดียว ดู [ตั้งค่าหวย](#ตั้งค่าหวย)

## เลือกตัวเรียกให้ถูก

| ต้องการ | ใช้ | ยืนยันตัวตน |
|---|---|---|
| ส่งผู้เล่นเข้าเกม, จัดการสมาชิก, Wallet, เครดิต, เช็คโพยข้ามผู้เล่น | `huay.partner(id, secret)` | HMAC ไลบรารีเซ็นให้ |
| แลก token จาก `loginUrl`, ต่ออายุ token, รอบและผลสาธารณะ | `huay` | ไม่มี |
| ทำแทนผู้เล่นหนึ่งคน: ดูเรท, แทง, ดูโพย | `huay.member(access_token)` | Bearer ของผู้เล่น |
| เรท, เลขอั้น, ประกาศ, กติกา, เปิด/ปิดหวย | `huay.admin(access_token)` | Bearer ของแอดมินหรือผู้ช่วย |
| รับคำขอจาก Huay | `callback::CallbackService` | HMAC ไลบรารีตรวจให้ |

สร้าง `HuayClient` ครั้งเดียวแล้ว `clone()` ใช้ร่วมกัน ทุกตัวแชร์ connection pool เดียวกัน

## เมื่อเกิด error

`Err` ไม่ได้แปลว่าไม่มีอะไรเกิดขึ้น ให้แยกแบบนี้เสมอ:

| `outcome_unknown()` | ความหมาย | ทำอย่างไร |
|---|---|---|
| `false` | ไม่ได้ทำรายการ เช่น ข้อมูลผิด, ต่อไม่ติด, API ปฏิเสธด้วย 4xx | ดู `code()` แล้วแก้สาเหตุ |
| `true` | ส่งไปแล้วแต่ไม่รู้ผล เช่น timeout, 5xx, อ่านคำตอบไม่ออก | ทำตามตารางถัดไป |

| คำสั่ง | เมื่อไม่รู้ผล |
|---|---|
| `place_bet`, `buy_set`, `cancel_ticket` | ส่ง**ข้อมูลเดิม**ด้วย **`IdempotencyKey` เดิม** |
| `credit` | **ห้ามส่งซ้ำเอง** API ไม่มี idempotency key ให้ตรวจยอดในหลังบ้านก่อน และใส่ `reference` ที่ไม่ซ้ำเพื่อให้ตามรายการได้ |
| `launch`, `create_member` | เรียกใหม่ได้ `externalUserId` เดิมได้บัญชีเดิม |
| การอ่านข้อมูล | เรียกใหม่ได้ |

เก็บ `IdempotencyKey` ลงฐานข้อมูล**ก่อน**ส่งโพย เพื่อให้ใช้ key เดิมได้แม้โปรแกรมดับกลางทาง:

```rust,no_run
use huayapi::{ErrorCode, member::{IdempotencyKey, Member, PlacedBet, QuoteRequest}};

async fn save_key(_key: &IdempotencyKey) {
    todo!("บันทึก key และรายละเอียดโพยลงฐานข้อมูล")
}

async fn buy(member: &Member, request: QuoteRequest) -> Result<PlacedBet, huayapi::Error> {
    let quote = member.quote(&request).await?;
    let bet = request.accept(&quote);
    let key = IdempotencyKey::random();
    save_key(&key).await; // เก็บพร้อมรายละเอียดโพยก่อนส่ง

    let mut result = member.place_bet(&key, &bet).await;
    for _ in 0..3 {
        match &result {
            Err(e) if e.outcome_unknown() => result = member.place_bet(&key, &bet).await,
            _ => break,
        }
    }
    if let Err(e) = &result && e.code() == Some(&ErrorCode::PriceChanged) {
        // เรทเปลี่ยน: quote ใหม่ ให้ผู้เล่นยืนยันราคาใหม่ แล้วใช้ key ใหม่
    }
    result
}
```

ถ้าครบจำนวนครั้งแล้วยังไม่รู้ผล ให้เก็บเป็น "รอตรวจ" แล้วลองใหม่ด้วย key เดิมภายหลัง อย่าแสดงว่าแทงไม่สำเร็จ

รหัสที่เจอบ่อย:

| `ErrorCode` | สาเหตุ |
|---|---|
| `PartnerSignatureInvalid` | Secret ผิด หรือ body ถูกแก้ระหว่างทาง |
| `PartnerSignatureExpired` | นาฬิกาเครื่องคลาดเกิน 300 วินาที ให้ตั้ง NTP |
| `PartnerReplay` | nonce ซ้ำ เช่น proxy ส่งคำขอเดิมซ้ำเอง |
| `PartnerNotFound` | Partner ID ผิด หรือ Wallet ปิดอยู่ |
| `PartnerWalletUnknown` | Callback ของคุณไม่ตอบทันเวลา |
| `PartnerWalletInvalidResponse` | Callback ของคุณตอบ JSON ผิดรูปแบบ |
| `Unauthorized` | access token หมดอายุ (ปกติ 15 นาที) ใช้ `refresh_token` |

`ErrorCode`, `BetCode`, `TicketStatus` และ enum อื่นที่มี `Other(String)` อาจมีค่าใหม่จาก API ได้เสมอ ห้ามถือว่า `Other` คือสำเร็จหรือล้มเหลว

ถ้าต้องติดต่อทีม Huay ให้แนบ `ApiError::request_id`

## Callback (Seamless Wallet)

### ความหมายของคำตอบ

| Handler คืน | Huay ได้รับ | Huay เข้าใจว่า |
|---|---|---|
| `Ok(...)` | `ok: true` | ทำรายการแล้ว |
| `Err(InsufficientFunds)` | `ok: false` | **ไม่ได้**ขยับเงินแน่นอน |
| `Err(Rejected(code))` | `ok: false` | **ไม่ได้**ขยับเงินแน่นอน ถ้าเป็น credit จะถูกบันทึกว่าจ่ายรางวัลล้มเหลว |
| `Err(Internal(e))` จาก debit, credit, refund | ไม่ตอบจนเลย timeout | ไม่รู้ผล จะเรียก `/transactions/status` |
| `Err(Internal(e))` จาก `transaction_status` | `status: "unknown"` | ยังไม่รู้ผล อาจถามใหม่ |

เอกสาร Huay ระบุแค่ timeout ว่าเป็น "ไม่ทราบผล" ไม่ได้บอกว่าจัดการ HTTP 500 อย่างไร `CallbackService` จึงดึงคำตอบไว้ 11 วินาที ซึ่งนานกว่า `timeoutMs` สูงสุด (10,000) ปรับได้ด้วย `hold_unknown_for` แต่ต้องนานกว่า `timeoutMs` ที่ตั้งใน Wallet เสมอ และ reverse proxy ด้านหน้าต้องไม่ตัดแล้วตอบแทนก่อนเวลานั้น

error ทุกชนิดที่ใช้ `?` ใน handler จะกลายเป็น `Internal` ซึ่งเป็นค่าที่ปลอดภัย

### วิธีเก็บรายการให้ไม่ซ้ำ

ตัวอย่าง PostgreSQL ใช้ `transactionId` เป็น primary key และทำทุกขั้นใน database transaction เดียว:

```sql
CREATE TABLE huay_transactions (
    transaction_id   text PRIMARY KEY,
    external_user_id text NOT NULL,
    operation        text NOT NULL,
    amount           numeric(18, 2) NOT NULL,
    reference        text NOT NULL,
    state            text NOT NULL,      -- 'succeeded' | 'refused'
    balance          numeric(18, 2),
    created_at       timestamptz NOT NULL DEFAULT now()
);
```

**debit**

1. `INSERT ... ('succeeded') ON CONFLICT DO NOTHING` ถ้ามีคำขอเดียวกันเข้ามาพร้อมกัน ฐานข้อมูลจะให้รอกันที่บรรทัดนี้
2. ถ้าไม่ได้เพิ่มแถว แปลว่าเคยได้รับแล้ว ให้อ่านแถวเดิม: `succeeded` คืน `balance` ที่เก็บไว้, `refused` คืน `Rejected`
3. ถ้าเพิ่มแถวได้ `UPDATE wallets SET balance = balance - $amount WHERE user_id = $user AND balance >= $amount RETURNING balance`
4. ไม่มีแถวถูกแก้ แปลว่าเงินไม่พอ: เปลี่ยน `state` เป็น `refused`, `COMMIT` แล้วคืน `InsufficientFunds`
5. แก้สำเร็จ: เก็บ `balance` ลงแถว, `COMMIT` แล้วคืน `Ok`

**credit และ refund** ทำเหมือนกัน แต่เป็นการบวก และไม่มีขั้น `refused` ถ้าทำไม่ได้ให้ `ROLLBACK` แล้วคืน `Internal` เพื่อให้ Huay กลับมาถามใหม่

**transaction_status**

- เจอ `succeeded` ตอบ `Succeeded` พร้อมยอด
- เจอ `refused` ตอบ `Failed`
- ไม่เจอ และเป็น **debit**: `INSERT ... ('refused') ON CONFLICT DO NOTHING`, `COMMIT` แล้วอ่านแถวอีกครั้งเพื่อตอบตามจริง ขั้นนี้กันไม่ให้คำขอเดิมที่มาช้าตัดเงินหลังจากตอบไปแล้วว่าไม่สำเร็จ
- ไม่เจอ และเป็น **credit หรือ refund**: ตอบ `Failed` โดย**ไม่ต้อง**บันทึก `refused` เพราะเป็นเงินที่ต้องจ่ายผู้เล่น ถ้า Huay ส่งรายการเดิมมาใหม่ต้องยังจ่ายได้

`COMMIT` ที่ error ก็คือไม่รู้ผล ให้คืน `Internal`

### ข้อควรระวังอื่น

- ส่ง body ให้ `CallbackService::handle` เป็น **bytes ตามที่ได้รับ** ห้าม parse แล้ว serialize ใหม่
- ตอบให้ทันภายใน `timeoutMs` อย่าเรียกบริการภายนอกที่ช้าใน handler
- `transaction_id` ใน `TransactionReply` คือ**เลขอ้างอิงฝั่งคุณ** ซึ่ง Huay แสดงเป็น `providerReference` ไม่ใช่การส่ง `transactionId` ของ Huay กลับ
- `amount` เป็นบวกเสมอ ทิศทางดูจาก `operation`
- ตรวจ `currency` ใน handler ถ้าเว็บมีหลายสกุลเงิน
- `MemoryNonceStore` จำได้แค่ใน process เดียว ถ้ารันหลาย process ให้ implement `NonceStore` บน Redis ด้วยคำสั่งเดียว เช่น `SET key 1 NX EXAT <expires_at>`
- หนึ่ง `CallbackService` ใช้กับ Secret เดียว ถ้ามีหลาย Partner ให้สร้างแยกและแยก URL
- ใช้ `on_error` ส่ง error เข้า log เพราะรายละเอียดไม่ได้อยู่ในคำตอบ
- เปลี่ยน Secret แล้วต้องเปลี่ยนทั้ง `Partner` และ `CallbackService`

## เวลาและวันที่

- **วันธุรกิจเปลี่ยนตอน 06:00 น. เวลาไทย** ไม่ใช่เที่ยงคืน ใช้ `huayapi::business_date(SystemTime::now())` กับ `public_rounds` และ `latest_result` (อิงจากโค้ดตัวอย่างใน Explorer)
- เวลาเป็น `String` ตามที่ API ส่งมา และ**มีหลายรูปแบบ**:

| มาจาก | ตัวอย่าง | เขตเวลา |
|---|---|---|
| เช็คโพย, สมาชิก, ธุรกรรม | `2026-10-16T08:20:00.000Z` | UTC |
| รอบสาธารณะ, ผลรางวัล | `2026-12-24 08:00:00.000` (ของจริง) หรือแบบมี `Z` (ในเอกสาร) | UTC |
| โพยของผู้เล่น | `2026-10-16 03:15:22.481` | UTC |
| ตั้งค่าหวย | `2026-12-17 15:00:00` | **เวลาไทย** |

- ห้ามเดาเขตเวลาจากรูปแบบ ข้อความที่ไม่มี `Z` อาจเป็น UTC หรือเวลาไทยก็ได้ ให้ดูว่ามาจากส่วนไหน

## การแทง

- ต้อง `quote` ก่อนทุกครั้ง แล้วใช้ `QuoteRequest::accept` เพื่อให้ `lines` ตรงกับตอน quote ทุกตัว
- รับเฉพาะ `BetCode` ที่มีใน `Round::rates` ของรอบนั้น
- `number` เป็นข้อความ เลขศูนย์นำหน้ามีความหมาย: `"007"` ไม่ใช่ `7`
- หนึ่งโพยมี 1–200 บรรทัด
- `stake` คือยอดแทง ส่วน `debit` คือยอดที่ตัดจริงหลังส่วนลด ใช้ `debit` เวลาเทียบกับ Wallet
- หน้าแสดงผลที่มีหลายเลข (เช่น 3 ตัวหน้า) ได้หลายค่าจาก `LotteryResult::numbers` อย่าหยิบแค่ตัวแรก

## ตั้งค่าหวย

- **`agent_id: None` ของแอดมินคือค่าของทั้งระบบ** ตรวจให้แน่ใจก่อนเรียก `update_*` และ `set_game_active`
- เรทของกลุ่มนี้ส่งเป็นตัวเลข JSON ไลบรารีแปลงให้แล้ว ใช้ `Decimal` ได้เลย
- เริ่มแก้เรทจากค่าปัจจุบันด้วย `DefaultRateUpdate::from(&rate)` เพื่อไม่ให้ค่าอื่นหาย
- `limit_numbers` สำเร็จแค่บางเลขได้ ให้ดู `error_count` ทุกครั้ง
- `CheckNumberExport::round_id` คือ id รอบ ไม่ใช่เลข 27 แม้ API จะเรียกฟิลด์นี้ว่า `gameId`
- `description` และ `content` เป็น HTML ให้ sanitize ก่อนแสดง
- action `copy_*` และ `reset_*` เขียนทับหลายค่าพร้อมกัน ให้ผู้ใช้ยืนยันก่อน

## สิ่งที่ยังไม่มีคำตอบ

เอกสาร Huay ยังไม่ระบุเรื่องต่อไปนี้ **อย่าเดาชื่อฟิลด์** ให้ถามทีม Huay หรือลองในระบบทดสอบก่อน:

| เรื่อง | ที่ไลบรารีทำไว้ |
|---|---|
| ผลของ `sets/quote`, body และผลของ `sets/buy` | รับและคืน `serde_json::Value`; `quote_set` ส่ง `roundId` แบบเดียวกับการแทงปกติ ซึ่งยังไม่ยืนยัน |
| body ของ `auth/login/2fa` | รับ JSON อะไรก็ได้ |
| ผลของ `auth/token` | บังคับแค่ `accessToken` |
| body ของ `smlot-pull`, `game-types` และ action `copy_*`, `reset_*` | รับ JSON อะไรก็ได้ |
| ผลของ `scheduler`, `announce/{id}` และมุมมองเช็คเลขอื่นนอกจาก `summary` | คืน `Value` |
| Huay จัดการ HTTP 500 จาก Callback อย่างไร | ดึงคำตอบไว้ให้ timeout |
| Huay ส่ง `transactionId` เดิมมาใหม่หลังตอบ `failed` หรือไม่ | แนะนำให้ credit และ refund ยังรับได้ |

ส่วนที่ลองกับ API จริงแล้วมีเฉพาะรอบสาธารณะ ผลรางวัล และรูปแบบ error ส่วนที่ใช้ Partner Secret, token ผู้เล่น และ token แอดมิน ทดสอบกับ mock server เท่านั้น

## ตรวจก่อนขึ้นระบบจริง

- [ ] ส่ง debit ด้วย `transactionId` เดิมสองครั้ง **พร้อมกัน** แล้วเงินถูกตัดครั้งเดียว
- [ ] ปิดฐานข้อมูลระหว่าง debit แล้ว handler คืน `Internal` ไม่ใช่ `Rejected`
- [ ] ถาม `transaction_status` ของ debit ที่ไม่เคยได้รับ ได้ `Failed` แล้วส่ง debit นั้นตามมา เงินต้องไม่ถูกตัด
- [ ] ส่ง credit หลังตอบ `Failed` ไปแล้ว ผู้เล่นยังได้เงิน
- [ ] ลายเซ็นผิดและ nonce ซ้ำถูกปฏิเสธ
- [ ] Back Test ใน Explorer ผ่านครบ 5 ขั้น โดยเตรียมผู้เล่นรหัส `huay-backtest` ไว้ใน Wallet ก่อน เพราะระบบจะยิง Callback จริงด้วยผู้เล่นนี้ ยอด 1.00
- [ ] ค้น log แล้วไม่พบ Secret, access token หรือ `loginUrl`
- [ ] มีงานที่ไล่ `wallet_transactions` สถานะ `Unknown`, `Pending`, `Failed` แล้วเรียก `recheck_transaction` หรือแจ้งคนตรวจ
- [ ] เครื่องตั้งเวลาด้วย NTP

## แก้ตัวไลบรารี

กฎเรื่องเวอร์ชันอยู่ใน `CLAUDE.md` ของ repository ก่อนส่งงานให้รัน:

```bash
cargo fmt --check
cargo clippy --features axum --all-targets -- -D warnings
cargo test --features axum
```

- ฟิลด์ที่เอกสารไม่ระบุให้เป็น `Option` หรือ `Value` อย่าเดา
- ทุก endpoint ต้องมีเทสต์ที่ตรวจ method, path, query, body และการยืนยันตัวตน
- ห้ามเพิ่มการส่งซ้ำอัตโนมัติ และห้ามให้ `Debug` พิมพ์ความลับ (ใช้ `Secret`)
