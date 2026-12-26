# Traders Helper

A local app that helps one trader follow their own NIFTY option rules and measure the results. It places no orders and gives no investment advice.

**Working now:** trade log, risk limits, dashboard and stock pages. There is no live market data yet: every price, volume and chart is made up and labelled as a sample.

## Keys

| Key | Action |
| --- | --- |
| `/` | Type a stock or screen name, then Enter |
| `1` to `4` | Dashboard, Stocks, Trade log, Settings |
| `N` | Log a trade |
| `↑` `↓` | Change stock on the Stocks screen |

## Run it

You need [Rust](https://rustup.rs) and [Node.js](https://nodejs.org) 22 or later.

```sh
npm ci --prefix apps/web
npm run build --prefix apps/web
cargo run --release
```

Open http://localhost:8787, then set your start capital and trial start in Settings.

The app only accepts connections from the computer it runs on. Your trades and screenshots are stored in `data/traders-helper.db`, which Git ignores. To back up, stop the app and copy that file.

| Variable | Default | Use |
| --- | --- | --- |
| `PORT` | `8787` | Port to listen on |
| `DATA_DIR` | `data` | Folder for the data file |
| `WEB_DIR` | `apps/web/dist` | Built web app |
| `NEWS_URL` | GDELT's search address | News service, for testing |

## Layout

| Path | Contents |
| --- | --- |
| `crates/domain` | Trading rules and limits, with no I/O |
| `crates/server` | Local web server and SQLite storage |
| `apps/web` | React app |

## Develop

Run `cargo run` and `npm run dev --prefix apps/web` side by side, then open http://localhost:5173.

```sh
cargo test
npm test --prefix apps/web
```

Money and prices are whole paise in the code, the API and the database. Times are India time.

## Data and credits

- **News:** headlines and links come from the [GDELT Project](https://www.gdeltproject.org/), which is free for any use with credit. Opening a stock sends that company's name to GDELT. It's a shared service that is often busy, so the app keeps headlines for 15 minutes and retries when it's refused.
- **Charts:** [TradingView Lightweight Charts](https://github.com/tradingview/lightweight-charts), Apache License 2.0, copyright TradingView, Inc. Keep the TradingView link on the chart.
- **NSE website:** the app doesn't collect data from it, because its [terms](https://www.nseindia.in/static/nse-terms-of-use) forbid automated collection.
