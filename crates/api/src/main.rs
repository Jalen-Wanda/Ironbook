use ironbook_api::exchange::normalize_symbol;
use ironbook_api::feed::Feed;
use ironbook_api::{maker, router, AppState};
use std::sync::Arc;

#[tokio::main]
async fn main() {
    let addr = std::env::var("IRONBOOK_ADDR").unwrap_or_else(|_| "127.0.0.1:3000".to_string());
    let symbols_raw =
        std::env::var("IRONBOOK_SYMBOLS").unwrap_or_else(|_| "AAPL,MSFT,TSLA,NPN.JO".to_string());

    let state = Arc::new(AppState::default());
    let feed = Arc::new(Feed::from_env());

    println!("price source: {}", feed.describe());
    for raw in symbols_raw.split(',') {
        match normalize_symbol(raw) {
            Ok(symbol) => {
                println!("quoting {symbol}");
                tokio::spawn(maker::run(state.clone(), feed.clone(), symbol));
            }
            Err(_) => eprintln!("skipping invalid symbol {raw:?}"),
        }
    }

    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .unwrap_or_else(|e| panic!("cannot bind {addr}: {e}"));
    println!("open http://{addr} in your browser");

    axum::serve(listener, router(state))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .expect("server error");
}
