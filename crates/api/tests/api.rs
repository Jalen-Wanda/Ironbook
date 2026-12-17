use axum::{
    body::Body,
    http::{Method, Request, StatusCode},
    Router,
};
use http_body_util::BodyExt;
use ironbook_api::{router, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

/// A fresh app, plus the state so a test can hand an account some shares.
fn app() -> (Router, Arc<AppState>) {
    let state = Arc::new(AppState::default());
    (router(state.clone()), state)
}

async fn call(app: &Router, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    let body = match body {
        Some(v) => {
            req = req.header("content-type", "application/json");
            Body::from(v.to_string())
        }
        None => Body::empty(),
    };
    let res = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, json)
}

fn order(who: &str, symbol: &str, side: &str, price: i64, qty: u64) -> Value {
    json!({ "account": who, "symbol": symbol, "side": side, "type": "limit", "price": price, "quantity": qty })
}

fn give(state: &AppState, who: &str, symbol: &str, qty: i64) {
    state.exchange.lock().unwrap().grant(who, symbol, qty);
}

#[tokio::test]
async fn limit_orders_rest_then_cross() {
    let (app, state) = app();
    give(&state, "alice", "AAPL", 10);

    let (s, v) = call(
        &app,
        Method::POST,
        "/orders",
        Some(order("alice", "aapl", "sell", 15000, 10)),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(v["status"], "resting");
    let maker = v["order_id"].as_u64().unwrap();

    let (s, v) = call(
        &app,
        Method::POST,
        "/orders",
        Some(order("bob", "AAPL", "buy", 15100, 4)),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(v["status"], "filled");
    assert_eq!(v["trades"][0]["price"], 15000); // maker's price
    assert_eq!(v["trades"][0]["maker_order_id"], maker);

    let (_, book) = call(&app, Method::GET, "/books/AAPL", None).await;
    assert_eq!(book["asks"][0]["quantity"], 6);
    assert_eq!(book["best_ask"], 15000);

    let (_, trades) = call(&app, Method::GET, "/trades/AAPL", None).await;
    assert_eq!(trades.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn accounts_reflect_trades() {
    let (app, state) = app();
    give(&state, "alice", "AAPL", 10);
    call(
        &app,
        Method::POST,
        "/orders",
        Some(order("alice", "AAPL", "sell", 15000, 10)),
    )
    .await;
    call(
        &app,
        Method::POST,
        "/orders",
        Some(order("bob", "AAPL", "buy", 15000, 4)),
    )
    .await;

    let (s, bob) = call(&app, Method::GET, "/accounts/bob", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(bob["cash"], 10_000_000 - 4 * 15_000);
    assert_eq!(bob["positions"][0]["symbol"], "AAPL");
    assert_eq!(bob["positions"][0]["quantity"], 4);

    // an account nobody has used yet still reads as a fresh one
    let (s, fresh) = call(&app, Method::GET, "/accounts/newcomer", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(fresh["cash"], 10_000_000);
}

#[tokio::test]
async fn spread_is_reported() {
    let (app, state) = app();
    give(&state, "alice", "JSE", 5);
    call(
        &app,
        Method::POST,
        "/orders",
        Some(order("bob", "JSE", "buy", 9900, 5)),
    )
    .await;
    call(
        &app,
        Method::POST,
        "/orders",
        Some(order("alice", "JSE", "sell", 10100, 5)),
    )
    .await;
    let (_, book) = call(&app, Method::GET, "/books/JSE", None).await;
    assert_eq!(book["spread"], 200);
}

#[tokio::test]
async fn market_order_with_no_liquidity_expires() {
    let (app, _) = app();
    // a market buy with nothing to buy costs nothing, so funds aren't the issue
    let req =
        json!({ "account": "bob", "symbol": "X", "side": "buy", "type": "market", "quantity": 5 });
    let (s, v) = call(&app, Method::POST, "/orders", Some(req)).await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(v["status"], "expired");
    assert_eq!(v["filled"], 0);
}

#[tokio::test]
async fn cancel_flow_and_ownership() {
    let (app, _) = app();
    let (_, v) = call(
        &app,
        Method::POST,
        "/orders",
        Some(order("bob", "BTC", "buy", 100, 5)),
    )
    .await;
    let id = v["order_id"].as_u64().unwrap();

    let (s, _) = call(
        &app,
        Method::DELETE,
        &format!("/orders/BTC/{id}?account=mallory"),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let (s, _) = call(
        &app,
        Method::DELETE,
        &format!("/orders/BTC/{id}?account=bob"),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = call(
        &app,
        Method::DELETE,
        &format!("/orders/BTC/{id}?account=bob"),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // cancelling gave the reserved cash back
    let (_, bob) = call(&app, Method::GET, "/accounts/bob", None).await;
    assert_eq!(bob["reserved_cash"], 0);
}

#[tokio::test]
async fn money_rules_are_enforced() {
    let (app, _) = app();

    // can't sell what you don't own
    let (s, v) = call(
        &app,
        Method::POST,
        "/orders",
        Some(order("bob", "AAPL", "sell", 100, 1)),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(v["error"].as_str().unwrap().contains("shares"));

    // can't spend more than you have
    let (s, v) = call(
        &app,
        Method::POST,
        "/orders",
        Some(order("bob", "AAPL", "buy", 10_000_001, 1)),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(v["error"].as_str().unwrap().contains("cash"));
}

#[tokio::test]
async fn validation_errors() {
    let (app, _) = app();

    let (s, _) = call(
        &app,
        Method::POST,
        "/orders",
        Some(order("bob", "AAPL", "buy", 0, 5)),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let (s, _) = call(
        &app,
        Method::POST,
        "/orders",
        Some(order("bob", "AAPL", "buy", 100, 0)),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let (s, _) = call(
        &app,
        Method::POST,
        "/orders",
        Some(order("bob", "bad symbol!", "buy", 100, 1)),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let (s, _) = call(
        &app,
        Method::POST,
        "/orders",
        Some(order("market-maker", "AAPL", "buy", 100, 1)),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let (s, _) = call(&app, Method::GET, "/books/NOPE", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn symbols_with_dots_work_and_books_are_isolated() {
    let (app, state) = app();
    give(&state, "alice", "NPN.JO", 5);
    call(
        &app,
        Method::POST,
        "/orders",
        Some(order("alice", "npn.jo", "sell", 330_000, 5)),
    )
    .await;
    let (_, v) = call(
        &app,
        Method::POST,
        "/orders",
        Some(order("bob", "AAPL", "buy", 330_000, 5)),
    )
    .await;
    assert_eq!(v["status"], "resting"); // different book, no trade
    let (s, book) = call(&app, Method::GET, "/books/NPN.JO", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(book["best_ask"], 330_000);
}

#[tokio::test]
async fn the_gui_is_served_at_the_root() {
    let (app, _) = app();
    let res = app
        .clone()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    assert!(String::from_utf8_lossy(&bytes).contains("IRONBOOK"));
}

#[tokio::test]
async fn markets_list_shows_symbols_that_have_books() {
    let (app, _) = app();
    call(
        &app,
        Method::POST,
        "/orders",
        Some(order("bob", "MSFT", "buy", 100, 1)),
    )
    .await;
    let (s, v) = call(&app, Method::GET, "/markets", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v[0]["symbol"], "MSFT");
}
