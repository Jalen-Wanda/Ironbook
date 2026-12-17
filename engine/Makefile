CXX      ?= g++
CXXFLAGS ?= -std=c++17 -O2 -Wall -Wextra -Wpedantic -fsanitize=address,undefined
INCLUDES := -Iinclude

build/test_orderbook: src/orderbook.cpp tests/test_orderbook.cpp include/ironbook/orderbook.hpp
	@mkdir -p build
	$(CXX) $(CXXFLAGS) $(INCLUDES) src/orderbook.cpp tests/test_orderbook.cpp -o $@

.PHONY: test clean
test: build/test_orderbook
	./build/test_orderbook

clean:
	rm -rf build
