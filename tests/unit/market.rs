//! Unit tests for `src/footer/market.rs`. Compiled as its `tests` module through the `#[path]` there, so
//! they reach private items.

use super::*;

#[test]
fn quotes_come_in_the_footers_order_with_yahoos_decimals_and_sessions() {
    let meta = |price: f64, change: f64, hint: u64| {
        serde_json::json!([{ "meta": {
            "regularMarketPrice": price,
            "regularMarketChangePercent": change,
            "priceHint": hint,
            "currentTradingPeriod": { "regular": { "start": 100, "end": 200 } },
        }}])
    };
    let json = serde_json::json!({ "spark": { "result": [
        { "symbol": "EURUSD=X", "response": meta(1.085, -0.4231, 4) },
        { "symbol": "^GSPC", "response": meta(7258.07, 0.014, 2) },
        { "symbol": "BTC-USD", "response": [{ "meta": {} }] },
        { "symbol": "ETH-USD", "response": [{ "meta": { "regularMarketPrice": "1" } }] },
        { "symbol": "NOPE", "response": meta(1.0, 1.0, 2) },
    ]}});
    let quotes = parse(&json, 150, D1);
    let got: Vec<_> = (quotes.iter())
        .map(|q| (q.label, q.price_text(), q.change_text(), q.open))
        .collect();
    assert_eq!(
        got,
        [
            ("SP500", "7,258.07".into(), "▲0.01%".into(), true),
            ("EUR", "1.0850".into(), "▼0.42%".into(), true),
        ],
        "BTC and ETH have no price, and NOPE isn't in the footer"
    );
    assert!(
        parse(&json, 200, D1).iter().all(|q| !q.open),
        "the session is over"
    );
    assert!(
        parse(&json, 99, D1).iter().all(|q| !q.open),
        "not started yet"
    );
    for garbage in [
        serde_json::json!({ "finance": { "error": {} } }),
        serde_json::json!(null),
        serde_json::json!({ "spark": { "result": "no" } }),
    ] {
        assert!(parse(&garbage, 0, D1).is_empty());
    }
}

#[test]
fn prices_group_thousands_and_changes_point_their_way() {
    let text = |price, decimals| {
        let mut q = quote("BTC", price, 0.0);
        q.decimals = decimals;
        q.price_text()
    };
    assert_eq!(text(48111.61, 2), "48,111.61");
    assert_eq!(text(1234567.8, 2), "1,234,567.80");
    assert_eq!(
        text(999.999, 2),
        "1,000.00",
        "rounding carries into a new group"
    );
    assert_eq!(text(0.6579, 4), "0.6579");
    assert_eq!(text(161.0, 0), "161");
    assert_eq!(text(-1234.5, 1), "-1,234.5");
    assert_eq!(text(-0.001, 2), "0.00", "no -0.00");
    assert_eq!(text(-0.4, 0), "0", "no -0");

    let change = |change| quote("BTC", 1.0, change).change_text();
    assert_eq!(change(3.9512), "▲3.95%");
    assert_eq!(change(-2.986), "▼2.99%");
    assert_eq!(change(0.004), "0.00%");
    assert_eq!(change(-0.004), "0.00%", "no ▼0.00%");
    assert_eq!(
        quote("VIX", 1.0, 0.0).url(),
        "https://finance.yahoo.com/quote/%5EVIX"
    );
    assert_eq!(
        quote("JPY", 1.0, 0.0).url(),
        "https://finance.yahoo.com/quote/JPY%3DX"
    );
}

#[test]
fn changes_reach_back_to_the_last_close_before_their_timeframe() {
    let h1 = (TIMEFRAMES.iter()).position(|t| t.0 == "H1").unwrap();
    let series = |times: &[u64], closes: Value| {
        serde_json::json!([{
            "meta": { "regularMarketPrice": 110.0, "regularMarketChangePercent": 1.5 },
            "timestamp": times,
            "indicators": { "quote": [{ "close": closes }] },
        }])
    };
    // An hour before 10000 is 6400: 6300 has no close, so 6000's counts.
    let btc = series(
        &[5000, 6000, 6300, 6500, 9900],
        serde_json::json!([90.0, 100.0, null, 120.0, 110.0]),
    );
    let sol = series(&[7000, 9900], serde_json::json!([100.0, 110.0]));
    let json = serde_json::json!({ "spark": { "result": [
        { "symbol": "BTC-USD", "response": btc },
        { "symbol": "SOL-USD", "response": sol },
    ]}});
    let changes = |timeframe| {
        (parse(&json, 10_000, timeframe).iter())
            .map(|q| (q.label, q.change_text()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        changes(h1),
        [("BTC", "▲10.00%".to_owned())],
        "SOL has no price an hour back"
    );
    assert_eq!(
        changes(D1),
        [("BTC", "▲1.50%".to_owned()), ("SOL", "▲1.50%".to_owned())],
        "D1's is Yahoo's change since the last close"
    );
    assert_eq!(
        parse(&json, 10_000, h1)[0].chart,
        [
            (6000.0, 100.0),
            (6500.0, 120.0),
            (9900.0, 110.0),
            (10_000.0, 110.0)
        ],
        "from the close the change is from, to now's price"
    );
    assert_eq!(
        parse(&json, 10_000, D1)[1].chart,
        [(7000.0, 100.0), (9900.0, 110.0), (10_000.0, 110.0)],
        "all of D1's"
    );
}
