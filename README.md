# Traders Helper

A local app that helps one trader follow their own NIFTY option rules and measure the results. It never opens a trade and gives no investment advice. If you switch it on, it can move the exit order you already placed.

**What it has:** a rule checker, risk limits, trade log, stock pages, options, SMC marks, a review screen and automatic exits. Prices are real once you connect Alice Blue. Until then, every price, volume and chart is made up and labelled as a sample.

## Keys

| Key | Action |
| --- | --- |
| `/` | Type a stock or screen name, then Enter |
| `1` to `9` | The screens, in the order of the menu |
| `N` | Log a trade |
| `↑` `↓` | Change stock on the Stocks screen |

## Match your TradingView chart

The entry rules read Nifty spot candles, EMA 9/21/50, VWAP and volume. NSE publishes no index volume, so the app adds up the 50 stocks, [as TradingView does](https://www.tradingview.com/blog/en/volume-for-more-nse-stock-indices-55704/). The Nifty screen checks that both charts give the same trend and volume answers, either from a file downloaded from TradingView or candle by candle.

The check passes with at least 10 candles compared on each of 5 days and 95% agreement. The list of 50 stocks is in `crates/server/src/feed.rs` and has to follow every index change.

## Heavyweights

On the Stocks screen, pick Nifty or Bank Nifty to see how many index points each heavyweight has added or removed today. The weights come from NSE's monthly factsheets and are typed into `crates/server/src/market.rs`, so update them there each month.

## Rule checker

The dashboard shows BUY CE, BUY PE or WAIT from your five entry rules, using closed 5-minute candles only. It says WAIT until the chart check above has passed. The target comes from the support and resistance you enter for the day.

A signal needs a touch of EMA 21 or VWAP (within 5 points) in the last 6 candles, no close beyond EMA 50 during the pullback, and the first close back beyond EMA 9. The stop goes 1 point beyond the pullback, and its distance is measured from the break of the signal candle. A signal stays open for the next 2 candles. The rules are in `crates/domain/src/signal.rs`.

## Auto exits

The simulator replays an option's candles after entry and compares four exits for one lot: selling at +1% of the premium, a fixed target, a stop that follows the price up, and that stop with a far target 4R ahead.

1R is the entry premium minus the first stop. A close 1R ahead moves the stop to entry plus charges. From a close 2R ahead, the stop sits 1R below the best close. It never moves down, and only moves when a candle has closed. The rules are in `crates/domain/src/trail.rs`.

### Real orders

Two switches on the Auto exits screen, both off at first, let the app change your real stop order while a logged trade is open. **This has only been tested against a pretend order book.** You place the trade and its SL order yourself, then log it.

The app modifies that one order and never adds another. Before every change it reads the order again, and it leaves everything alone unless there is exactly one open SL sell order for that option, for the same quantity, with nothing filled, and Alice Blue shows the same quantity held. At the target it turns the stop into a limit order, and puts the stop back if the price falls away before it fills.

Paper trades follow the same steps without any order, so you can compare them with your chart first. Exits on a 5-minute close, after 4 candles and at 15:10 stay with you. Alice Blue accepts order changes only from a fixed IP address registered with them. The code is in `crates/server/src/exits.rs`.

## Options

The Options screen shows the live NIFTY chain for the expiry your rules allow. Alice Blue sends no volatility or Greeks, so the app works them out from the premiums with the Black-76 formula. They are estimates, and open interest is background, not a signal. The formulas are in `crates/domain/src/options.rs`.

## SMC

The SMC screen marks swings, equal highs and lows, liquidity sweeps, breaks of structure, changes of character, order blocks and fair value gaps on Nifty spot, from closed 5 or 15-minute candles. A confirmed mark never moves or disappears. It's background, and never changes the BUY or WAIT decision. Traders define these terms differently, and the definitions used here are in `crates/domain/src/smc.rs`.

## Review

The Review screen splits closed trades since the trial started by side, time of day, rules followed and liquidity sweep before entry, and keeps your decision on each rule. Results mean little before 50 to 100 trades, and the screen says so.

## Charges

Until you enter a trade's real charges, the app estimates them from [Alice Blue's price list](https://aliceblueonline.com/pricing): ₹20 per order, exchange and SEBI fees with GST, stamp duty and 0.15% securities transaction tax on the sale. It never assumes less than the amount in Settings. The rates are in `crates/domain/src/model.rs`, so update them when they change.

## Run it

You need [Docker Desktop](https://docs.docker.com/get-started/get-docker/), or Docker Engine with Compose on Linux. In this folder, run:

```sh
docker compose up -d --build
```

The first build takes several minutes. Open http://localhost:8787, then set your start capital and trial start in Settings.

| To | Run |
| --- | --- |
| Stop the app | `docker compose stop` |
| Start it again | `docker compose start` |
| Update it | `git pull`, then `docker compose up -d --build` |
| See its log | `docker compose logs -f` |
| Back up | `docker compose stop`, `docker compose cp app:/data ./backup`, `docker compose start` |

The app starts again with Docker unless you stopped it. It works only while the computer is awake, so turn off sleep during market hours. Its times are always India time, whatever the computer is set to.

**Your data** is in a Docker volume called `traders-helper-data`, which restarts and updates keep. `docker compose down -v` deletes it for good. A backup also holds your Alice Blue secret, so keep it private and out of Git.

**Access** is limited to the computer it runs on. Keep `127.0.0.1` in `compose.yaml`, because the app has no login of its own.

### Without Docker

You need [Rust](https://rustup.rs) and [Node.js](https://nodejs.org) 22 or later.

```sh
npm ci --prefix apps/web
npm run build --prefix apps/web
cargo run --release
```

This keeps its data in `data/`, which Git ignores. Don't run it and Docker at the same time.

To move that data into Docker, stop the app, then run:

```sh
docker compose run --rm -u 0 --cap-add CHOWN --cap-add DAC_OVERRIDE -v ./data:/old:ro app \
  sh -c "cp /old/* /data/ && chown trader:trader /data/*"
```

It replaces what the Docker app has saved.

| Variable | Default | Use |
| --- | --- | --- |
| `PORT` | `8787` | Port to listen on |
| `BIND_ADDRESS` | `127.0.0.1` | Address to listen on. The Docker image sets it |
| `DATA_DIR` | `data` | Folder for the data file |
| `WEB_DIR` | `apps/web/dist` | Built web app |
| `NEWS_URL` | GDELT's search address | News service, for testing |

## Connect Alice Blue

You need an app from [Alice Blue's developer portal](https://a3.aliceblueonline.com/) and its app code and API secret.

1. In the portal, set the app's redirect URL to `http://127.0.0.1:8787/api/alice-blue/callback`.
2. In this app, open Settings, paste the app code and API secret, and save.
3. Press **Log in to Alice Blue**. You enter your password on Alice Blue's own page.

Log in once each trading day. While the app is open, it saves one-minute candles for Nifty, Bank Nifty, the 50 Nifty stocks and the Bank Nifty heavyweights, plus a Nifty option chain every minute the market is open. Missed candles are filled in later. Missed option chains can't be.

The app code, API secret and day's session are in `alice-blue.json` in the data folder. They are never in the Docker image or in Git. Never share that file. The app reads market data, and has no code to place a new order. The only order it can change is described under Auto exits.

## Layout

| Path | Contents |
| --- | --- |
| `crates/domain` | Trading rules and limits, with no I/O |
| `crates/server` | Local web server and SQLite storage |
| `apps/web` | React app |

## Develop

Run `cargo run` and `npm run dev --prefix apps/web` side by side, then open http://localhost:5173.

To try the Alice Blue screens without an account, run a stand-in that serves made-up prices, then use app code `CODE1` and secret `SECRET1`:

```sh
cargo run -p server --example stand_in
ALICE_BLUE_API=http://127.0.0.1:8790 ALICE_BLUE_LOGIN=http://127.0.0.1:8790/login \
  ALICE_BLUE_CONTRACTS=http://127.0.0.1:8790/contracts DATA_DIR=/tmp/stand-in cargo run
```

Run the tests:

```sh
cargo test
npm test --prefix apps/web
```

Money and prices are whole paise in the code, the API and the database. Times are India time.

## Data and credits

- **News:** headlines and links come from the [GDELT Project](https://www.gdeltproject.org/), which is free for any use with credit. Opening a stock sends that company's name to GDELT. It's a shared service that is often busy, so the app keeps headlines for 15 minutes and retries when it's refused.
- **Charts:** [TradingView Lightweight Charts](https://github.com/tradingview/lightweight-charts), Apache License 2.0, copyright TradingView, Inc. Keep the TradingView link on the chart.
- **NSE website:** the app doesn't collect data from it, because its [terms](https://www.nseindia.in/static/nse-terms-of-use) forbid automated collection.
