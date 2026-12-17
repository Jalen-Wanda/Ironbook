//! Safe Rust wrapper around the C++ limit order book.
//!
//! The matching logic lives in C++ (`engine/`); this crate owns the raw
//! pointer, upholds the FFI invariants, and exposes an ordinary Rust API.
//!
//! Prices are integer ticks (e.g. cents), quantities are integer units.

mod ffi;

use std::ptr::NonNull;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Buy = 0,
    Sell = 1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderType {
    Limit = 0,
    Market = 1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trade {
    pub maker_id: u64,
    pub taker_id: u64,
    pub price: i64,
    pub qty: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Level {
    pub price: i64,
    pub qty: u64,
    pub orders: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubmitError {
    /// An order with this id is already resting on the book.
    DuplicateId,
    /// Zero quantity, or a limit order with a non-positive price.
    Invalid,
    /// The C++ side reported an unexpected failure (e.g. out of memory).
    Internal,
}

impl std::fmt::Display for SubmitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            SubmitError::DuplicateId => "duplicate order id",
            SubmitError::Invalid => "invalid order",
            SubmitError::Internal => "internal engine error",
        })
    }
}

impl std::error::Error for SubmitError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Submission {
    /// Quantity that was not filled. Limit orders rest this; market orders drop it.
    pub remaining: u64,
    pub trades: Vec<Trade>,
}

/// One limit order book (one instrument).
pub struct OrderBook {
    ptr: NonNull<ffi::ob_book>,
}

// SAFETY: the C++ book has no thread affinity or shared global state, so it
// may move between threads. It is deliberately NOT `Sync`: mutation goes
// through `&mut self` and the C++ side has no internal locking.
unsafe impl Send for OrderBook {}

impl OrderBook {
    pub fn new() -> Self {
        // SAFETY: ob_create has no preconditions.
        let ptr = unsafe { ffi::ob_create() };
        Self {
            ptr: NonNull::new(ptr).expect("ob_create failed (out of memory)"),
        }
    }

    pub fn submit(
        &mut self,
        id: u64,
        side: Side,
        order_type: OrderType,
        price: i64,
        qty: u64,
    ) -> Result<Submission, SubmitError> {
        let mut remaining = 0u64;
        // SAFETY: ptr is valid for the life of `self`; `remaining` outlives the call.
        let code = unsafe {
            ffi::ob_submit(
                self.ptr.as_ptr(),
                id,
                side as u8,
                order_type as u8,
                price,
                qty,
                &mut remaining,
            )
        };
        match code {
            ffi::OB_OK => Ok(Submission {
                remaining,
                trades: self.last_trades(),
            }),
            ffi::OB_DUPLICATE_ID => Err(SubmitError::DuplicateId),
            ffi::OB_INVALID => Err(SubmitError::Invalid),
            _ => Err(SubmitError::Internal),
        }
    }

    /// Cancel a resting order. Returns `false` if it is not on the book.
    pub fn cancel(&mut self, id: u64) -> bool {
        // SAFETY: ptr is valid for the life of `self`.
        unsafe { ffi::ob_cancel(self.ptr.as_ptr(), id) == 1 }
    }

    /// Up to `max_levels` price levels, best price first.
    pub fn depth(&self, side: Side, max_levels: usize) -> Vec<Level> {
        let mut buf = vec![ffi::ob_level::default(); max_levels];
        // SAFETY: `buf` has room for `max_levels` entries and C++ never writes more.
        let n =
            unsafe { ffi::ob_depth(self.ptr.as_ptr(), side as u8, buf.as_mut_ptr(), buf.len()) };
        buf.truncate(n);
        buf.into_iter()
            .map(|l| Level {
                price: l.price,
                qty: l.qty,
                orders: l.orders,
            })
            .collect()
    }

    pub fn best_bid(&self) -> Option<i64> {
        self.depth(Side::Buy, 1).first().map(|l| l.price)
    }

    pub fn best_ask(&self) -> Option<i64> {
        self.depth(Side::Sell, 1).first().map(|l| l.price)
    }

    /// Number of resting orders.
    pub fn len(&self) -> usize {
        // SAFETY: ptr is valid for the life of `self`.
        unsafe { ffi::ob_order_count(self.ptr.as_ptr()) }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn last_trades(&self) -> Vec<Trade> {
        // SAFETY: ptr is valid; the buffer is sized from ob_trade_count.
        unsafe {
            let n = ffi::ob_trade_count(self.ptr.as_ptr());
            let mut buf = vec![ffi::ob_trade::default(); n];
            let copied = ffi::ob_copy_trades(self.ptr.as_ptr(), buf.as_mut_ptr(), n);
            buf.truncate(copied);
            buf.into_iter()
                .map(|t| Trade {
                    maker_id: t.maker_id,
                    taker_id: t.taker_id,
                    price: t.price,
                    qty: t.qty,
                })
                .collect()
        }
    }
}

impl Default for OrderBook {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for OrderBook {
    fn drop(&mut self) {
        // SAFETY: ptr came from ob_create and is destroyed exactly once.
        unsafe { ffi::ob_destroy(self.ptr.as_ptr()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossing_orders_trade_at_maker_price() {
        let mut book = OrderBook::new();
        book.submit(1, Side::Sell, OrderType::Limit, 100, 10)
            .unwrap();
        let s = book.submit(2, Side::Buy, OrderType::Limit, 105, 4).unwrap();
        assert_eq!(s.remaining, 0);
        assert_eq!(
            s.trades,
            vec![Trade {
                maker_id: 1,
                taker_id: 2,
                price: 100,
                qty: 4
            }]
        );
        assert_eq!(book.depth(Side::Sell, 5)[0].qty, 6);
    }

    #[test]
    fn errors_map_to_rust_enum() {
        let mut book = OrderBook::new();
        assert_eq!(
            book.submit(1, Side::Buy, OrderType::Limit, 100, 0)
                .unwrap_err(),
            SubmitError::Invalid
        );
        book.submit(1, Side::Buy, OrderType::Limit, 100, 5).unwrap();
        assert_eq!(
            book.submit(1, Side::Buy, OrderType::Limit, 99, 5)
                .unwrap_err(),
            SubmitError::DuplicateId
        );
    }

    #[test]
    fn cancel_and_depth() {
        let mut book = OrderBook::new();
        book.submit(1, Side::Buy, OrderType::Limit, 100, 5).unwrap();
        book.submit(2, Side::Buy, OrderType::Limit, 101, 5).unwrap();
        assert_eq!(book.best_bid(), Some(101));
        assert!(book.cancel(2));
        assert!(!book.cancel(2));
        assert_eq!(book.best_bid(), Some(100));
        assert_eq!(book.len(), 1);
    }

    #[test]
    fn market_order_remainder_is_dropped() {
        let mut book = OrderBook::new();
        book.submit(1, Side::Sell, OrderType::Limit, 100, 3)
            .unwrap();
        let s = book.submit(2, Side::Buy, OrderType::Market, 0, 10).unwrap();
        assert_eq!(s.remaining, 7);
        assert!(book.is_empty());
    }

    #[test]
    fn book_can_move_across_threads() {
        let mut book = OrderBook::new();
        book.submit(1, Side::Buy, OrderType::Limit, 100, 5).unwrap();
        let handle = std::thread::spawn(move || book.best_bid());
        assert_eq!(handle.join().unwrap(), Some(100));
    }
}
