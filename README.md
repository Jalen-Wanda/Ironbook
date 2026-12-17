# IronBook

A paper-trading exchange. You get a web page where you can buy and sell real stocks with pretend money, at prices pulled from the real market. Behind it is an order-matching engine written in C++, wrapped in Rust, served over a REST API.

I built it to learn how an exchange actually matches orders, and how to make C++ and Rust work together.

```
 browser GUI  ──┐
 curl / scripts ┴─ HTTP ─▶ crates/api     Rust: axum server, accounts, price feed, market maker
                                │
                                ▼
                           crates/engine  Rust: safe wrapper around the C++ library
                                │  C ABI
                                ▼
                           engine/        C++17: the order book and matching logic
```

## What it does

- **Matches orders** with price-time priority: best price first, and the oldest order first at the same price. Limit and market orders, plus cancels.
- **Pulls real prices** (Yahoo Finance by default, or Finnhub with a free key) and keeps a simulated market maker quoting bids and asks around the real price. Your orders trade against those quotes. If the price source can't be reached, it falls back to a random walk and the UI says "simulated".
- **Tracks a paper account** per name: 100,000.00 starting cash, holdings, and open orders. Resting limit orders lock up cash (buys) or shares (sells), so you can't spend money twice or sell shares you don't own.
- **Web GUI** at `/`: markets list, live order book with depth bars, price chart, order ticket, your account, open orders and a trade tape.

What it is not: a way to trade real money. Real exchanges don't publish their full order books for free, so the book you see is the market maker's, not the real market's. The real part is the price it tracks.

## Run it

You need Rust and a C++ compiler (Visual Studio Build Tools on Windows, `g++`/`clang++` elsewhere).

```bash
cargo run --release -p ironbook-api
```

Then open http://127.0.0.1:3000.

Settings are environment variables. In PowerShell use `$env:NAME="value"` before running; in bash use `NAME=value cargo run ...`.

| Variable | Default | Meaning |
|---|---|---|
| `IRONBOOK_SYMBOLS` | `AAPL,MSFT,TSLA,NPN.JO` | Comma-separated tickers to quote. Yahoo symbols work, e.g. `SBK.JO` for the JSE. |
| `IRONBOOK_FEED` | `yahoo` | `yahoo`, `finnhub`, or `sim` (offline, simulated only). |
| `FINNHUB_API_KEY` | – | Needed for `finnhub`. Free tier covers US stocks. |
| `IRONBOOK_ADDR` | `127.0.0.1:3000` | Where to listen. |

JSE prices come quoted in cents, so the feed converts them to rand.

## API

Prices are integer **ticks** (1 tick = 0.01 of the currency), so `15000` means 150.00. This avoids floating-point rounding in money maths.

| Method | Path | |
|---|---|---|
| `GET` | `/` | the web GUI |
| `POST` | `/orders` | place an order |
| `DELETE` | `/orders/{symbol}/{id}?account=name` | cancel a resting order |
| `GET` | `/books/{symbol}?levels=10` | order book depth and spread |
| `GET` | `/trades/{symbol}?limit=50` | recent trades, newest first |
| `GET` | `/markets` | all symbols with reference and last prices |
| `GET` | `/history/{symbol}` | recent reference prices (for the chart) |
| `GET` | `/accounts/{name}` | cash, holdings, open orders |

```bash
curl -X POST localhost:3000/orders -H 'content-type: application/json' \
  -d '{"account":"demo","symbol":"AAPL","side":"buy","type":"market","quantity":10}'
```

Fields: `account` (optional, default `demo`), `symbol`, `side` (`buy`/`sell`), `type` (`limit`/`market`), `price` (ticks, limit only), `quantity`. Errors come back as `{"error": "..."}`.

## Tests

```bash
make -C engine test        # C++ tests with AddressSanitizer + UBSan (Linux/Mac)
cargo test --workspace     # Rust: wrapper, ledger, price parsing, HTTP API
cargo run --release -p ironbook-engine --example bench
```

The engine benchmark does around 3 million orders per second on one core in a release build (it measures the matching only, not HTTP).

## How the pieces work

**Matching (C++).** Each side of the book is an ordered `std::map` from price to a FIFO `std::list` of orders. An incoming order walks the opposite side from the best price while it crosses, trading at the resting order's price. A hash map from order id to list position makes cancels cheap. Nothing throws across the C boundary.

**Wrapper (Rust).** `OrderBook` owns the raw pointer and frees it in `Drop`. It is `Send` but not `Sync`, because the C++ side has no locking.

**Ledger (Rust, `exchange.rs`).** All the money rules live here, behind one mutex, as plain synchronous code, which keeps them easy to test. Every trade moves cash and shares between the two accounts. Reservations are made at the order's limit price and released as it fills, so a buyer who gets a better price than their limit isn't charged extra.

## Known limitations

- Everything is in memory. Restarting clears accounts and trades.
- No login. Anyone who can reach the server can use any account name, so keep it on localhost.
- One lock covers all symbols. Fine here, but it would be the first thing to change for real load.
- The Yahoo endpoint is unofficial and can change or rate-limit. Finnhub is the supported alternative.
- Only limit and market orders; no stop orders or time-in-force options.

## Ideas for later

- WebSocket push instead of the page polling every second
- Persist trades and accounts (SQLite)
- Stop and IOC orders
- Property-based tests comparing the book against a simple reference implementation

MIT licensed.
