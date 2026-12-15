//! Market quotes for the footer: Yahoo Finance's last prices and their change over the picked
//! timeframe, all in one request every minute.

use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::SyncSender;
use std::thread::{self, Thread};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::app::Event;

/// The footer's labels, Yahoo's symbols and what they are, in the footer's order.
pub const SYMBOLS: [(&str, &str, &str); 27] = [
    ("VIX", "^VIX", "CBOE volatility index"),
    ("SP500", "^GSPC", "S&P 500"),
    ("NASDAQ", "^IXIC", "Nasdaq Composite"),
    ("RUT", "^RUT", "Russell 2000"),
    ("DAX", "^GDAXI", "DAX"),
    ("STOXX50", "^STOXX50E", "Euro Stoxx 50"),
    ("FTSE", "^FTSE", "FTSE 100"),
    ("NIKKEI", "^N225", "Nikkei 225"),
    ("HSI", "^HSI", "Hang Seng"),
    ("NIFTY", "^NSEI", "Nifty 50"),
    ("US10Y", "^TNX", "US 10-year Treasury yield"),
    ("DXY", "DX-Y.NYB", "US dollar index"),
    ("GOLD", "GC=F", "Gold futures"),
    ("SILVER", "SI=F", "Silver futures"),
    ("COPPER", "HG=F", "Copper futures"),
    ("OIL", "CL=F", "WTI crude oil futures"),
    ("BRENT", "BZ=F", "Brent crude oil futures"),
    ("NATGAS", "NG=F", "Natural gas futures"),
    ("BTC", "BTC-USD", "Bitcoin in US dollars"),
    ("ETH", "ETH-USD", "Ether in US dollars"),
    ("SOL", "SOL-USD", "Solana in US dollars"),
    ("GBP", "GBPUSD=X", "GBP/USD"),
    ("EUR", "EURUSD=X", "EUR/USD"),
    ("AUD", "AUDUSD=X", "AUD/USD"),
    ("JPY", "JPY=X", "USD/JPY"),
    ("CHF", "CHF=X", "USD/CHF"),
    ("CNY", "CNY=X", "USD/CNY"),
];
pub const EVERY: Duration = Duration::from_secs(60);

const HOUR: u64 = 3600;
const DAY: u64 = 24 * HOUR;

/// The Markets popover's tabs: how many seconds back each one's change goes, and Yahoo's range
/// and interval of the prices that reach that far. D1's, with none, is Yahoo's change since the
/// last close.
pub const TIMEFRAMES: [(&str, u64, &str); 11] = [
    ("H1", HOUR, "range=2d&interval=5m"),
    ("H4", 4 * HOUR, "range=2d&interval=5m"),
    ("D1", 0, "range=1d&interval=5m"),
    ("WK", 7 * DAY, "range=1mo&interval=1d"),
    ("MN", 30 * DAY, "range=3mo&interval=1d"),
    ("QT", 90 * DAY, "range=6mo&interval=1d"),
    ("ST", 180 * DAY, "range=1y&interval=1d"),
    ("YR", 365 * DAY, "range=2y&interval=1d"),
    ("Y3", 3 * 365 * DAY, "range=4y&interval=1wk"),
    ("Y5", 5 * 365 * DAY, "range=6y&interval=1wk"),
    ("Y10", 10 * 365 * DAY, "range=11y&interval=1wk"),
];
pub const D1: usize = 2;

/// Whether to fetch quotes, a setting in the Markets popover.
pub static ENABLED: AtomicBool = AtomicBool::new(true);
/// The timeframe of the changes to fetch, an index into [`TIMEFRAMES`].
pub static TIMEFRAME: AtomicUsize = AtomicUsize::new(D1);
/// The thread [`watch`] started, for [`refresh`] to wake.
static WATCHER: OnceLock<Thread> = OnceLock::new();

#[derive(Clone, Debug, PartialEq)]
pub struct Quote {
    pub label: &'static str,
    pub symbol: &'static str,
    pub name: &'static str,
    /// The last price, as Yahoo shows it with `decimals`.
    pub price: f64,
    pub decimals: usize,
    /// The change over the timeframe, in percent.
    pub change: f64,
    /// Whether its market is in its regular session.
    pub open: bool,
    /// Its prices over the timeframe, as (unix time, price), from the one the change is from to
    /// now's.
    pub chart: Vec<(f64, f64)>,
}

impl Quote {
    /// The price with thousands separators: `48,111.61`.
    pub fn price_text(&self) -> String {
        self.format(self.price)
    }

    /// A price of this one's as Yahoo shows them: with its decimals, and thousands separators.
    pub fn format(&self, price: f64) -> String {
        let text = format!("{:.*}", self.decimals, price.abs());
        let (whole, fraction) = text.split_once('.').unwrap_or((&text, ""));
        let mut grouped = String::new();
        for (i, digit) in whole.chars().enumerate() {
            if i > 0 && (whole.len() - i).is_multiple_of(3) {
                grouped.push(',');
            }
            grouped.push(digit);
        }
        // A price that rounds to zero has no sign: not `-0.00`.
        let negative = price < 0.0 && whole.chars().chain(fraction.chars()).any(|d| d != '0');
        let sign = if negative { "-" } else { "" };
        match fraction {
            "" => format!("{sign}{grouped}"),
            _ => format!("{sign}{grouped}.{fraction}"),
        }
    }

    /// The change with an arrow, as a minus is easy to miss in thin fonts: `▲0.15%`.
    /// Under half a hundredth of a percent is flat, with no arrow.
    pub fn change_text(&self) -> String {
        match self.direction() {
            0 => "0.00%".to_owned(),
            1 => format!("▲{:.2}%", self.change),
            _ => format!("▼{:.2}%", -self.change),
        }
    }

    /// 1 for up, -1 for down, 0 for flat.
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

/// Sends `Event::Quotes` now, then every minute while [`ENABLED`], or at once on a [`refresh`]:
/// the [`TIMEFRAME`] and its quotes, or `None` when the request failed.
pub fn watch(tx: SyncSender<Event>) {
    let watcher = thread::spawn(move || {
        loop {
            if ENABLED.load(Ordering::Relaxed) {
                let timeframe = TIMEFRAME.load(Ordering::Relaxed);
                let quotes = fetch(timeframe)
                    .map(|json| parse(&json, now(), timeframe))
                    .filter(|q| !q.is_empty());
                if tx.send(Event::Quotes(timeframe, quotes)).is_err() {
                    break;
                }
            }
            thread::park_timeout(EVERY);
        }
    });
    let _ = WATCHER.set(watcher.thread().clone());
}

/// Fetches now, as the timeframe changed, rather than at the next minute.
pub fn refresh() {
    if let Some(watcher) = WATCHER.get() {
        watcher.unpark();
    }
}

fn now() -> u64 {
    (SystemTime::now().duration_since(UNIX_EPOCH)).map_or(0, |time| time.as_secs())
}

/// Yahoo's answer for every symbol, or `None` if any request failed. Yahoo takes at most 20
/// symbols a request, so it asks in batches and joins their results.
fn fetch(timeframe: usize) -> Option<Value> {
    let mut results = Vec::new();
    for batch in SYMBOLS.chunks(20) {
        let symbols: Vec<_> = batch.iter().map(|(_, symbol, _)| *symbol).collect();
        let url = format!(
            "https://query1.finance.yahoo.com/v7/finance/spark?{}&symbols={}",
            TIMEFRAMES[timeframe].2,
            symbols.join(",").replace('^', "%5E")
        );
        // Yahoo answers 429 to curl's own user agent, and now and then 500 to a request that
        // works a second later: curl tries twice more.
        let out = Command::new("curl")
            .args([
                "-fsS",
                "-m",
                "10",
                "--retry",
                "2",
                "-A",
                "Mozilla/5.0",
                &url,
            ])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        out.status.success().then_some(())?;
        let mut json: Value = serde_json::from_slice(&out.stdout).ok()?;
        let Value::Array(batch) = json["spark"]["result"].take() else {
            return None;
        };
        results.extend(batch);
    }
    Some(serde_json::json!({ "spark": { "result": results } }))
}

/// The quotes in Yahoo's answer, in [`SYMBOLS`]' order, open or not at unix time `now`, with
/// their change over the `timeframe`. Those it lacks, or has no number for, are left out, as
/// are those with no price that far back.
fn parse(json: &Value, now: u64, timeframe: usize) -> Vec<Quote> {
    let results = json["spark"]["result"].as_array().map_or(&[][..], |r| r);
    let back = TIMEFRAMES[timeframe].1;
    (SYMBOLS.iter())
        .filter_map(|&(label, symbol, name)| {
            let result = results.iter().find(|result| result["symbol"] == symbol)?;
            let response = &result["response"][0];
            let meta = &response["meta"];
            let price = meta["regularMarketPrice"]
                .as_f64()
                .filter(|p| p.is_finite())?;
            let times = response["timestamp"].as_array().map_or(&[][..], |t| t);
            let closes =
                (response["indicators"]["quote"][0]["close"].as_array()).map_or(&[][..], |c| c);
            let bars: Vec<(u64, f64)> = (times.iter().zip(closes))
                .filter_map(|(time, close)| Some((time.as_u64()?, close.as_f64()?)))
                .collect();
            let (change, start) = match back {
                0 => (meta["regularMarketChangePercent"].as_f64(), 0),
                // From the last close at or before then: then to within one bar.
                _ => {
                    let then = now.saturating_sub(back);
                    let start = bars.iter().rposition(|&(time, _)| time <= then)?;
                    (Some((price / bars[start].1 - 1.0) * 100.0), start)
                }
            };
            let change = change.filter(|c| c.is_finite())?;
            let chart = (bars[start..].iter())
                .map(|&(time, close)| (time as f64, close))
                .chain([(now as f64, price)])
                .collect();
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
                chart,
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
        chart: Vec::new(),
    }
}

#[cfg(test)]
#[path = "../../tests/unit/market.rs"]
mod tests;
