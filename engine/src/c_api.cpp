#include "ironbook/c_api.h"

#include <algorithm>
#include <exception>
#include <new>

#include "ironbook/orderbook.hpp"

struct ob_book {
    ironbook::OrderBook book;
};

extern "C" {

ob_book* ob_create(void) {
    try {
        return new ob_book();
    } catch (...) {
        return nullptr;
    }
}

void ob_destroy(ob_book* book) { delete book; }

int ob_submit(ob_book* book, uint64_t id, uint8_t side, uint8_t type, int64_t price,
              uint64_t qty, uint64_t* remaining_out) {
    if (book == nullptr || side > 1 || type > 1) return OB_INVALID;
    try {
        const auto result =
            book->book.submit(id, static_cast<ironbook::Side>(side),
                              static_cast<ironbook::OrderType>(type), price, qty);
        if (remaining_out != nullptr) *remaining_out = result.remaining;
        return static_cast<int>(result.status);
    } catch (...) {
        return OB_INTERNAL_ERROR;
    }
}

int ob_cancel(ob_book* book, uint64_t id) {
    if (book == nullptr) return 0;
    try {
        return book->book.cancel(id) ? 1 : 0;
    } catch (...) {
        return 0;
    }
}

size_t ob_trade_count(const ob_book* book) {
    return book == nullptr ? 0 : book->book.last_trades().size();
}

size_t ob_copy_trades(const ob_book* book, ob_trade* out, size_t cap) {
    if (book == nullptr || out == nullptr) return 0;
    const auto& trades = book->book.last_trades();
    const size_t n = std::min(cap, trades.size());
    for (size_t i = 0; i < n; ++i) {
        out[i] = ob_trade{trades[i].maker_id, trades[i].taker_id, trades[i].price, trades[i].qty};
    }
    return n;
}

size_t ob_depth(const ob_book* book, uint8_t side, ob_level* out, size_t cap) {
    if (book == nullptr || out == nullptr || side > 1) return 0;
    try {
        const auto levels = book->book.depth(static_cast<ironbook::Side>(side), cap);
        for (size_t i = 0; i < levels.size(); ++i) {
            out[i] = ob_level{levels[i].price, levels[i].qty, levels[i].orders};
        }
        return levels.size();
    } catch (...) {
        return 0;
    }
}

size_t ob_order_count(const ob_book* book) {
    return book == nullptr ? 0 : book->book.order_count();
}

}  // extern "C"
