/* C ABI over the C++ order book, so it can be consumed from Rust (or anything else).
 * No C++ exception ever crosses this boundary. */
#ifndef IRONBOOK_C_API_H
#define IRONBOOK_C_API_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct ob_book ob_book;

typedef struct {
    uint64_t maker_id;
    uint64_t taker_id;
    int64_t price;
    uint64_t qty;
} ob_trade;

typedef struct {
    int64_t price;
    uint64_t qty;
    uint32_t orders;
} ob_level;

enum {
    OB_OK = 0,
    OB_DUPLICATE_ID = 1,
    OB_INVALID = 2,
    OB_INTERNAL_ERROR = 3
};

/* side: 0 = buy, 1 = sell.  type: 0 = limit, 1 = market. */
ob_book* ob_create(void);
void ob_destroy(ob_book* book);

/* Returns an OB_* code. On OB_OK, *remaining_out is the unfilled quantity. */
int ob_submit(ob_book* book, uint64_t id, uint8_t side, uint8_t type, int64_t price,
              uint64_t qty, uint64_t* remaining_out);

/* Returns 1 if a resting order was cancelled, 0 otherwise. */
int ob_cancel(ob_book* book, uint64_t id);

/* Trades produced by the most recent ob_submit. Returns the number copied (<= cap). */
size_t ob_trade_count(const ob_book* book);
size_t ob_copy_trades(const ob_book* book, ob_trade* out, size_t cap);

/* Fills out[0..n) with price levels, best first. Returns n (<= cap). */
size_t ob_depth(const ob_book* book, uint8_t side, ob_level* out, size_t cap);

size_t ob_order_count(const ob_book* book);

#ifdef __cplusplus
}
#endif

#endif /* IRONBOOK_C_API_H */
