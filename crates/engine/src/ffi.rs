//! Raw declarations mirroring `engine/include/ironbook/c_api.h`.
//! Everything here is `unsafe`; use the wrapper in `lib.rs` instead.

#![allow(non_camel_case_types)]

#[repr(C)]
pub struct ob_book {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ob_trade {
    pub maker_id: u64,
    pub taker_id: u64,
    pub price: i64,
    pub qty: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ob_level {
    pub price: i64,
    pub qty: u64,
    pub orders: u32,
}

pub const OB_OK: i32 = 0;
pub const OB_DUPLICATE_ID: i32 = 1;
pub const OB_INVALID: i32 = 2;

extern "C" {
    pub fn ob_create() -> *mut ob_book;
    pub fn ob_destroy(book: *mut ob_book);
    pub fn ob_submit(
        book: *mut ob_book,
        id: u64,
        side: u8,
        order_type: u8,
        price: i64,
        qty: u64,
        remaining_out: *mut u64,
    ) -> i32;
    pub fn ob_cancel(book: *mut ob_book, id: u64) -> i32;
    pub fn ob_trade_count(book: *const ob_book) -> usize;
    pub fn ob_copy_trades(book: *const ob_book, out: *mut ob_trade, cap: usize) -> usize;
    pub fn ob_depth(book: *const ob_book, side: u8, out: *mut ob_level, cap: usize) -> usize;
    pub fn ob_order_count(book: *const ob_book) -> usize;
}
