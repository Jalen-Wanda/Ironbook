// IronBook core: a price-time priority limit order book.
//
// Prices are integer ticks (e.g. cents) and quantities are integer units, so
// matching never touches floating point.
#pragma once

#include <cstddef>
#include <cstdint>
#include <functional>
#include <list>
#include <map>
#include <optional>
#include <unordered_map>
#include <vector>

namespace ironbook {

enum class Side : std::uint8_t { Buy = 0, Sell = 1 };
enum class OrderType : std::uint8_t { Limit = 0, Market = 1 };
enum class Status : int { Ok = 0, DuplicateId = 1, Invalid = 2 };

struct Order {
    std::uint64_t id;
    Side side;
    std::int64_t price;
    std::uint64_t qty;  // remaining quantity
};

struct Trade {
    std::uint64_t maker_id;  // the resting order
    std::uint64_t taker_id;  // the incoming order
    std::int64_t price;      // always the maker's price
    std::uint64_t qty;
};

struct Level {
    std::int64_t price;
    std::uint64_t qty;
    std::uint32_t orders;
};

struct SubmitResult {
    Status status;
    std::uint64_t remaining;  // quantity not filled. Limit orders rest it, market orders drop it.
};

class OrderBook {
public:
    // Submit an order. Matches against the opposite side first (price-time
    // priority); any limit remainder rests on the book. Trades produced are
    // available from last_trades() until the next submit().
    SubmitResult submit(std::uint64_t id, Side side, OrderType type, std::int64_t price,
                        std::uint64_t qty);

    // Cancel a resting order. Returns false if the id is not resting.
    bool cancel(std::uint64_t id);

    // Up to max_levels price levels, best price first.
    std::vector<Level> depth(Side side, std::size_t max_levels) const;

    const std::vector<Trade>& last_trades() const { return trades_; }
    std::size_t order_count() const { return index_.size(); }
    std::optional<std::int64_t> best_bid() const;
    std::optional<std::int64_t> best_ask() const;

private:
    struct PriceLevel {
        std::list<Order> orders;  // FIFO within a price level
        std::uint64_t total = 0;
    };
    using Bids = std::map<std::int64_t, PriceLevel, std::greater<std::int64_t>>;
    using Asks = std::map<std::int64_t, PriceLevel, std::less<std::int64_t>>;

    struct Locator {
        Side side;
        std::int64_t price;
        std::list<Order>::iterator it;
    };

    template <class BookSide>
    void match(BookSide& opposite, Order& taker, bool is_market);
    template <class BookSide>
    void rest(BookSide& side, const Order& order);
    template <class BookSide>
    static void erase_from(BookSide& side, const Locator& loc);
    template <class BookSide>
    static std::vector<Level> snapshot(const BookSide& side, std::size_t max_levels);

    Bids bids_;
    Asks asks_;
    std::unordered_map<std::uint64_t, Locator> index_;  // resting orders only
    std::vector<Trade> trades_;
};

}  // namespace ironbook
