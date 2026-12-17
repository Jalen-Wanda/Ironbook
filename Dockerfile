FROM rust:1 AS build
WORKDIR /src
COPY . .
RUN cargo build --release -p ironbook-api

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends libstdc++6 ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/target/release/ironbook-api /usr/local/bin/ironbook-api
ENV IRONBOOK_ADDR=0.0.0.0:3000
EXPOSE 3000
CMD ["ironbook-api"]
