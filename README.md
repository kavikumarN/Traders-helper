# Traders Helper

A local app that helps one trader follow their own NIFTY option rules and measure the results. It places no orders and gives no investment advice.

**Working now (step 1 of 8):** trade log, risk limits and dashboard. There is no live market data yet.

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
