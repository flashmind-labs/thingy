//! Price history from Yahoo Finance's chart endpoint, which needs no key.

use crate::protocol::{
    Chart, ChartAxis, ChartKind, ChartPoint, ChartRange, ChartSeries, StockInfo,
};
use async_trait::async_trait;
use flashmind::types::tool::{Tool, ToolContext, ToolResult};
use reqwest::{Client, StatusCode, Url};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fmt::{self, Display, Formatter, Write},
    sync::LazyLock,
    time::Duration,
};
use thiserror::Error;

const BASE: &str = "https://query1.finance.yahoo.com/v8/finance/chart/";
/// Yahoo answers 429 to a full browser User-Agent without cookies, but takes this one.
const USER_AGENT: &str = "Mozilla/5.0";
/// The tool that reads prices, for the model to write about.
pub(crate) const QUOTE: &str = "stock_quote";
pub(crate) const SOURCE: &str = "Yahoo Finance";
/// Symbols one chart compares at most.
pub(crate) const MAX_SYMBOLS: usize = 4;
const MAX_SYMBOL: usize = 20;

static CLIENT: LazyLock<Result<Client, String>> = LazyLock::new(|| {
    thingy_proto::https::client()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())
});

#[derive(Debug, Error)]
pub(crate) enum StockError {
    #[error("{0:?} is not a ticker symbol: use 1-20 letters, digits or . - ^ = _")]
    BadSymbol(String),
    #[error("Yahoo Finance has no symbol {0}")]
    NotFound(Symbol),
    #[error("Yahoo Finance has no prices for {0} over this range")]
    NoPrices(Symbol),
    #[error("Yahoo Finance answered {0}")]
    Status(StatusCode),
    #[error("could not reach Yahoo Finance: {0}")]
    Http(#[from] reqwest::Error),
    #[error("could not set up the HTTP client: {0}")]
    Client(String),
    #[error("could not read Yahoo Finance's answer: {0}")]
    Parse(#[from] serde_json::Error),
}

/// A ticker as Yahoo names it, such as `AAPL`, `BTC-USD` or `^GSPC`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Symbol(String);

impl Symbol {
    pub(crate) fn parse(text: &str) -> Result<Self, StockError> {
        let text = text.trim();
        let valid = (1..=MAX_SYMBOL).contains(&text.len())
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-^=_".contains(&b));
        if !valid {
            return Err(StockError::BadSymbol(text.chars().take(40).collect()));
        }

        Ok(Self(text.to_ascii_uppercase()))
    }
}

impl Display for Symbol {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// One symbol's prices over a range.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct History {
    pub(crate) info: StockInfo,
    /// Unix milliseconds against the close.
    pub(crate) points: Vec<ChartPoint>,
}

impl History {
    /// The change from `previous` to `last`, absolute and in percent.
    pub(crate) fn change(&self) -> Change {
        let absolute = self.info.last - self.info.previous;
        let percent = if self.info.previous == 0.0 {
            0.0
        } else {
            absolute / self.info.previous * 100.0
        };
        Change { absolute, percent }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Change {
    pub(crate) absolute: f64,
    pub(crate) percent: f64,
}

/// The bar size for `range`, keeping a few hundred points.
fn interval(range: ChartRange) -> &'static str {
    match range {
        ChartRange::Day => "5m",
        ChartRange::Week => "30m",
        ChartRange::Month | ChartRange::HalfYear | ChartRange::YearToDate | ChartRange::Year => {
            "1d"
        }
        ChartRange::FiveYears => "1wk",
        ChartRange::Max => "1mo",
    }
}

/// The history of each of `symbols` over `range`, in order; fails if any one fails.
pub(crate) async fn fetch(
    symbols: &[Symbol],
    range: ChartRange,
) -> Result<Vec<History>, StockError> {
    let client = CLIENT.as_ref().map_err(|e| StockError::Client(e.clone()))?;
    let each = symbols
        .iter()
        .map(|symbol| fetch_one(client, symbol, range));
    futures::future::join_all(each).await.into_iter().collect()
}

async fn fetch_one(
    client: &Client,
    symbol: &Symbol,
    range: ChartRange,
) -> Result<History, StockError> {
    let url = Url::parse_with_params(
        &format!("{BASE}{symbol}"),
        [
            ("range", range.as_ref()),
            ("interval", interval(range)),
            ("includePrePost", "false"),
        ],
    )
    .map_err(|_| StockError::BadSymbol(symbol.0.clone()))?;
    let response = client.get(url).send().await?;
    let status = response.status();

    if status == StatusCode::NOT_FOUND {
        return Err(StockError::NotFound(symbol.clone()));
    }

    if !status.is_success() {
        return Err(StockError::Status(status));
    }

    let body = response.bytes().await?;
    parse(symbol, range, &body)
}

#[derive(Deserialize)]
struct Body {
    chart: Envelope,
}

#[derive(Deserialize)]
struct Envelope {
    result: Option<Vec<Found>>,
}

#[derive(Deserialize)]
struct Found {
    meta: Meta,
    #[serde(default)]
    timestamp: Vec<i64>,
    indicators: Indicators,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Meta {
    symbol: Option<String>,
    currency: Option<String>,
    exchange_name: Option<String>,
    full_exchange_name: Option<String>,
    long_name: Option<String>,
    short_name: Option<String>,
    regular_market_price: Option<f64>,
    chart_previous_close: Option<f64>,
    previous_close: Option<f64>,
}

#[derive(Deserialize)]
struct Indicators {
    #[serde(default)]
    quote: Vec<Quote>,
}

#[derive(Deserialize)]
struct Quote {
    #[serde(default)]
    close: Vec<Option<f64>>,
}

/// Reads one chart answer for `symbol`.
fn parse(symbol: &Symbol, range: ChartRange, body: &[u8]) -> Result<History, StockError> {
    let body: Body = serde_json::from_slice(body)?;
    let found = body
        .chart
        .result
        .and_then(|result| result.into_iter().next())
        .ok_or_else(|| StockError::NotFound(symbol.clone()))?;
    let closes = found
        .indicators
        .quote
        .into_iter()
        .next()
        .map(|quote| quote.close)
        .unwrap_or_default();
    let points: Vec<ChartPoint> = found
        .timestamp
        .iter()
        .zip(closes)
        .filter_map(|(&t, close)| {
            let y = close.filter(|y| y.is_finite())?;
            Some(ChartPoint {
                x: (t * 1000) as f64,
                y,
            })
        })
        .collect();
    let (Some(first), Some(latest)) = (points.first(), points.last()) else {
        return Err(StockError::NoPrices(symbol.clone()));
    };
    let meta = found.meta;
    let usable = |value: Option<f64>| value.filter(|v| v.is_finite() && *v > 0.0);
    let last = usable(meta.regular_market_price).unwrap_or(latest.y);
    let previous = usable(meta.chart_previous_close)
        .or(usable(meta.previous_close))
        .unwrap_or(first.y);
    let text = |value: Option<String>| value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
    let info = StockInfo {
        symbol: text(meta.symbol).unwrap_or_else(|| symbol.0.clone()),
        name: text(meta.long_name)
            .or(text(meta.short_name))
            .unwrap_or_default(),
        exchange: text(meta.full_exchange_name)
            .or(text(meta.exchange_name))
            .unwrap_or_default(),
        currency: text(meta.currency).unwrap_or_default(),
        range,
        last,
        previous,
    };
    Ok(History { info, points })
}

/// The chart of `histories`: one price as an area, or several as percent-change lines.
pub(crate) fn chart(range: ChartRange, histories: &[History]) -> Chart {
    let stock = histories.first().map(|first| first.info.clone());

    match histories {
        [one] => Chart {
            title: title(&one.info),
            kind: ChartKind::Area,
            x: ChartAxis::Time,
            categories: Vec::new(),
            unit: one.info.currency.clone(),
            series: vec![ChartSeries {
                name: one.info.symbol.clone(),
                points: one.points.clone(),
            }],
            stock,
            source: SOURCE.to_owned(),
        },
        many => Chart {
            title: format!(
                "{} ({})",
                many.iter()
                    .map(|history| history.info.symbol.as_str())
                    .collect::<Vec<_>>()
                    .join(" vs "),
                range.as_ref()
            ),
            kind: ChartKind::Line,
            x: ChartAxis::Time,
            categories: Vec::new(),
            unit: "%".to_owned(),
            series: many
                .iter()
                .map(|history| ChartSeries {
                    name: history.info.symbol.clone(),
                    points: percent_change(&history.points),
                })
                .collect(),
            stock,
            source: SOURCE.to_owned(),
        },
    }
}

pub(crate) fn title(info: &StockInfo) -> String {
    if info.name.is_empty() {
        info.symbol.clone()
    } else {
        format!("{} ({})", info.name, info.symbol)
    }
}

fn percent_change(points: &[ChartPoint]) -> Vec<ChartPoint> {
    let Some(base) = points.first().map(|p| p.y).filter(|y| *y != 0.0) else {
        return Vec::new();
    };
    points
        .iter()
        .map(|p| ChartPoint {
            x: p.x,
            y: (p.y / base - 1.0) * 100.0,
        })
        .collect()
}

#[derive(Debug, Deserialize)]
struct StockArgs {
    symbols: Vec<String>,
    #[serde(default = "default_range")]
    range: ChartRange,
}

fn default_range() -> ChartRange {
    ChartRange::Month
}

/// Reads a stock's price and its change, up to four at once, without drawing them.
pub(crate) struct StockQuoteTool;

#[async_trait]
impl Tool for StockQuoteTool {
    fn name(&self) -> &str {
        QUOTE
    }
    fn description(&self) -> &str {
        "The latest price of up to four stocks, funds, indexes, currency pairs or cryptos, and the change over the range, from Yahoo Finance. Use Yahoo's ticker symbols, such as AAPL, BTC-USD, EURUSD=X or ^GSPC. It draws nothing: the StockChart component does."
    }
    fn parameters(&self) -> Value {
        stock_parameters()
    }
    fn timeout_secs(&self) -> Option<u64> {
        Some(45)
    }
    fn humanize(&self, _args: &Value) -> String {
        "Looking up the price…".into()
    }
    async fn execute(&self, ctx: ToolContext<'_>) -> anyhow::Result<ToolResult> {
        let args: StockArgs = match ctx.parse_args(QUOTE) {
            Ok(args) => args,
            Err(e) => return Ok(ToolResult::failure(ctx.tool_call_id, e.to_string())),
        };

        Ok(match histories(&args).await {
            Ok(histories) => ToolResult::success(ctx.tool_call_id, summary(args.range, &histories)),
            Err(reason) => ToolResult::failure(ctx.tool_call_id, format!("No price: {reason}")),
        })
    }
}

fn stock_parameters() -> Value {
    json!({
        "type": "object",
        "properties": {
            "symbols": {
                "type": "array",
                "minItems": 1,
                "maxItems": MAX_SYMBOLS,
                "items": { "type": "string", "description": "A Yahoo Finance ticker, like AAPL, BTC-USD or ^GSPC" }
            },
            "range": {
                "type": "string",
                "enum": ["1d", "5d", "1mo", "6mo", "ytd", "1y", "5y", "max"],
                "description": "How far back it goes; defaults to 1mo"
            }
        },
        "required": ["symbols"],
        "additionalProperties": false
    })
}

/// The prices of the symbols in `args`, or why there are none.
async fn histories(args: &StockArgs) -> Result<Vec<History>, String> {
    if args.symbols.is_empty() || args.symbols.len() > MAX_SYMBOLS {
        return Err(format!("give between 1 and {MAX_SYMBOLS} symbols."));
    }

    let mut symbols = Vec::new();

    for text in &args.symbols {
        let symbol = Symbol::parse(text).map_err(|e| format!("{e}."))?;

        if !symbols.contains(&symbol) {
            symbols.push(symbol);
        }
    }

    fetch(&symbols, args.range)
        .await
        .map_err(|e| format!("{e}."))
}

/// One line per symbol: its latest price and the change over `range`.
fn summary(range: ChartRange, histories: &[History]) -> String {
    let mut out = String::new();

    for history in histories {
        let info = &history.info;
        let change = history.change();
        if !out.is_empty() {
            out.push('\n');
        }

        let name = title(info);
        let _ = write!(
            out,
            "{name}: last {} {}, {:+.2} ({:+.2}%) over {} from {}",
            price(info.last),
            info.currency,
            change.absolute,
            change.percent,
            range.as_ref(),
            price(info.previous),
        );

        if !info.exchange.is_empty() {
            let _ = write!(out, ", on {}", info.exchange);
        }

        out.push('.');
    }

    out
}

/// A price with the decimals it needs: two, or more below one.
fn price(value: f64) -> String {
    if value.abs() < 1.0 {
        format!("{value:.4}")
    } else {
        format!("{value:.2}")
    }
}
