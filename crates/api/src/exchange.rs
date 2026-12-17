//! Exchange state: one C++ order book per symbol plus a paper-trading ledger.
//!
//! Everything in here is plain synchronous code behind one lock (see lib.rs),
//! which keeps the money logic easy to reason about and easy to unit test.
//!
//! Units: prices are integer "ticks" (1 tick = 1/100 of the quote currency),
//! quantities are whole shares.

use ironbook_engine::{Level, OrderBook, OrderType, Side, SubmitError, Trade};
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::time::{SystemTime, UNIX_EPOCH};

/// Every new paper account starts with 100,000.00.
pub const START_CASH: i64 = 10_000_000;
/// The built-in liquidity provider. Clients can't trade as this account.
pub const MAKER_ACCOUNT: &str = "market-maker";

pub const MAX_QTY: u64 = 10_000_000;
pub const MAX_PRICE: i64 = 10_000_000_000;
const MAX_ACCOUNTS: usize = 1000;
const MAX_RECENT_TRADES: usize = 1000;
const MAX_HISTORY: usize = 300;
const QUOTE_LEVELS: i64 = 8;

#[derive(Debug, PartialEq)]
pub enum Reject {
    BadSymbol,
    BadAccount,
    BadOrder(&'static str),
    InsufficientFunds,
    InsufficientShares,
    NotFound,
    Engine(SubmitError),
}

impl Reject {
    pub fn message(&self) -> String {
        match self {
            Reject::BadSymbol => {
                "symbol must be 1-15 characters: letters, digits, '.' or '-'".into()
            }
            Reject::BadAccount => {
                "account must be 1-32 characters: letters, digits, '-' or '_'".into()
            }
            Reject::BadOrder(why) => (*why).into(),
            Reject::InsufficientFunds => "not enough available cash for this order".into(),
            Reject::InsufficientShares => "not enough available shares to sell".into(),
            Reject::NotFound => {
                "order not found (never existed, already filled, or already cancelled)".into()
            }
            Reject::Engine(e) => e.to_string(),
        }
    }
}

pub fn normalize_symbol(raw: &str) -> Result<String, Reject> {
    let s = raw.trim().to_ascii_uppercase();
    let ok = !s.is_empty()
        && s.len() <= 15
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    if ok {
        Ok(s)
    } else {
        Err(Reject::BadSymbol)
    }
}

pub fn normalize_account(raw: &str) -> Result<String, Reject> {
    let s = raw.trim().to_ascii_lowercase();
    let ok = !s.is_empty()
        && s.len() <= 32
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok && s != MAKER_ACCOUNT {
        Ok(s)
    } else {
        Err(Reject::BadAccount)
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------- ledger

struct Account {
    cash: i64,
    reserved_cash: i64,
    positions: HashMap<String, i64>,
    reserved_shares: HashMap<String, i64>,
    /// The market maker may go short and never runs out of cash.
    unlimited: bool,
}

impl Account {
    fn new(unlimited: bool) -> Self {
        Account {
            cash: if unlimited { 0 } else { START_CASH },
            reserved_cash: 0,
            positions: HashMap::new(),
            reserved_shares: HashMap::new(),
            unlimited,
        }
    }

    fn available_cash(&self) -> i64 {
        self.cash - self.reserved_cash
    }

    fn available_shares(&self, symbol: &str) -> i64 {
        let held = self.positions.get(symbol).copied().unwrap_or(0);
        let reserved = self.reserved_shares.get(symbol).copied().unwrap_or(0);
        held - reserved
    }
}

/// A live order as the ledger sees it (resting, or being matched right now).
struct OpenOrder {
    account: String,
    symbol: String,
    side: Side,
    limit: i64, // 0 for market orders
    remaining: u64,
    /// Limit orders from normal accounts lock up cash (buys) or shares (sells).
    reserves: bool,
}

#[derive(Clone)]
pub struct Reference {
    pub price: i64,
    pub prev_close: Option<i64>,
    pub currency: String,
    /// "live" or "simulated"
    pub source: &'static str,
}

struct MarketData {
    book: OrderBook,
    trades: VecDeque<TradeRecord>,
    last_price: Option<i64>,
    reference: Option<Reference>,
    history: VecDeque<(u64, i64)>,
}

impl MarketData {
    fn new() -> Self {
        MarketData {
            book: OrderBook::new(),
            trades: VecDeque::new(),
            last_price: None,
            reference: None,
            history: VecDeque::new(),
        }
    }
}

// ----------------------------------------------------------- view types

#[derive(Serialize, Clone)]
pub struct TradeRecord {
    pub symbol: String,
    pub maker_order_id: u64,
    pub taker_order_id: u64,
    pub price: i64,
    pub quantity: u64,
    pub time_ms: u64,
}

#[derive(Serialize)]
pub struct Placed {
    pub order_id: u64,
    /// filled | partially_filled | resting | expired
    pub status: &'static str,
    pub filled: u64,
    pub remaining: u64,
    pub trades: Vec<TradeRecord>,
}

#[derive(Serialize)]
pub struct LevelView {
    pub price: i64,
    pub quantity: u64,
    pub orders: u32,
}

#[derive(Serialize)]
pub struct BookView {
    pub symbol: String,
    pub bids: Vec<LevelView>,
    pub asks: Vec<LevelView>,
    pub best_bid: Option<i64>,
    pub best_ask: Option<i64>,
    pub spread: Option<i64>,
}

#[derive(Serialize)]
pub struct MarketView {
    pub symbol: String,
    pub source: Option<&'static str>,
    pub currency: Option<String>,
    pub reference_price: Option<i64>,
    pub prev_close: Option<i64>,
    pub last_price: Option<i64>,
    pub best_bid: Option<i64>,
    pub best_ask: Option<i64>,
}

#[derive(Serialize)]
pub struct PositionView {
    pub symbol: String,
    pub quantity: i64,
}

#[derive(Serialize)]
pub struct OpenOrderView {
    pub order_id: u64,
    pub symbol: String,
    pub side: &'static str,
    pub price: i64,
    pub remaining: u64,
}

#[derive(Serialize)]
pub struct AccountView {
    pub account: String,
    pub starting_cash: i64,
    pub cash: i64,
    pub reserved_cash: i64,
    pub available_cash: i64,
    pub positions: Vec<PositionView>,
    pub open_orders: Vec<OpenOrderView>,
}

#[derive(Serialize)]
pub struct HistoryPoint {
    pub time_ms: u64,
    pub price: i64,
}

// -------------------------------------------------------------- exchange

pub struct Exchange {
    markets: HashMap<String, MarketData>,
    accounts: HashMap<String, Account>,
    open: HashMap<u64, OpenOrder>,
    next_id: u64,
}

impl Default for Exchange {
    fn default() -> Self {
        let mut accounts = HashMap::new();
        accounts.insert(MAKER_ACCOUNT.to_string(), Account::new(true));
        Exchange {
            markets: HashMap::new(),
            accounts,
            open: HashMap::new(),
            next_id: 0,
        }
    }
}

impl Exchange {
    /// Public entry point for client orders.
    pub fn place_order(
        &mut self,
        account: &str,
        symbol: &str,
        side: Side,
        kind: OrderType,
        price: Option<i64>,
        qty: u64,
    ) -> Result<Placed, Reject> {
        let account = normalize_account(account)?;
        let symbol = normalize_symbol(symbol)?;
        self.submit_order(account, symbol, side, kind, price, qty)
    }

    fn submit_order(
        &mut self,
        account: String,
        symbol: String,
        side: Side,
        kind: OrderType,
        price: Option<i64>,
        qty: u64,
    ) -> Result<Placed, Reject> {
        if qty == 0 || qty > MAX_QTY {
            return Err(Reject::BadOrder(
                "quantity must be between 1 and 10,000,000",
            ));
        }
        let limit = match kind {
            OrderType::Limit => match price {
                Some(p) if p > 0 && p <= MAX_PRICE => p,
                _ => {
                    return Err(Reject::BadOrder(
                        "limit orders need a positive integer price (in ticks)",
                    ))
                }
            },
            OrderType::Market => 0,
        };

        if !self.accounts.contains_key(&account) {
            if self.accounts.len() >= MAX_ACCOUNTS {
                return Err(Reject::BadAccount);
            }
            self.accounts.insert(account.clone(), Account::new(false));
        }
        let unlimited = self.accounts[&account].unlimited;

        // Can they afford it / do they own it?
        if !unlimited {
            match side {
                Side::Buy => {
                    let need = match kind {
                        OrderType::Limit => limit * qty as i64,
                        OrderType::Market => self.market_buy_cost(&symbol, qty),
                    };
                    if need > self.accounts[&account].available_cash() {
                        return Err(Reject::InsufficientFunds);
                    }
                }
                Side::Sell => {
                    if qty as i64 > self.accounts[&account].available_shares(&symbol) {
                        return Err(Reject::InsufficientShares);
                    }
                }
            }
        }

        self.next_id += 1;
        let id = self.next_id;
        let order = OpenOrder {
            account: account.clone(),
            symbol: symbol.clone(),
            side,
            limit,
            remaining: qty,
            reserves: !unlimited && kind == OrderType::Limit,
        };
        self.reserve(&order);
        self.open.insert(id, order);

        let result = {
            let market = self
                .markets
                .entry(symbol.clone())
                .or_insert_with(MarketData::new);
            market.book.submit(id, side, kind, limit, qty)
        };
        let submission = match result {
            Ok(s) => s,
            Err(e) => {
                // Nothing happened on the book, so undo the bookkeeping.
                if let Some(order) = self.open.remove(&id) {
                    self.release(&order);
                }
                return Err(Reject::Engine(e));
            }
        };

        let records: Vec<TradeRecord> = submission
            .trades
            .iter()
            .map(|t| trade_record(&symbol, t))
            .collect();
        if let Some(market) = self.markets.get_mut(&symbol) {
            for r in &records {
                market.last_price = Some(r.price);
                market.trades.push_back(r.clone());
                if market.trades.len() > MAX_RECENT_TRADES {
                    market.trades.pop_front();
                }
            }
        }
        for t in &submission.trades {
            self.apply_fill(t.maker_id, t.price, t.qty);
            self.apply_fill(t.taker_id, t.price, t.qty);
        }
        if kind == OrderType::Market {
            // The engine drops a market order's unfilled part; so do we.
            self.open.remove(&id);
        }

        let filled = qty - submission.remaining;
        let status = match (kind, submission.remaining, filled) {
            (_, 0, _) => "filled",
            (OrderType::Market, _, _) => "expired",
            (OrderType::Limit, _, 0) => "resting",
            (OrderType::Limit, _, _) => "partially_filled",
        };
        Ok(Placed {
            order_id: id,
            status,
            filled,
            remaining: submission.remaining,
            trades: records,
        })
    }

    /// Cancel a client's resting order. If `account` is given it must own it.
    pub fn cancel(&mut self, symbol: &str, id: u64, account: Option<&str>) -> Result<(), Reject> {
        let symbol = normalize_symbol(symbol)?;
        let owner = match account {
            Some(a) => Some(normalize_account(a)?),
            None => None,
        };
        match self.open.get(&id) {
            Some(o)
                if o.symbol == symbol
                    && owner.as_ref().is_none_or(|a| *a == o.account)
                    && o.account != MAKER_ACCOUNT =>
            {
                if self.cancel_open(id) {
                    Ok(())
                } else {
                    Err(Reject::NotFound)
                }
            }
            _ => Err(Reject::NotFound),
        }
    }

    fn cancel_open(&mut self, id: u64) -> bool {
        let Some(order) = self.open.get(&id) else {
            return false;
        };
        let cancelled = self
            .markets
            .get_mut(&order.symbol)
            .is_some_and(|m| m.book.cancel(id));
        if cancelled {
            if let Some(order) = self.open.remove(&id) {
                self.release(&order);
            }
        }
        cancelled
    }

    /// Lock up cash or shares for a resting limit order.
    fn reserve(&mut self, o: &OpenOrder) {
        if !o.reserves {
            return;
        }
        let Some(acct) = self.accounts.get_mut(&o.account) else {
            return;
        };
        match o.side {
            Side::Buy => acct.reserved_cash += o.limit * o.remaining as i64,
            Side::Sell => {
                *acct.reserved_shares.entry(o.symbol.clone()).or_default() += o.remaining as i64
            }
        }
    }

    /// Give back whatever `reserve` locked for the unfilled part of an order.
    fn release(&mut self, o: &OpenOrder) {
        if !o.reserves {
            return;
        }
        let Some(acct) = self.accounts.get_mut(&o.account) else {
            return;
        };
        match o.side {
            Side::Buy => acct.reserved_cash -= o.limit * o.remaining as i64,
            Side::Sell => {
                *acct.reserved_shares.entry(o.symbol.clone()).or_default() -= o.remaining as i64
            }
        }
    }

    /// Move money and shares for one side of a trade.
    fn apply_fill(&mut self, id: u64, price: i64, qty: u64) {
        let Some(order) = self.open.get_mut(&id) else {
            return;
        };
        order.remaining -= qty;
        let done = order.remaining == 0;
        let (account, symbol, side, limit, reserves) = (
            order.account.clone(),
            order.symbol.clone(),
            order.side,
            order.limit,
            order.reserves,
        );
        let q = qty as i64;
        if let Some(acct) = self.accounts.get_mut(&account) {
            match side {
                Side::Buy => {
                    acct.cash -= price * q;
                    *acct.positions.entry(symbol).or_default() += q;
                    if reserves {
                        // The reservation was made at the limit price, even
                        // when the fill got a better one.
                        acct.reserved_cash -= limit * q;
                    }
                }
                Side::Sell => {
                    acct.cash += price * q;
                    *acct.positions.entry(symbol.clone()).or_default() -= q;
                    if reserves {
                        *acct.reserved_shares.entry(symbol).or_default() -= q;
                    }
                }
            }
        }
        if done {
            self.open.remove(&id);
        }
    }

    /// What a market buy of `qty` would cost right now, walking the asks.
    fn market_buy_cost(&self, symbol: &str, qty: u64) -> i64 {
        let Some(market) = self.markets.get(symbol) else {
            return 0;
        };
        let mut left = qty;
        let mut cost = 0i64;
        for level in market.book.depth(Side::Sell, 500) {
            if left == 0 {
                break;
            }
            let take = left.min(level.qty);
            cost += level.price * take as i64;
            left -= take;
        }
        cost
    }

    /// Hand an account some shares (used to seed tests and demos).
    pub fn grant(&mut self, account: &str, symbol: &str, qty: i64) {
        let acct = self
            .accounts
            .entry(account.to_string())
            .or_insert_with(|| Account::new(false));
        *acct.positions.entry(symbol.to_string()).or_default() += qty;
    }

    // ----------------------------------------------------- market maker

    pub fn set_reference(&mut self, symbol: &str, reference: Reference) {
        let market = self
            .markets
            .entry(symbol.to_string())
            .or_insert_with(MarketData::new);
        market.history.push_back((now_ms(), reference.price));
        if market.history.len() > MAX_HISTORY {
            market.history.pop_front();
        }
        market.reference = Some(reference);
    }

    /// Replace the maker's quotes with a fresh ladder around the reference price.
    pub fn requote(&mut self, symbol: &str) {
        let Some(mid) = self
            .markets
            .get(symbol)
            .and_then(|m| m.reference.as_ref())
            .map(|r| r.price)
        else {
            return;
        };

        let stale: Vec<u64> = self
            .open
            .iter()
            .filter(|(_, o)| o.account == MAKER_ACCOUNT && o.symbol == symbol)
            .map(|(id, _)| *id)
            .collect();
        for id in stale {
            self.cancel_open(id);
        }

        for level in 1..=QUOTE_LEVELS {
            // 6, 12, 18 ... basis points away from the reference price
            let offset = (mid * 6 * level / 10_000).max(level);
            let qty = 100 * (level as u64 + 1);
            let sym = symbol.to_string();
            if mid - offset > 0 {
                let _ = self.submit_order(
                    MAKER_ACCOUNT.into(),
                    sym.clone(),
                    Side::Buy,
                    OrderType::Limit,
                    Some(mid - offset),
                    qty,
                );
            }
            let _ = self.submit_order(
                MAKER_ACCOUNT.into(),
                sym,
                Side::Sell,
                OrderType::Limit,
                Some(mid + offset),
                qty,
            );
        }
    }

    // -------------------------------------------------------------- views

    pub fn book_view(&self, symbol: &str, levels: usize) -> Result<BookView, Reject> {
        let symbol = normalize_symbol(symbol)?;
        let market = self.markets.get(&symbol).ok_or(Reject::NotFound)?;
        let to_view = |ls: Vec<Level>| -> Vec<LevelView> {
            ls.into_iter()
                .map(|l| LevelView {
                    price: l.price,
                    quantity: l.qty,
                    orders: l.orders,
                })
                .collect()
        };
        let best_bid = market.book.best_bid();
        let best_ask = market.book.best_ask();
        Ok(BookView {
            symbol,
            bids: to_view(market.book.depth(Side::Buy, levels)),
            asks: to_view(market.book.depth(Side::Sell, levels)),
            best_bid,
            best_ask,
            spread: best_bid.zip(best_ask).map(|(b, a)| a - b),
        })
    }

    pub fn recent_trades(&self, symbol: &str, limit: usize) -> Result<Vec<TradeRecord>, Reject> {
        let symbol = normalize_symbol(symbol)?;
        let market = self.markets.get(&symbol).ok_or(Reject::NotFound)?;
        Ok(market.trades.iter().rev().take(limit).cloned().collect())
    }

    pub fn history(&self, symbol: &str) -> Result<Vec<HistoryPoint>, Reject> {
        let symbol = normalize_symbol(symbol)?;
        let market = self.markets.get(&symbol).ok_or(Reject::NotFound)?;
        Ok(market
            .history
            .iter()
            .map(|&(time_ms, price)| HistoryPoint { time_ms, price })
            .collect())
    }

    pub fn markets(&self) -> Vec<MarketView> {
        let mut out: Vec<MarketView> = self
            .markets
            .iter()
            .map(|(symbol, m)| MarketView {
                symbol: symbol.clone(),
                source: m.reference.as_ref().map(|r| r.source),
                currency: m.reference.as_ref().map(|r| r.currency.clone()),
                reference_price: m.reference.as_ref().map(|r| r.price),
                prev_close: m.reference.as_ref().and_then(|r| r.prev_close),
                last_price: m.last_price,
                best_bid: m.book.best_bid(),
                best_ask: m.book.best_ask(),
            })
            .collect();
        out.sort_by(|a, b| a.symbol.cmp(&b.symbol));
        out
    }

    pub fn account_view(&self, name: &str) -> Result<AccountView, Reject> {
        let name = normalize_account(name)?;
        let fresh;
        let acct = match self.accounts.get(&name) {
            Some(a) => a,
            None => {
                fresh = Account::new(false);
                &fresh
            }
        };

        let mut positions: Vec<PositionView> = acct
            .positions
            .iter()
            .filter(|(_, q)| **q != 0)
            .map(|(s, q)| PositionView {
                symbol: s.clone(),
                quantity: *q,
            })
            .collect();
        positions.sort_by(|a, b| a.symbol.cmp(&b.symbol));

        let mut open_orders: Vec<OpenOrderView> = self
            .open
            .iter()
            .filter(|(_, o)| o.account == name)
            .map(|(id, o)| OpenOrderView {
                order_id: *id,
                symbol: o.symbol.clone(),
                side: if o.side == Side::Buy { "buy" } else { "sell" },
                price: o.limit,
                remaining: o.remaining,
            })
            .collect();
        open_orders.sort_by_key(|o| o.order_id);

        Ok(AccountView {
            account: name,
            starting_cash: START_CASH,
            cash: acct.cash,
            reserved_cash: acct.reserved_cash,
            available_cash: acct.available_cash(),
            positions,
            open_orders,
        })
    }
}

fn trade_record(symbol: &str, t: &Trade) -> TradeRecord {
    TradeRecord {
        symbol: symbol.to_string(),
        maker_order_id: t.maker_id,
        taker_order_id: t.taker_id,
        price: t.price,
        quantity: t.qty,
        time_ms: now_ms(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limit(
        ex: &mut Exchange,
        who: &str,
        side: Side,
        price: i64,
        qty: u64,
    ) -> Result<Placed, Reject> {
        ex.place_order(who, "AAPL", side, OrderType::Limit, Some(price), qty)
    }

    fn view(ex: &Exchange, who: &str) -> AccountView {
        ex.account_view(who).unwrap()
    }

    fn shares(ex: &Exchange, who: &str) -> i64 {
        view(ex, who)
            .positions
            .iter()
            .find(|p| p.symbol == "AAPL")
            .map_or(0, |p| p.quantity)
    }

    #[test]
    fn a_trade_moves_cash_and_shares() {
        let mut ex = Exchange::default();
        ex.grant("alice", "AAPL", 10);
        limit(&mut ex, "alice", Side::Sell, 15_000, 10).unwrap();
        let r = limit(&mut ex, "bob", Side::Buy, 15_000, 4).unwrap();
        assert_eq!(r.status, "filled");

        assert_eq!(view(&ex, "bob").cash, START_CASH - 4 * 15_000);
        assert_eq!(shares(&ex, "bob"), 4);
        assert_eq!(view(&ex, "alice").cash, START_CASH + 4 * 15_000);
        assert_eq!(shares(&ex, "alice"), 6);
        // alice still has 6 shares locked up in her resting sell
        assert_eq!(
            ex.account_view("alice").unwrap().open_orders[0].remaining,
            6
        );
    }

    #[test]
    fn buyer_gets_price_improvement_and_reservation_is_released() {
        let mut ex = Exchange::default();
        ex.grant("alice", "AAPL", 5);
        limit(&mut ex, "alice", Side::Sell, 10_000, 5).unwrap();
        // bid 105.00 but the ask is 100.00: trades at 100.00
        limit(&mut ex, "bob", Side::Buy, 10_500, 5).unwrap();

        let bob = view(&ex, "bob");
        assert_eq!(bob.cash, START_CASH - 5 * 10_000);
        assert_eq!(bob.reserved_cash, 0);
        assert!(bob.open_orders.is_empty());
    }

    #[test]
    fn resting_buy_reserves_cash_and_cancel_returns_it() {
        let mut ex = Exchange::default();
        let id = limit(&mut ex, "bob", Side::Buy, 10_000, 10)
            .unwrap()
            .order_id;
        assert_eq!(view(&ex, "bob").reserved_cash, 100_000);
        assert_eq!(view(&ex, "bob").available_cash, START_CASH - 100_000);

        ex.cancel("AAPL", id, Some("bob")).unwrap();
        assert_eq!(view(&ex, "bob").reserved_cash, 0);
        assert_eq!(ex.cancel("AAPL", id, Some("bob")), Err(Reject::NotFound));
    }

    #[test]
    fn cannot_spend_more_than_you_have() {
        let mut ex = Exchange::default();
        // 100,000.00 cash; this order would cost 100,000.01
        assert_eq!(
            limit(&mut ex, "bob", Side::Buy, 10_000_001, 1).map(|_| ()),
            Err(Reject::InsufficientFunds)
        );
        // reservations count against the same pot
        limit(&mut ex, "bob", Side::Buy, 9_000_000, 1).unwrap();
        assert_eq!(
            limit(&mut ex, "bob", Side::Buy, 2_000_000, 1).map(|_| ()),
            Err(Reject::InsufficientFunds)
        );
    }

    #[test]
    fn cannot_sell_shares_you_do_not_own_or_already_offered() {
        let mut ex = Exchange::default();
        assert_eq!(
            limit(&mut ex, "alice", Side::Sell, 100, 1).map(|_| ()),
            Err(Reject::InsufficientShares)
        );
        ex.grant("alice", "AAPL", 5);
        limit(&mut ex, "alice", Side::Sell, 100, 5).unwrap();
        assert_eq!(
            limit(&mut ex, "alice", Side::Sell, 100, 1).map(|_| ()),
            Err(Reject::InsufficientShares)
        );
    }

    #[test]
    fn market_buy_is_checked_against_the_real_book() {
        let mut ex = Exchange::default();
        ex.grant("alice", "AAPL", 10);
        limit(&mut ex, "alice", Side::Sell, 6_000_000, 10).unwrap(); // 60,000.00 each
        let too_much = ex.place_order("bob", "AAPL", Side::Buy, OrderType::Market, None, 2);
        assert_eq!(too_much.map(|_| ()), Err(Reject::InsufficientFunds));
        let ok = ex
            .place_order("bob", "AAPL", Side::Buy, OrderType::Market, None, 1)
            .unwrap();
        assert_eq!(ok.status, "filled");
        assert_eq!(view(&ex, "bob").cash, START_CASH - 6_000_000);
    }

    #[test]
    fn cannot_cancel_someone_elses_order() {
        let mut ex = Exchange::default();
        let id = limit(&mut ex, "bob", Side::Buy, 100, 1).unwrap().order_id;
        assert_eq!(
            ex.cancel("AAPL", id, Some("mallory")),
            Err(Reject::NotFound)
        );
        assert!(ex.cancel("AAPL", id, Some("bob")).is_ok());
    }

    #[test]
    fn clients_cannot_use_the_maker_account() {
        let mut ex = Exchange::default();
        assert_eq!(
            limit(&mut ex, MAKER_ACCOUNT, Side::Buy, 100, 1).map(|_| ()),
            Err(Reject::BadAccount)
        );
    }

    #[test]
    fn maker_quotes_both_sides_and_requote_replaces_them() {
        let mut ex = Exchange::default();
        let reference = |price| Reference {
            price,
            prev_close: None,
            currency: "USD".into(),
            source: "simulated",
        };
        ex.set_reference("AAPL", reference(19_000));
        ex.requote("AAPL");
        let book = ex.book_view("AAPL", 20).unwrap();
        assert_eq!(book.bids.len(), QUOTE_LEVELS as usize);
        assert_eq!(book.asks.len(), QUOTE_LEVELS as usize);
        assert!(book.best_bid.unwrap() < 19_000 && book.best_ask.unwrap() > 19_000);

        ex.set_reference("AAPL", reference(20_000));
        ex.requote("AAPL");
        let book = ex.book_view("AAPL", 20).unwrap();
        assert_eq!(book.bids.len(), QUOTE_LEVELS as usize); // old quotes are gone
        assert!(book.best_bid.unwrap() < 20_000 && book.best_ask.unwrap() > 20_000);
    }

    #[test]
    fn buying_from_the_maker_works_end_to_end() {
        let mut ex = Exchange::default();
        ex.set_reference(
            "AAPL",
            Reference {
                price: 19_000,
                prev_close: None,
                currency: "USD".into(),
                source: "simulated",
            },
        );
        ex.requote("AAPL");
        let r = ex
            .place_order("bob", "AAPL", Side::Buy, OrderType::Market, None, 50)
            .unwrap();
        assert_eq!(r.status, "filled");
        assert_eq!(shares(&ex, "bob"), 50);
        assert!(view(&ex, "bob").cash < START_CASH);
        // and then sell them back
        let r = ex
            .place_order("bob", "AAPL", Side::Sell, OrderType::Market, None, 50)
            .unwrap();
        assert_eq!(r.status, "filled");
        assert_eq!(shares(&ex, "bob"), 0);
    }
}
