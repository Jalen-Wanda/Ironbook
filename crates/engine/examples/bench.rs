//! Throughput benchmark: `cargo run --release -p ironbook-engine --example bench`

use ironbook_engine::{OrderBook, OrderType, Side};
use std::time::Instant;

/// Tiny xorshift RNG so the benchmark needs no dependencies.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

fn main() {
    const N: u64 = 1_000_000;
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut book = OrderBook::new();
    let mut trades = 0usize;

    let start = Instant::now();
    for id in 1..=N {
        let side = if rng.next() & 1 == 0 {
            Side::Buy
        } else {
            Side::Sell
        };
        // Prices cluster around 10_000 ticks so orders frequently cross.
        let price = 10_000 + (rng.next() % 200) as i64 - 100;
        let qty = 1 + rng.next() % 100;
        let result = book.submit(id, side, OrderType::Limit, price, qty).unwrap();
        trades += result.trades.len();
        // Occasionally cancel an older order.
        if id % 5 == 0 {
            book.cancel(id - 3);
        }
    }
    let elapsed = start.elapsed();

    println!("orders submitted : {N}");
    println!("trades executed  : {trades}");
    println!("resting orders   : {}", book.len());
    println!("elapsed          : {elapsed:.2?}");
    println!(
        "throughput       : {:.0} orders/sec",
        N as f64 / elapsed.as_secs_f64()
    );
}
