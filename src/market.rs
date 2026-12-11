//! Market quotes for the footer: Yahoo Finance's last prices and today's change, all in one
//! request every minute.

use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::app::Event;

/// The footer's labels, Yahoo's symbols and what they are, in the footer's order.
pub const SYMBOLS: [(&str, &str, &str); 19] = [
    ("VIX", "^VIX", "CBOE volatility index"),
    ("SP500", "^GSPC", "S&P 500"),
    ("NASDAQ", "^IXIC", "Nasdaq Composite"),
    ("DAX", "^GDAXI", "DAX"),
    ("STOXX50", "^STOXX50E", "Euro Stoxx 50"),
    ("NIKKEI", "^N225", "Nikkei 225"),
    ("US10Y", "^TNX", "US 10-year Treasury yield"),
    ("DXY", "DX-Y.NYB", "US dollar index"),
    ("GOLD", "GC=F", "Gold futures"),
    ("SILVER", "SI=F", "Silver futures"),
    ("OIL", "CL=F", "WTI crude oil futures"),
    ("BRENT", "BZ=F", "Brent crude oil futures"),
    ("BTC", "BTC-USD", "Bitcoin in US dollars"),
    ("ETH", "ETH-USD", "Ether in US dollars"),
    ("SOL", "SOL-USD", "Solana in US dollars"),
    ("GBP", "GBPUSD=X", "GBP/USD"),
    ("EUR", "EURUSD=X", "EUR/USD"),
    ("AUD", "AUDUSD=X", "AUD/USD"),
    ("JPY", "JPY=X", "USD/JPY"),
];
pub const EVERY: Duration = Duration::from_secs(60);

/// Whether to fetch quotes, a setting in the Markets popover.
pub static ENABLED: AtomicBool = AtomicBool::new(true);

#[derive(Clone, Debug, PartialEq)]
pub struct Quote {
    pub label: &'static str,
    pub symbol: &'static str,
    pub name: &'static str,
    /// The last price, as Yahoo shows it with `decimals`.
    pub price: f64,
    pub decimals: usize,
    /// Today's change, in percent.
    pub change: f64,
    /// Whether its market is in its regular session.
    pub open: bool,
}

impl Quote {
    /// The price with thousands separators: `48,111.61`.
    pub fn price_text(&self) -> String {
        let text = format!("{:.*}", self.decimals, self.price.abs());
        let (whole, fraction) = text.split_once('.').unwrap_or((&text, ""));
        let mut grouped = String::new();
        for (i, digit) in whole.chars().enumerate() {
            if i > 0 && (whole.len() - i).is_multiple_of(3) {
                grouped.push(',');
            }
            grouped.push(digit);
        }
        let sign = if self.price < 0.0 { "-" } else { "" };
        match fraction {
            "" => format!("{sign}{grouped}"),
            _ => format!("{sign}{grouped}.{fraction}"),
        }
    }

    /// Today's change with an arrow, as a minus is easy to miss in thin fonts: `▲0.15%`.
    /// Under half a hundredth of a percent is flat, with no arrow.
    pub fn change_text(&self) -> String {
        match self.direction() {
            0 => "0.00%".to_owned(),
            1 => format!("▲{:.2}%", self.change),
            _ => format!("▼{:.2}%", -self.change),
        }
    }

    /// 1 for up today, -1 for down, 0 for flat.
    pub fn direction(&self) -> i8 {
        if self.change >= 0.005 {
            1
        } else if self.change <= -0.005 {
            -1
        } else {
            0
        }
    }

    /// Its page on Yahoo Finance.
    pub fn url(&self) -> String {
        let symbol = self.symbol.replace('^', "%5E").replace('=', "%3D");
        format!("https://finance.yahoo.com/quote/{symbol}")
    }
}

/// Sends `Event::Quotes` now, then every minute while [`ENABLED`]: the quotes, or `None` when
/// the request failed.
pub fn watch(tx: SyncSender<Event>) {
    thread::spawn(move || {
        loop {
            if ENABLED.load(Ordering::Relaxed) {
                let quotes = fetch()
                    .map(|json| parse(&json, now()))
                    .filter(|q| !q.is_empty());
                if tx.send(Event::Quotes(quotes)).is_err() {
                    break;
                }
            }
            thread::sleep(EVERY);
        }
    });
}

fn now() -> u64 {
    (SystemTime::now().duration_since(UNIX_EPOCH)).map_or(0, |time| time.as_secs())
}

fn fetch() -> Option<Value> {
    let symbols: Vec<_> = SYMBOLS.iter().map(|(_, symbol, _)| *symbol).collect();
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

/// The quotes in Yahoo's answer, in [`SYMBOLS`]' order, open or not at unix time `now`. Those
/// it lacks, or has no number for, are left out.
fn parse(json: &Value, now: u64) -> Vec<Quote> {
    let results = json["spark"]["result"].as_array().map_or(&[][..], |r| r);
    (SYMBOLS.iter())
        .filter_map(|&(label, symbol, name)| {
            let result = results.iter().find(|result| result["symbol"] == symbol)?;
            let meta = &result["response"][0]["meta"];
            let price = meta["regularMarketPrice"]
                .as_f64()
                .filter(|p| p.is_finite())?;
            let change = (meta["regularMarketChangePercent"].as_f64()).filter(|c| c.is_finite())?;
            let session = &meta["currentTradingPeriod"]["regular"];
            let open = match (session["start"].as_u64(), session["end"].as_u64()) {
                (Some(start), Some(end)) => (start..end).contains(&now),
                _ => true, // Nothing says it's closed.
            };
            Some(Quote {
                label,
                symbol,
                name,
                price,
                decimals: meta["priceHint"].as_u64().unwrap_or(2).min(6) as usize,
                change,
                open,
            })
        })
        .collect()
}

#[cfg(test)]
pub fn quote(label: &'static str, price: f64, change: f64) -> Quote {
    let &(label, symbol, name) = (SYMBOLS.iter())
        .find(|symbol| symbol.0 == label)
        .expect("a footer label");
    Quote {
        label,
        symbol,
        name,
        price,
        decimals: 2,
        change,
        open: true,
    }
}

#[cfg(test)]
#[path = "../tests/unit/market.rs"]
mod tests;
