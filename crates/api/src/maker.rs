//! Background task that keeps each symbol's book populated.
//!
//! Real exchanges get their liquidity from many participants. We only have
//! one user, so a simple market maker stands in: every few seconds it reads a
//! reference price and re-quotes a ladder of bids and asks around it. Your
//! paper orders trade against those quotes.

use crate::exchange::Reference;
use crate::feed::Feed;
use crate::AppState;
use std::sync::Arc;
use std::time::Duration;

const REQUOTE_EVERY: Duration = Duration::from_secs(3);

pub fn to_ticks(price: f64) -> i64 {
    (price * 100.0).round() as i64
}

pub async fn run(state: Arc<AppState>, feed: Arc<Feed>, symbol: String) {
    loop {
        let reading = feed.quote(&symbol).await; // no lock held while waiting on the network

        let price = to_ticks(reading.price);
        if price > 0 {
            let mut exchange = state.exchange.lock().unwrap();
            exchange.set_reference(
                &symbol,
                Reference {
                    price,
                    prev_close: reading.prev_close.map(to_ticks),
                    currency: reading.currency,
                    source: reading.source,
                },
            );
            exchange.requote(&symbol);
        }

        tokio::time::sleep(REQUOTE_EVERY).await;
    }
}
