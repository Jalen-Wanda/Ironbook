// Dependency-free tests for the C++ core. Run with `make -C engine test`.
#include <cstdio>
#include <cstdlib>

#include "ironbook/orderbook.hpp"

using namespace ironbook;

#define CHECK(cond)                                                              \
    do {                                                                         \
        if (!(cond)) {                                                           \
            std::fprintf(stderr, "FAIL %s:%d  %s\n", __FILE__, __LINE__, #cond); \
            std::exit(1);                                                        \
        }                                                                        \
    } while (0)

static void resting_limit_orders_do_not_trade() {
    OrderBook b;
    CHECK(b.submit(1, Side::Buy, OrderType::Limit, 100, 10).remaining == 10);
    CHECK(b.submit(2, Side::Sell, OrderType::Limit, 101, 5).remaining == 5);
    CHECK(b.last_trades().empty());
    CHECK(b.best_bid() == 100);
    CHECK(b.best_ask() == 101);
    CHECK(b.order_count() == 2);
}

static void crossing_order_trades_at_maker_price() {
    OrderBook b;
    b.submit(1, Side::Sell, OrderType::Limit, 100, 10);
    auto r = b.submit(2, Side::Buy, OrderType::Limit, 105, 4);
    CHECK(r.status == Status::Ok && r.remaining == 0);
    CHECK(b.last_trades().size() == 1);
    CHECK(b.last_trades()[0].price == 100);  // maker's price, not the taker's limit
    CHECK(b.last_trades()[0].qty == 4);
    CHECK(b.last_trades()[0].maker_id == 1 && b.last_trades()[0].taker_id == 2);
    CHECK(b.depth(Side::Sell, 5)[0].qty == 6);
}

static void time_priority_within_a_level() {
    OrderBook b;
    b.submit(1, Side::Sell, OrderType::Limit, 100, 5);
    b.submit(2, Side::Sell, OrderType::Limit, 100, 5);
    b.submit(3, Side::Buy, OrderType::Limit, 100, 7);
    CHECK(b.last_trades().size() == 2);
    CHECK(b.last_trades()[0].maker_id == 1 && b.last_trades()[0].qty == 5);
    CHECK(b.last_trades()[1].maker_id == 2 && b.last_trades()[1].qty == 2);
}

static void price_priority_across_levels() {
    OrderBook b;
    b.submit(1, Side::Sell, OrderType::Limit, 102, 5);
    b.submit(2, Side::Sell, OrderType::Limit, 100, 5);
    b.submit(3, Side::Sell, OrderType::Limit, 101, 5);
    b.submit(4, Side::Buy, OrderType::Limit, 102, 12);
    CHECK(b.last_trades().size() == 3);
    CHECK(b.last_trades()[0].price == 100);
    CHECK(b.last_trades()[1].price == 101);
    CHECK(b.last_trades()[2].price == 102 && b.last_trades()[2].qty == 2);
}

static void partial_fill_rests_remainder() {
    OrderBook b;
    b.submit(1, Side::Sell, OrderType::Limit, 100, 3);
    auto r = b.submit(2, Side::Buy, OrderType::Limit, 100, 10);
    CHECK(r.remaining == 7);
    CHECK(b.best_bid() == 100);
    CHECK(!b.best_ask().has_value());
    CHECK(b.depth(Side::Buy, 5)[0].qty == 7);
}

static void market_order_sweeps_and_drops_remainder() {
    OrderBook b;
    b.submit(1, Side::Sell, OrderType::Limit, 100, 3);
    b.submit(2, Side::Sell, OrderType::Limit, 110, 3);
    auto r = b.submit(3, Side::Buy, OrderType::Market, 0, 10);
    CHECK(r.status == Status::Ok && r.remaining == 4);
    CHECK(b.last_trades().size() == 2);
    CHECK(b.order_count() == 0);  // market remainder never rests
}

static void cancel_removes_order_and_empty_level() {
    OrderBook b;
    b.submit(1, Side::Buy, OrderType::Limit, 100, 5);
    b.submit(2, Side::Buy, OrderType::Limit, 100, 5);
    CHECK(b.cancel(1));
    CHECK(b.depth(Side::Buy, 5)[0].qty == 5);
    CHECK(b.depth(Side::Buy, 5)[0].orders == 1);
    CHECK(b.cancel(2));
    CHECK(b.depth(Side::Buy, 5).empty());
    CHECK(!b.cancel(2));  // already gone
    CHECK(!b.cancel(999));
}

static void cancelled_order_does_not_trade() {
    OrderBook b;
    b.submit(1, Side::Sell, OrderType::Limit, 100, 5);
    b.cancel(1);
    auto r = b.submit(2, Side::Buy, OrderType::Limit, 100, 5);
    CHECK(r.remaining == 5);
    CHECK(b.last_trades().empty());
}

static void validation() {
    OrderBook b;
    CHECK(b.submit(1, Side::Buy, OrderType::Limit, 100, 0).status == Status::Invalid);
    CHECK(b.submit(1, Side::Buy, OrderType::Limit, 0, 5).status == Status::Invalid);
    CHECK(b.submit(1, Side::Buy, OrderType::Limit, -3, 5).status == Status::Invalid);
    CHECK(b.submit(1, Side::Buy, OrderType::Limit, 100, 5).status == Status::Ok);
    CHECK(b.submit(1, Side::Buy, OrderType::Limit, 99, 5).status == Status::DuplicateId);
}

static void depth_is_best_first_and_capped() {
    OrderBook b;
    b.submit(1, Side::Buy, OrderType::Limit, 98, 1);
    b.submit(2, Side::Buy, OrderType::Limit, 100, 1);
    b.submit(3, Side::Buy, OrderType::Limit, 99, 1);
    auto d = b.depth(Side::Buy, 2);
    CHECK(d.size() == 2);
    CHECK(d[0].price == 100 && d[1].price == 99);
}

int main() {
    resting_limit_orders_do_not_trade();
    crossing_order_trades_at_maker_price();
    time_priority_within_a_level();
    price_priority_across_levels();
    partial_fill_rests_remainder();
    market_order_sweeps_and_drops_remainder();
    cancel_removes_order_and_empty_level();
    cancelled_order_does_not_trade();
    validation();
    depth_is_best_first_and_capped();
    std::puts("all C++ tests passed");
    return 0;
}
