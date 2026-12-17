#include "ironbook/orderbook.hpp"

#include <algorithm>
#include <iterator>

namespace ironbook {

template <class BookSide>
void OrderBook::match(BookSide& opposite, Order& taker, bool is_market) {
    while (taker.qty > 0 && !opposite.empty()) {
        auto level_it = opposite.begin();
        const std::int64_t px = level_it->first;

        if (!is_market) {
            const bool crosses = taker.side == Side::Buy ? px <= taker.price : px >= taker.price;
            if (!crosses) break;
        }

        PriceLevel& level = level_it->second;
        while (taker.qty > 0 && !level.orders.empty()) {
            Order& maker = level.orders.front();
            const std::uint64_t q = std::min(taker.qty, maker.qty);
            maker.qty -= q;
            taker.qty -= q;
            level.total -= q;
            trades_.push_back(Trade{maker.id, taker.id, px, q});

            if (maker.qty == 0) {
                index_.erase(maker.id);
                level.orders.pop_front();
            }
        }
        if (level.orders.empty()) opposite.erase(level_it);
    }
}

template <class BookSide>
void OrderBook::rest(BookSide& side, const Order& order) {
    PriceLevel& level = side[order.price];
    level.orders.push_back(order);
    level.total += order.qty;
    index_[order.id] = Locator{order.side, order.price, std::prev(level.orders.end())};
}

template <class BookSide>
void OrderBook::erase_from(BookSide& side, const Locator& loc) {
    auto level_it = side.find(loc.price);
    level_it->second.total -= loc.it->qty;
    level_it->second.orders.erase(loc.it);
    if (level_it->second.orders.empty()) side.erase(level_it);
}

template <class BookSide>
std::vector<Level> OrderBook::snapshot(const BookSide& side, std::size_t max_levels) {
    std::vector<Level> out;
    out.reserve(std::min(max_levels, side.size()));
    for (const auto& [price, level] : side) {
        if (out.size() == max_levels) break;
        out.push_back(Level{price, level.total, static_cast<std::uint32_t>(level.orders.size())});
    }
    return out;
}

SubmitResult OrderBook::submit(std::uint64_t id, Side side, OrderType type, std::int64_t price,
                               std::uint64_t qty) {
    trades_.clear();

    const bool is_market = type == OrderType::Market;
    if (qty == 0 || (!is_market && price <= 0)) return {Status::Invalid, qty};
    if (index_.count(id) != 0) return {Status::DuplicateId, qty};

    Order taker{id, side, is_market ? 0 : price, qty};

    if (side == Side::Buy) {
        match(asks_, taker, is_market);
        if (!is_market && taker.qty > 0) rest(bids_, taker);
    } else {
        match(bids_, taker, is_market);
        if (!is_market && taker.qty > 0) rest(asks_, taker);
    }
    return {Status::Ok, taker.qty};
}

bool OrderBook::cancel(std::uint64_t id) {
    auto it = index_.find(id);
    if (it == index_.end()) return false;
    const Locator loc = it->second;
    index_.erase(it);
    if (loc.side == Side::Buy) {
        erase_from(bids_, loc);
    } else {
        erase_from(asks_, loc);
    }
    return true;
}

std::vector<Level> OrderBook::depth(Side side, std::size_t max_levels) const {
    return side == Side::Buy ? snapshot(bids_, max_levels) : snapshot(asks_, max_levels);
}

std::optional<std::int64_t> OrderBook::best_bid() const {
    if (bids_.empty()) return std::nullopt;
    return bids_.begin()->first;
}

std::optional<std::int64_t> OrderBook::best_ask() const {
    if (asks_.empty()) return std::nullopt;
    return asks_.begin()->first;
}

}  // namespace ironbook
