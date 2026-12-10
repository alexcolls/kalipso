//! Market quotes for the footer: Yahoo Finance's last prices and today's change, all in one
//! request every minute.

use std::process::{Command, Stdio};
use std::sync::mpsc::SyncSender;
use std::thread;
use std::time::Duration;

use serde_json::Value;

use crate::app::Event;

/// The footer's labels and Yahoo's symbols for them, in the footer's order.
const SYMBOLS: [(&str, &str); 12] = [
    ("VIX", "^VIX"),
    ("SP500", "^GSPC"),
    ("NASDAQ", "^IXIC"),
    ("GOLD", "GC=F"),
    ("OIL", "CL=F"),
    ("BTC", "BTC-USD"),
    ("ETH", "ETH-USD"),
    ("SOL", "SOL-USD"),
    ("GBP", "GBPUSD=X"),
    ("EUR", "EURUSD=X"),
    ("AUD", "AUDUSD=X"),
    ("JPY", "JPY=X"), // USD/JPY
];
const EVERY: Duration = Duration::from_secs(60);

pub struct Quote {
    pub label: &'static str,
    /// The last price, with as many decimals as Yahoo shows.
    pub price: String,
    /// Today's change, in percent.
    pub change: f64,
}

/// Sends `Event::Quotes` now, then every minute. A failed request keeps the last quotes.
pub fn watch(tx: SyncSender<Event>) {
    thread::spawn(move || {
        loop {
            let quotes = fetch().map(|json| parse(&json)).unwrap_or_default();
            if !quotes.is_empty() && tx.send(Event::Quotes(quotes)).is_err() {
                break;
            }
            thread::sleep(EVERY);
        }
    });
}

fn fetch() -> Option<Value> {
    let symbols: Vec<_> = SYMBOLS.iter().map(|(_, symbol)| *symbol).collect();
    let url = format!(
        "https://query1.finance.yahoo.com/v7/finance/spark?range=1d&interval=1d&symbols={}",
        symbols.join(",").replace('^', "%5E")
    );
    // Yahoo answers 429 to curl's own user agent.
    let out = Command::new("curl")
        .args(["-fsS", "-m", "10", "-A", "Mozilla/5.0", &url])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status.success().then_some(())?;
    serde_json::from_slice(&out.stdout).ok()
}

/// The quotes in Yahoo's answer, in [`SYMBOLS`]' order. Those it lacks are left out.
fn parse(json: &Value) -> Vec<Quote> {
    let results = json["spark"]["result"].as_array().map_or(&[][..], |r| r);
    (SYMBOLS.iter())
        .filter_map(|&(label, symbol)| {
            let result = results.iter().find(|result| result["symbol"] == symbol)?;
            let meta = &result["response"][0]["meta"];
            let price = meta["regularMarketPrice"].as_f64()?;
            let decimals = meta["priceHint"].as_u64().unwrap_or(2) as usize;
            Some(Quote {
                label,
                price: format!("{price:.decimals$}"),
                change: meta["regularMarketChangePercent"].as_f64()?,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_come_in_the_footers_order_with_yahoos_decimals() {
        let meta = |price: f64, change: f64, hint: u64| {
            serde_json::json!([{ "meta": {
                "regularMarketPrice": price,
                "regularMarketChangePercent": change,
                "priceHint": hint,
            }}])
        };
        let json = serde_json::json!({ "spark": { "result": [
            { "symbol": "EURUSD=X", "response": meta(1.085, -0.4231, 4) },
            { "symbol": "^GSPC", "response": meta(7258.07, 0.014, 2) },
            { "symbol": "BTC-USD", "response": [{ "meta": {} }] },
        ]}});
        let quotes = parse(&json);
        let got: Vec<_> = (quotes.iter())
            .map(|q| (q.label, q.price.as_str(), q.change))
            .collect();
        assert_eq!(
            got,
            [("SP500", "7258.07", 0.014), ("EUR", "1.0850", -0.4231)],
            "BTC has no price, so it's left out"
        );
        assert!(parse(&serde_json::json!({ "finance": { "error": {} } })).is_empty());
    }
}
