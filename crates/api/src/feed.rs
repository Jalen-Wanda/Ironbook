//! Where reference prices come from.
//!
//! The market maker quotes around a "reference price". That price comes from
//! a real data provider when one is reachable; if the request fails (offline,
//! rate limited, bad symbol) we fall back to a small random walk starting from
//! the last real price, and label it "simulated" so the UI can say so.
//!
//! IRONBOOK_FEED = yahoo (default) | finnhub | sim
//! FINNHUB_API_KEY is required for finnhub (free key at finnhub.io).

use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const CACHE_TTL: Duration = Duration::from_secs(15);

#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    /// In whole currency units, e.g. 189.84
    pub price: f64,
    pub prev_close: Option<f64>,
    pub currency: String,
    /// "live" or "simulated"
    pub source: &'static str,
}

enum Provider {
    Yahoo,
    Finnhub(String),
    Simulated,
}

pub struct Feed {
    provider: Provider,
    http: reqwest::Client,
    cache: Mutex<HashMap<String, (Instant, Reading)>>,
    /// last known price per symbol, used to keep the random walk continuous
    walk: Mutex<HashMap<String, f64>>,
    warned: Mutex<HashSet<String>>,
    rng: Mutex<u64>,
}

impl Feed {
    pub fn from_env() -> Self {
        let name = std::env::var("IRONBOOK_FEED").unwrap_or_else(|_| "yahoo".into());
        let provider = match name.to_ascii_lowercase().as_str() {
            "sim" | "simulated" => Provider::Simulated,
            "finnhub" => match std::env::var("FINNHUB_API_KEY") {
                Ok(key) if !key.is_empty() => Provider::Finnhub(key),
                _ => {
                    eprintln!(
                        "IRONBOOK_FEED=finnhub needs FINNHUB_API_KEY; using simulated prices"
                    );
                    Provider::Simulated
                }
            },
            _ => Provider::Yahoo,
        };
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(6))
            .user_agent("Mozilla/5.0 (compatible; ironbook paper trader)")
            .build()
            .expect("could not build http client");
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(1)
            | 1;
        Feed {
            provider,
            http,
            cache: Mutex::new(HashMap::new()),
            walk: Mutex::new(HashMap::new()),
            warned: Mutex::new(HashSet::new()),
            rng: Mutex::new(seed),
        }
    }

    pub fn describe(&self) -> &'static str {
        match self.provider {
            Provider::Yahoo => "Yahoo Finance (with simulated fallback)",
            Provider::Finnhub(_) => "Finnhub (with simulated fallback)",
            Provider::Simulated => "simulated prices only",
        }
    }

    pub async fn quote(&self, symbol: &str) -> Reading {
        if let Some((at, reading)) = self.cache.lock().unwrap().get(symbol) {
            if at.elapsed() < CACHE_TTL {
                return reading.clone();
            }
        }

        let fetched = match &self.provider {
            Provider::Simulated => None,
            Provider::Yahoo => Some(self.fetch_yahoo(symbol).await),
            Provider::Finnhub(key) => Some(self.fetch_finnhub(symbol, key).await),
        };

        match fetched {
            Some(Ok(reading)) => {
                self.walk
                    .lock()
                    .unwrap()
                    .insert(symbol.to_string(), reading.price);
                self.warned.lock().unwrap().remove(symbol);
                self.cache
                    .lock()
                    .unwrap()
                    .insert(symbol.to_string(), (Instant::now(), reading.clone()));
                reading
            }
            Some(Err(e)) => {
                if self.warned.lock().unwrap().insert(symbol.to_string()) {
                    eprintln!("price feed failed for {symbol} ({e}); using simulated prices");
                }
                self.simulate(symbol)
            }
            None => self.simulate(symbol),
        }
    }

    async fn fetch_yahoo(&self, symbol: &str) -> Result<Reading, String> {
        let url = format!(
            "https://query1.finance.yahoo.com/v8/finance/chart/{symbol}?range=1d&interval=1d"
        );
        let body = self.get_text(&url).await?;
        parse_yahoo(&body)
    }

    async fn fetch_finnhub(&self, symbol: &str, key: &str) -> Result<Reading, String> {
        let url = format!("https://finnhub.io/api/v1/quote?symbol={symbol}&token={key}");
        let body = self.get_text(&url).await?;
        parse_finnhub(&body)
    }

    async fn get_text(&self, url: &str) -> Result<String, String> {
        let resp = self.http.get(url).send().await.map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status()));
        }
        resp.text().await.map_err(|e| e.to_string())
    }

    /// Random walk: roughly +-0.06% per step.
    fn simulate(&self, symbol: &str) -> Reading {
        let step = self.next_unit() * 0.0006;
        let mut walk = self.walk.lock().unwrap();
        let last = walk
            .get(symbol)
            .copied()
            .unwrap_or_else(|| seed_price(symbol));
        let price = (last * (1.0 + step)).max(0.01);
        walk.insert(symbol.to_string(), price);
        Reading {
            price,
            prev_close: Some(seed_price(symbol)),
            currency: default_currency(symbol).to_string(),
            source: "simulated",
        }
    }

    /// Uniform in [-1, 1) from a small xorshift generator.
    fn next_unit(&self) -> f64 {
        let mut s = self.rng.lock().unwrap();
        *s ^= *s << 13;
        *s ^= *s >> 7;
        *s ^= *s << 17;
        (*s >> 11) as f64 / (1u64 << 52) as f64 - 1.0
    }
}

fn seed_price(symbol: &str) -> f64 {
    match symbol {
        "AAPL" => 190.0,
        "MSFT" => 420.0,
        "TSLA" => 250.0,
        "NVDA" => 130.0,
        "NPN.JO" => 3300.0,
        "SBK.JO" => 210.0,
        _ => 100.0,
    }
}

fn default_currency(symbol: &str) -> &'static str {
    if symbol.ends_with(".JO") {
        "ZAR"
    } else {
        "USD"
    }
}

/// Some exchanges quote in a sub-unit (JSE in cents, LSE in pence).
/// Convert those to the main unit so prices read naturally.
/// Returns the factor to multiply prices by, and the currency to display.
fn unit_scale(currency: &str) -> (f64, String) {
    match currency {
        "ZAc" | "ZAC" => (0.01, "ZAR".into()),
        "GBp" | "GBX" => (0.01, "GBP".into()),
        other => (1.0, other.to_string()),
    }
}

// ------------------------------------------------------------ parsers

#[derive(Deserialize)]
struct YahooRoot {
    chart: YahooChart,
}

#[derive(Deserialize)]
struct YahooChart {
    result: Option<Vec<YahooResult>>,
    error: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct YahooResult {
    meta: YahooMeta,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct YahooMeta {
    currency: Option<String>,
    regular_market_price: Option<f64>,
    chart_previous_close: Option<f64>,
    previous_close: Option<f64>,
}

pub fn parse_yahoo(body: &str) -> Result<Reading, String> {
    let root: YahooRoot = serde_json::from_str(body).map_err(|e| format!("bad json: {e}"))?;
    if let Some(err) = root.chart.error.filter(|e| !e.is_null()) {
        return Err(format!("provider error: {err}"));
    }
    let meta = root
        .chart
        .result
        .and_then(|mut r| {
            if r.is_empty() {
                None
            } else {
                Some(r.remove(0))
            }
        })
        .ok_or("no result for symbol")?
        .meta;
    let price = meta
        .regular_market_price
        .filter(|p| *p > 0.0)
        .ok_or("no price in response")?;
    let raw_currency = meta.currency.unwrap_or_else(|| "USD".into());
    let prev = meta.chart_previous_close.or(meta.previous_close);

    let (scale, currency) = unit_scale(&raw_currency);
    Ok(Reading {
        price: price * scale,
        prev_close: prev.map(|p| p * scale),
        currency,
        source: "live",
    })
}

#[derive(Deserialize)]
struct FinnhubQuote {
    /// current price
    c: f64,
    /// previous close
    pc: Option<f64>,
}

pub fn parse_finnhub(body: &str) -> Result<Reading, String> {
    let q: FinnhubQuote = serde_json::from_str(body).map_err(|e| format!("bad json: {e}"))?;
    if q.c <= 0.0 {
        return Err("no price (unknown symbol?)".into());
    }
    Ok(Reading {
        price: q.c,
        prev_close: q.pc.filter(|p| *p > 0.0),
        currency: "USD".into(),
        source: "live",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_yahoo_chart_response() {
        let body = r#"{"chart":{"result":[{"meta":{"currency":"USD","symbol":"AAPL",
            "regularMarketPrice":189.84,"chartPreviousClose":188.1}}],"error":null}}"#;
        let r = parse_yahoo(body).unwrap();
        assert_eq!(r.price, 189.84);
        assert_eq!(r.prev_close, Some(188.1));
        assert_eq!(r.currency, "USD");
        assert_eq!(r.source, "live");
    }

    #[test]
    fn jse_prices_are_converted_from_cents_to_rand() {
        let body = r#"{"chart":{"result":[{"meta":{"currency":"ZAc",
            "regularMarketPrice":330000.0,"chartPreviousClose":325000.0}}],"error":null}}"#;
        let r = parse_yahoo(body).unwrap();
        assert_eq!(r.price, 3300.0);
        assert_eq!(r.prev_close, Some(3250.0));
        assert_eq!(r.currency, "ZAR");
    }

    #[test]
    fn yahoo_errors_are_reported() {
        let body =
            r#"{"chart":{"result":null,"error":{"code":"Not Found","description":"No data"}}}"#;
        assert!(parse_yahoo(body).is_err());
        assert!(parse_yahoo("not json").is_err());
        let no_price = r#"{"chart":{"result":[{"meta":{"currency":"USD"}}],"error":null}}"#;
        assert!(parse_yahoo(no_price).is_err());
    }

    #[test]
    fn parses_a_finnhub_quote() {
        let r = parse_finnhub(
            r#"{"c":261.74,"d":2.1,"dp":0.8,"h":263.3,"l":259.0,"o":260.0,"pc":259.64,"t":1}"#,
        )
        .unwrap();
        assert_eq!(r.price, 261.74);
        assert_eq!(r.prev_close, Some(259.64));
        // finnhub answers unknown symbols with zeros
        assert!(parse_finnhub(r#"{"c":0,"pc":0}"#).is_err());
    }

    #[tokio::test]
    async fn simulated_feed_stays_near_its_seed_and_is_labelled() {
        std::env::set_var("IRONBOOK_FEED", "sim");
        let feed = Feed::from_env();
        let mut price = 0.0;
        for _ in 0..200 {
            let r = feed.quote("AAPL").await;
            assert_eq!(r.source, "simulated");
            price = r.price;
        }
        // 200 steps of at most 0.06% cannot drift further than ~13%
        assert!(price > 190.0 * 0.85 && price < 190.0 * 1.15);
    }
}
