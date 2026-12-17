//! HTTP layer. All the trading rules live in `exchange`; this file only turns
//! requests into calls on it and results back into JSON.

pub mod exchange;
pub mod feed;
pub mod maker;

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{Html, IntoResponse, Response},
    routing::{delete, get, post},
    Json, Router,
};
use exchange::{
    AccountView, BookView, Exchange, HistoryPoint, MarketView, Placed, Reject, TradeRecord,
};
use ironbook_engine::{OrderType, Side, SubmitError};
use serde::Deserialize;
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct AppState {
    pub exchange: Mutex<Exchange>,
}

// ---------- request bodies ----------

#[derive(Deserialize)]
struct NewOrder {
    /// Which paper account is trading. Defaults to "demo".
    account: Option<String>,
    symbol: String,
    side: SideDto,
    #[serde(rename = "type")]
    order_type: TypeDto,
    /// Integer ticks (1 tick = 0.01). Required for limit orders.
    price: Option<i64>,
    quantity: u64,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum SideDto {
    Buy,
    Sell,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum TypeDto {
    Limit,
    Market,
}

#[derive(Deserialize)]
struct DepthQuery {
    levels: Option<usize>,
}

#[derive(Deserialize)]
struct TradesQuery {
    limit: Option<usize>,
}

#[derive(Deserialize)]
struct CancelQuery {
    account: Option<String>,
}

// ---------- errors ----------

struct ApiError(StatusCode, String);

impl From<Reject> for ApiError {
    fn from(r: Reject) -> Self {
        let status = match &r {
            Reject::NotFound => StatusCode::NOT_FOUND,
            Reject::Engine(SubmitError::Invalid) => StatusCode::BAD_REQUEST,
            Reject::Engine(_) => StatusCode::INTERNAL_SERVER_ERROR,
            _ => StatusCode::BAD_REQUEST,
        };
        ApiError(status, r.message())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({ "error": self.1 }))).into_response()
    }
}

// ---------- handlers ----------

async fn index() -> Html<&'static str> {
    Html(include_str!("web/index.html"))
}

async fn health() -> &'static str {
    "ok"
}

async fn place_order(
    State(state): State<Arc<AppState>>,
    Json(req): Json<NewOrder>,
) -> Result<(StatusCode, Json<Placed>), ApiError> {
    let side = match req.side {
        SideDto::Buy => Side::Buy,
        SideDto::Sell => Side::Sell,
    };
    let kind = match req.order_type {
        TypeDto::Limit => OrderType::Limit,
        TypeDto::Market => OrderType::Market,
    };
    let account = req.account.as_deref().unwrap_or("demo");

    let placed = state.exchange.lock().unwrap().place_order(
        account,
        &req.symbol,
        side,
        kind,
        req.price,
        req.quantity,
    )?;
    Ok((StatusCode::CREATED, Json(placed)))
}

async fn cancel_order(
    State(state): State<Arc<AppState>>,
    Path((symbol, id)): Path<(String, u64)>,
    Query(q): Query<CancelQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    state
        .exchange
        .lock()
        .unwrap()
        .cancel(&symbol, id, q.account.as_deref())?;
    Ok(Json(
        serde_json::json!({ "order_id": id, "status": "cancelled" }),
    ))
}

async fn get_book(
    State(state): State<Arc<AppState>>,
    Path(symbol): Path<String>,
    Query(q): Query<DepthQuery>,
) -> Result<Json<BookView>, ApiError> {
    let levels = q.levels.unwrap_or(10).clamp(1, 100);
    Ok(Json(
        state.exchange.lock().unwrap().book_view(&symbol, levels)?,
    ))
}

async fn get_trades(
    State(state): State<Arc<AppState>>,
    Path(symbol): Path<String>,
    Query(q): Query<TradesQuery>,
) -> Result<Json<Vec<TradeRecord>>, ApiError> {
    let limit = q.limit.unwrap_or(50).clamp(1, 1000);
    Ok(Json(
        state
            .exchange
            .lock()
            .unwrap()
            .recent_trades(&symbol, limit)?,
    ))
}

async fn get_markets(State(state): State<Arc<AppState>>) -> Json<Vec<MarketView>> {
    Json(state.exchange.lock().unwrap().markets())
}

async fn get_history(
    State(state): State<Arc<AppState>>,
    Path(symbol): Path<String>,
) -> Result<Json<Vec<HistoryPoint>>, ApiError> {
    Ok(Json(state.exchange.lock().unwrap().history(&symbol)?))
}

async fn get_account(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
) -> Result<Json<AccountView>, ApiError> {
    Ok(Json(state.exchange.lock().unwrap().account_view(&name)?))
}

pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/health", get(health))
        .route("/orders", post(place_order))
        .route("/orders/{symbol}/{id}", delete(cancel_order))
        .route("/books/{symbol}", get(get_book))
        .route("/trades/{symbol}", get(get_trades))
        .route("/markets", get(get_markets))
        .route("/history/{symbol}", get(get_history))
        .route("/accounts/{name}", get(get_account))
        .with_state(state)
}
