//! The lottery settings against a mock server that answers as the API Explorer shows.

use huayapi::{
    BetCode, Decimal, Error, HuayClient, MarketKind, Value,
    admin::{
        Admin, AnnouncementInput, AnnouncementsQuery, CheckNumberExport, CheckNumberView,
        DefaultRateUpdate, DefaultRatesQuery, GameListQuery, GameRulesQuery, LimitScope,
        LimitedNumbersQuery, NumberLimit, RateKind,
    },
    json,
};
use wiremock::{Mock, MockServer, ResponseTemplate, matchers::any};

struct Api(MockServer, Admin);

async fn api(answer: Value) -> Api {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(200).set_body_json(answer))
        .mount(&server)
        .await;
    let admin = HuayClient::new(server.uri(), "t1")
        .unwrap()
        .admin("admin-token");
    Api(server, admin)
}

async fn saved() -> Api {
    api(json!({"success": true, "message": "สำเร็จ"})).await
}

impl Api {
    /// Checks the only request: Bearer token, no signature, and what it asked for.
    async fn sent(&self, line: &str, body: Value) {
        let requests = self.0.received_requests().await.unwrap();
        let [request] = &requests[..] else {
            panic!("{} requests", requests.len())
        };
        let query = request
            .url
            .query()
            .map(|q| format!("?{q}"))
            .unwrap_or_default();
        let path = request
            .url
            .path()
            .strip_prefix("/v1/admin/backoffice/huay")
            .unwrap();
        assert_eq!(format!("{} {path}{query}", request.method), line);
        assert_eq!(request.headers["authorization"], "Bearer admin-token");
        assert!(!request.headers.contains_key("x-huay-signature"));
        let sent: Value = match &request.body[..] {
            [] => Value::Null,
            bytes => serde_json::from_slice(bytes).unwrap(),
        };
        assert_eq!(sent, body, "{line}");
    }
}

fn dec(s: &str) -> Decimal {
    s.parse().unwrap()
}

fn market() -> Value {
    json!({"market_key": "game_27", "lottery_room_id": null, "game_id": 27,
           "title": "หวยรัฐบาลไทย", "image_url": "https://img.test/th.svg"})
}

fn round() -> Value {
    json!({"id": "963f-2026-11-01-1", "gameId": 27, "marketId": "game_27", "title": "หวยรัฐบาลไทย",
           "status": 1, "startDate": "2026-10-29 00:00:00", "endDate": "2026-11-01 14:30:00"})
}

#[tokio::test]
async fn default_rates() {
    let read = api(json!({"success": true, "data": {
        "data": [{
            "id": 13, "agent_id": "agent1", "play_type_room_id": 13, "play_type_id": 13,
            "code": "run_top", "title": "วิ่งบน", "description": "วิ่งบน", "group_id": null,
            "game_id": 27, "market_key": "game_27", "lottery_room_id": null,
            "jackpot_per_unit": 3.2, "minimum_play": 10, "maximum_play": 20000,
            "limitByUser": 50000, "updated_at": null, "is_custom": 1
        }],
        "total": 8, "page": 1, "perPage": 500, "markets": [market()],
        "agents": [{"id": "agent1", "code": "agent1", "domain": null, "username": "agent1", "role": "agent"}],
        "selectedAgentId": "agent1", "isAdmin": false, "canPickAgent": false, "canEdit": true,
        "isLocked": false, "canManageLock": false
    }}))
    .await;
    let query = DefaultRatesQuery {
        market_key: Some("game_27".into()),
        agent_id: Some("agent1".into()),
        ..Default::default()
    };
    let rates = read.1.default_rates(&query).await.unwrap();
    read.sent(
        "GET /default-rate?marketKey=game_27&agentId=agent1",
        Value::Null,
    )
    .await;
    let rate = &rates.rows[0];
    assert_eq!(
        (&rate.code, rate.jackpot_per_unit),
        (&BetCode::RunTop, dec("3.2"))
    );
    assert!(rate.is_custom && rates.access.can_edit && !rates.access.is_locked);
    assert_eq!(rates.access.selected_agent_id.as_deref(), Some("agent1"));
    assert_eq!(rates.markets[0].market_key, "game_27");
    assert_eq!(
        (rates.agents[0].id.as_str(), rates.per_page),
        ("agent1", Some(500))
    );

    let write = saved().await;
    let mut update = DefaultRateUpdate::from(rate);
    update.jackpot_per_unit = dec("3.5");
    let outcome = write.1.update_default_rate(&update).await.unwrap();
    assert_eq!(outcome.message.as_deref(), Some("สำเร็จ"));
    write
        .sent(
            "POST /default-rate",
            json!({
                "action": "update", "id": 13, "agentId": "agent1", "marketKey": "game_27",
                "data": {"play_type_id": 13, "play_type_room_id": 13, "jackpot_per_unit": 3.5,
                         "minimum_play": 10, "maximum_play": 20000, "limitByUser": 50000}
            }),
        )
        .await;
}

#[tokio::test]
async fn step_rates() {
    let read = api(json!({
        "success": true,
        "data": {"three_top": {
            "id": [1000, 1001], "minimumPlay": [1, 501], "maximumPlay": [500, 1700],
            "jackPotPerUnit": [1000, 850], "isCustom": true
        }},
        "markets": [market()], "marketKey": "game_27", "agents": [], "selectedAgentId": "agent1",
        "isAdmin": false, "canPickAgent": false, "canEdit": true, "isLocked": true,
        "canManageLock": false
    }))
    .await;
    let rates = read.1.step_rates(Some("game_27"), None).await.unwrap();
    read.sent("GET /step-rate?marketKey=game_27", Value::Null)
        .await;
    assert!(rates.access.is_locked);
    let ladder = &rates.ladders[&BetCode::ThreeTop];
    assert_eq!(
        (ladder.steps[1].id, ladder.steps[1].jackpot_per_unit),
        (1001, dec("850"))
    );

    let write = saved().await;
    write
        .1
        .update_step_rate(&ladder.steps[0], Some("game_27"), Some("agent1"))
        .await
        .unwrap();
    write
        .sent(
            "POST /step-rate",
            json!({
                "id": 1000, "minimumPlay": 1, "maximumPlay": 500, "jackPotPerUnit": 1000,
                "agentId": "agent1", "marketKey": "game_27"
            }),
        )
        .await;
}

#[tokio::test]
async fn uneven_step_rates_are_an_error_not_a_panic() {
    let read = api(json!({"success": true, "data": {"three_top": {
        "id": [1000, 1001], "minimumPlay": [1], "maximumPlay": [500, 1700], "jackPotPerUnit": [1, 2]
    }}}))
    .await;
    let result = read.1.step_rates(None, None).await;
    assert!(matches!(result, Err(Error::Decode { .. })));
}

#[tokio::test]
async fn set_rates() {
    let read = api(json!({"success": true, "data": {
        "markets": [market()], "market": market(),
        "config": {"setPrice": "120", "maxSets": 30, "maxSetLines": 50,
                   "setRewards": {"four_dt": "150000", "two_ft": "1700.5"}, "is_custom": 1},
        "rewardCodes": [{"code": "four_dt", "title": "4 ตัวตรง"}],
        "selectedAgentId": "agent1", "isAdmin": false, "canEdit": true, "isLocked": false,
        "canManageLock": false
    }}))
    .await;
    let rates = read
        .1
        .set_rates(Some("room_18"), Some("agent1"))
        .await
        .unwrap();
    read.sent(
        "GET /set-rate?marketKey=room_18&agentId=agent1",
        Value::Null,
    )
    .await;
    let config = rates.config.unwrap();
    assert_eq!(config.set_rewards[&BetCode::FourDt], dec("150000"));
    assert!(config.is_custom);

    // Read as strings, written as numbers.
    let write = saved().await;
    write
        .1
        .update_set_rate("room_18", None, &config)
        .await
        .unwrap();
    write
        .sent(
            "POST /set-rate",
            json!({
                "action": "update", "marketKey": "room_18",
                "data": {"setPrice": 120, "maxSets": 30, "maxSetLines": 50,
                         "setRewards": {"four_dt": 150000, "two_ft": 1700.5}}
            }),
        )
        .await;
}

#[tokio::test]
async fn rate_actions() {
    for (kind, path) in [
        (RateKind::Default, "default-rate"),
        (RateKind::Step, "step-rate"),
        (RateKind::Set, "set-rate"),
    ] {
        let lock = saved().await;
        lock.1.lock_rates(kind, "agent1", true).await.unwrap();
        let body = json!({"action": "set_lock", "agentId": "agent1", "locked": true});
        lock.sent(&format!("POST /{path}"), body).await;
    }
}

#[tokio::test]
async fn game_list() {
    let mut listed = round();
    listed["limitCount"] = json!(0);
    listed["totalBetAmount"] = json!(12.5);
    listed["totalWinAmount"] = json!(0);
    let api = api(json!({"success": true, "data": {
        "games": [listed], "gameConstants": {"27": "หวยรัฐบาลไทย"},
        "pagination": {"total": 4, "perPage": 5, "currentPage": 1, "lastPage": 1}
    }}))
    .await;
    let query = GameListQuery {
        check_number: true,
        date: Some("2026-11-01".parse().unwrap()),
        game_id: Some(27),
        per_page: Some(5),
        ..Default::default()
    };
    let list = api.1.game_list(&query).await.unwrap();
    assert_eq!(list.rounds[0].total_bet_amount, Some(dec("12.5")));
    assert_eq!(list.pagination.total, 4);
    assert_eq!(list.game_names["27"], "หวยรัฐบาลไทย");
    let line = "GET /game-list?listMode=check-number&date=2026-11-01&gameId=27&perPage=5";
    api.sent(line, Value::Null).await;
}

#[tokio::test]
async fn limited_numbers() {
    let read = api(json!({"success": true, "data": {
        "thaiSharedGame": round(),
        "playTypes": [{"id": 1, "title": "3 ตัวบน", "code": "three_top"}],
        "limitData": [{"id": 77, "number": "123", "jackPotPerUnit": 700, "play_type_id": 1}],
        "uplineLimitData": [],
        "pagination": {"total": 1, "perPage": 100, "currentPage": 1, "lastPage": 1},
        "limitScope": "draw", "isAdmin": true
    }}))
    .await;
    let query = LimitedNumbersQuery {
        play_type_id: Some(1),
        ..Default::default()
    };
    let numbers = read.1.limited_numbers("r1", &query).await.unwrap();
    read.sent("GET /set-number/r1?scope=draw&playTypeId=1", Value::Null)
        .await;
    let limit = &numbers.limits[0];
    assert_eq!(
        (limit.number.as_str(), limit.jack_pot_per_unit),
        ("123", Some(dec("700")))
    );
    assert_eq!(limit.extra["play_type_id"], json!(1));

    let bulk = api(json!({"success": true, "message": "ok", "data":
        {"successCount": 1, "errorCount": 1, "errors": ["x"]}}))
    .await;
    let limits = [NumberLimit {
        play_type_id: 9,
        number: "42".into(),
        jack_pot_per_unit: dec("85"),
    }];
    let outcome = bulk
        .1
        .limit_numbers("r1", LimitScope::Draw, &limits, false)
        .await
        .unwrap();
    assert_eq!((outcome.success_count, outcome.error_count), (1, 1));
    bulk.sent(
        "POST /set-number/r1",
        json!({
            "action": "create_bulk", "scope": "draw", "data": {
                "items": [{"playTypeId": 9, "number": "42", "jackPotPerUnit": 85}],
                "copyToAllMarkets": false
            }
        }),
    )
    .await;

    let delete = saved().await;
    delete
        .1
        .delete_limited_number("r1", LimitScope::Market, &limit.id)
        .await
        .unwrap();
    let body = json!({"action": "delete", "scope": "market", "data": {"id": 77}});
    delete.sent("POST /set-number/r1", body).await;

    let close = saved().await;
    close
        .1
        .close_limited_number("r1", LimitScope::Draw, &limit.id)
        .await
        .unwrap();
    let body = json!({"action": "close", "scope": "draw", "data": {"id": 77}});
    close.sent("POST /set-number/r1", body).await;
}

#[tokio::test]
async fn smlot() {
    let read = api(json!({"success": true, "data":
        {"agentId": "agent1", "enabled": true, "systemEnabled": false}}))
    .await;
    let pull = read.1.smlot_pull().await.unwrap();
    assert!(pull.enabled && !pull.system_enabled);
    read.sent("GET /smlot-pull", Value::Null).await;

    let write = saved().await;
    write.1.save_smlot_pull(&json!({"a": 1})).await.unwrap();
    write.sent("PUT /smlot-pull", json!({"a": 1})).await;
}

#[tokio::test]
async fn check_number() {
    let summary = api(json!({"success": true, "data": {
        "thaiSharedGame": round(), "playTypes": [],
        "dashboardData": {"totalBetAmount": 40, "totalWinAmount": 0, "uniqueNumbersCount": 3},
        "betTotalsByPlayType": {"three_tod": 10, "three_front_back": 0, "run": 10},
        "agents": [{"id": "agent1", "username": "agent1"}], "selectedAgentId": null, "isAdmin": true
    }}))
    .await;
    let totals = summary
        .1
        .check_number_summary("r1", Some("agent1"))
        .await
        .unwrap();
    assert_eq!(totals.totals.total_bet_amount, dec("40"));
    assert_eq!(totals.bet_totals["run"], dec("10"));
    assert!(totals.is_admin && totals.agents[0].id == "agent1");
    summary
        .sent(
            "GET /check-number/r1?view=summary&agentId=agent1",
            Value::Null,
        )
        .await;

    let other = api(json!({"success": true, "data": [1]})).await;
    let view = CheckNumberView::UserPoys;
    let data = other
        .1
        .check_number("r1", &view, &[("agentId", "agent1")])
        .await
        .unwrap();
    assert_eq!(data, json!([1]));
    other
        .sent(
            "GET /check-number/r1?agentId=agent1&view=user-poys",
            Value::Null,
        )
        .await;

    let export = api(json!({"success": true, "data":
        {"exportData": [["ประเภท", "เลข"], ["3 ตัวบน", 123]], "fileName": "bets.xlsx"}}))
    .await;
    let what = CheckNumberExport {
        round_id: "r1".into(),
        play_type_id: Some(1),
        search_number: None,
        agent_id: None,
    };
    let table = export.1.export_check_number(&what).await.unwrap();
    assert_eq!(
        (table.rows.len(), table.file_name.as_str()),
        (2, "bets.xlsx")
    );
    export
        .sent(
            "POST /check-number/export",
            json!({"gameId": "r1", "playTypeId": 1}),
        )
        .await;
}

#[tokio::test]
async fn announcements() {
    let row = json!({"id": "announce_1", "name": "ปิด", "status": 1, "description": "<p>x</p>"});
    let list = api(json!({"success": true, "data":
        {"data": [row], "total": 1, "current_page": 1, "per_page": 5, "last_page": 1}}))
    .await;
    let query = AnnouncementsQuery {
        active: Some(false),
        ..Default::default()
    };
    assert!(list.1.announcements(&query).await.unwrap().items[0].active);
    list.sent("GET /announce?status=0", Value::Null).await;

    let input = AnnouncementInput {
        name: "ปิด".into(),
        active: true,
        description: "x".into(),
    };
    let body = json!({"name": "ปิด", "status": 1, "description": "x"});
    let create = api(json!({"success": true, "message": "ok", "data": row})).await;
    assert_eq!(
        create.1.create_announcement(&input).await.unwrap().id,
        "announce_1"
    );
    create.sent("POST /announce", body.clone()).await;

    let update = saved().await;
    update
        .1
        .update_announcement("announce_1", &input)
        .await
        .unwrap();
    update.sent("PUT /announce/announce_1", body).await;

    let read = saved().await;
    read.1.announcement("announce_1").await.unwrap();
    read.sent("GET /announce/announce_1", Value::Null).await;

    let delete = saved().await;
    delete.1.delete_announcement("announce_1").await.unwrap();
    delete
        .sent("DELETE /announce/announce_1", Value::Null)
        .await;
}

#[tokio::test]
async fn game_rules() {
    let rule = json!({
        "id": "legacy_game_rules_2", "lottery_room_id": 44, "market_id": "room_44", "game_id": 25,
        "lottery_type_id": 2, "title": "ลาว TV", "status": 1, "user_id": null,
        "updated_at": "2026-10-14 22:02:08", "content": "<p>กติกา</p>"
    });
    // A list, a single rule, or nothing.
    for (data, count) in [
        (json!([rule]), 1),
        (rule, 1),
        (json!([]), 0),
        (Value::Null, 0),
    ] {
        let api = api(json!({"success": true, "data": data})).await;
        let query = GameRulesQuery {
            room_id: Some(44),
            ..Default::default()
        };
        assert_eq!(api.1.game_rules(&query).await.unwrap().len(), count);
        api.sent("GET /game-rules?roomId=44", Value::Null).await;
    }

    let save = saved().await;
    save.1.save_game_rule(44, "x", true).await.unwrap();
    let body = json!({"lottery_room_id": 44, "content": "x", "status": 1});
    save.sent("POST /game-rules", body).await;

    let update = saved().await;
    update.1.update_game_rule("g1", "x", None).await.unwrap();
    update
        .sent("PUT /game-rules", json!({"id": "g1", "content": "x"}))
        .await;

    let delete = saved().await;
    delete.1.delete_game_rule("g1").await.unwrap();
    delete.sent("DELETE /game-rules?id=g1", Value::Null).await;

    let scheduler = api(json!({"any": 1})).await;
    assert_eq!(scheduler.1.scheduler(&[]).await.unwrap(), json!({"any": 1}));
    scheduler.sent("GET /scheduler", Value::Null).await;
}

#[tokio::test]
async fn games() {
    let list = api(json!({"success": true, "data": [{
        "game_id": 27, "lottery_room_id": null, "market_id": "game_27", "title": "หวยรัฐบาลไทย",
        "game_type": "normal", "status": 1, "image_url": null
    }]}))
    .await;
    let games = list
        .1
        .games(&MarketKind::Normal, Some("agent1"))
        .await
        .unwrap();
    assert!(games[0].active);
    list.sent(
        "GET /games?game_type=normal&agentUserId=agent1",
        Value::Null,
    )
    .await;

    let write = saved().await;
    write
        .1
        .set_game_active(&games[0], false, Some("agent1"))
        .await
        .unwrap();
    write
        .sent(
            "PUT /games",
            json!({
                "game_id": 27, "market_id": "game_27", "game_type": "normal",
                "title": "หวยรัฐบาลไทย", "status": 0, "agentUserId": "agent1"
            }),
        )
        .await;

    let types = api(json!({"success": true, "data": [
        {"id": null, "agent_id": null, "game_type": "yeekee", "status": 0}]}))
    .await;
    let found = types.1.game_types().await.unwrap();
    assert_eq!(
        (&found[0].game_type, found[0].active),
        (&MarketKind::Yeekee, false)
    );
    types.sent("GET /game-types", Value::Null).await;

    let save = saved().await;
    save.1.save_game_types(&json!({"a": 1})).await.unwrap();
    save.sent("PUT /game-types", json!({"a": 1})).await;
}

#[tokio::test]
async fn refusals_inside_a_success_status_are_errors() {
    let api = api(json!({"success": false, "message": "ไม่มีสิทธิ์"})).await;
    let Err(Error::Api(error)) = api.1.smlot_pull().await else {
        panic!("not an API error")
    };
    assert_eq!(error.message.as_deref(), Some("ไม่มีสิทธิ์"));
}
