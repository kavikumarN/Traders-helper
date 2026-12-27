# Traders Helper

A local app that helps one trader follow their own NIFTY option rules and measure the results. It never opens a trade and gives no investment advice. If you switch it on, it can move the exit order you already placed.

**What it has:** a rule checker, risk limits, trade log, stock pages, options, SMC marks, a review screen and automatic exits. Prices are real once you connect Alice Blue. Until then, every price, volume and chart is made up and labelled as a sample.

**On this page:** [Run it](#run-it) · [Connect Alice Blue](#connect-alice-blue) · [System design](#system-design) · [Develop](#develop)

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

The app starts again with Docker unless you stopped it. It works only while the computer is awake, so turn off sleep during market hours. Its times are always India time, whatever the computer is set to.

**Access** is limited to the computer it runs on. Keep `127.0.0.1` in `compose.yaml`, because the app has no login of its own. To open it from your phone too, follow the next section.

**Your data** is in Postgres, which the same command starts. Only the app can reach it: the database has no network connection, so it needs no password. Data is kept in Docker volumes through restarts and updates. `docker compose down -v` deletes them for good.

### Back up and restore

Save a backup in this folder, then copy it somewhere off this computer:

```sh
docker compose exec db pg_dump -U trader -Fc -f /tmp/traders.dump traders_helper
docker compose cp db:/tmp/traders.dump ./traders.dump
```

A backup holds your trades, screenshots, settings and saved prices, but not your Alice Blue secret. Git ignores `.dump` files.

To restore one, which **replaces everything saved in the app**:

```sh
docker compose stop app
docker compose cp ./traders.dump db:/tmp/traders.dump
docker compose exec db pg_restore -U trader -d traders_helper --clean --if-exists --single-transaction /tmp/traders.dump
docker compose start app
```

After a restore, check the two switches on the Auto exits screen, because they go back to how they were in the backup.

### Settings for running it another way

| Variable | Default | Use |
| --- | --- | --- |
| `PORT` | `8787` | Port to listen on |
| `BIND_ADDRESS` | `127.0.0.1` | Address to listen on. The Docker image sets it |
| `DATABASE_URL` | None, and it's required | Postgres address |
| `DATA_DIR` | `data` | Folder for the Alice Blue login |
| `WEB_DIR` | `apps/web/dist` | Built web app |
| `PRIVATE_HOST` | None | One more name the app may be opened under, over `https` only. `deploy/setup.sh` sets it |
| `NEWS_URL` | GDELT's search address | News service, for testing |

## Run it on your Oracle machine

This hosts the app on a Linux machine you already have, and opens it in a normal browser at a private `https` address. It needs Ubuntu 22.04 or newer, or Oracle Linux 8 or 9, on Arm, Intel or AMD, with 1 GB of memory and 12 GB of free disk.

Strangers can't reach the address at all. It exists only inside your own [Tailscale](https://tailscale.com/pricing) network, which is free for personal use, so each phone or laptop needs the Tailscale app, signed in to your account. The app can change real exit orders, so it has no public address that others could try to break into.

1. Install Tailscale on your phone and sign in.
2. Connect to the machine the way you usually do, and paste this line:

   ```sh
   curl -fsSL https://raw.githubusercontent.com/kavikumarN/traders-helper/main/deploy/setup.sh | sudo bash
   ```

3. Open each link it prints. The first signs the machine in to Tailscale. The second allows `https`.
4. When it finishes, it prints the app's address, the redirect URL and the IP address. Enter the last two in [Alice Blue's developer portal](https://a3.aliceblueonline.com/), then follow [Connect Alice Blue](#connect-alice-blue).
5. On [Tailscale's Machines page](https://login.tailscale.com/admin/machines), open the menu of this machine and choose **Disable key expiry**. Otherwise the address stops working after 180 days.

[The script](deploy/setup.sh) checks the machine first, and stops with the reason if something doesn't fit. It installs only what is missing, opens no port, and leaves your firewall rules, containers and other programs alone. The first build takes from 10 minutes to over an hour, and carries on if you lose signal.

To update the app later, paste the same line again. After the first setup, you can also reach the machine's command line from a browser: on the Machines page, open its menu and choose **SSH to machine**.

### The fixed IP address

Alice Blue accepts orders only from the IP address registered in its portal. It has no published rule for or against cloud addresses, so the first real exit change is the proof.

An Oracle machine keeps its public IP address when it stops and starts, but loses it if the machine is deleted. A reserved address survives that. Oracle [can't turn the current address into a reserved one](https://docs.oracle.com/en-us/iaas/Content/Network/Tasks/managingpublicIPs.htm), so **reserving means a new address**. The current one is fine if you plan to keep the machine. To reserve one, do it before you register it:

1. In the Oracle console, open the instance, then **Networking**, its VNIC and **IP administration**.
2. In the menu of the private IP, choose **Edit**, then **No public IP**, and save.
3. Choose **Edit** again, then **Reserved public IP** and **Create new**, and save.

After any change of address, update Alice Blue's portal and log in again in this app.

### If the machine is on Oracle's free tier

- **Oracle can stop a free machine that looks idle.** On Arm, that means low processor, network and memory use, all under 20% for 7 days. This app is light, so watch for Oracle's email. Your backup is what protects your data.
- **Your exit order at Alice Blue stays as it was** if the machine stops. Only the automatic changes stop.

### Copy a backup off the machine every day

Oracle's free tier includes 20 GB of storage.

1. In the Oracle console, open **Storage**, then **Buckets**, and create a private bucket.
2. In the bucket, under **Management**, create a **pre-authenticated request**. Choose **Bucket** and **Permit object writes**, and set an expiry date years away. Copy its URL, which is shown only once.
3. On the machine, run this with your URL:

   ```sh
   sudo /opt/traders-helper/deploy/backup.sh 'https://…/o/'
   ```

It backs up at once, then every day at 16:30 India time. The URL can add files but can't read or list them. Look in the bucket now and then to see that new files arrive, because uploads stop when the URL expires. The machine keeps its own copies for 7 days.

To restore one on the machine, put the file at `/opt/traders-helper/traders.dump`, then follow [Back up and restore](#back-up-and-restore) from that folder, with `sudo` before each `docker` command.

## Connect Alice Blue

You need an app from [Alice Blue's developer portal](https://a3.aliceblueonline.com/) and its app code and API secret.

1. In the portal, set the app's redirect URL to `http://127.0.0.1:8787/api/alice-blue/callback`. On a server, use the address that the setup script printed. Settings in this app shows the right one too.
2. In this app, open Settings, paste the app code and API secret, and save.
3. Press **Log in to Alice Blue**. You enter your password on Alice Blue's own page.

Log in once each trading day. While the app is open, it saves one-minute candles for Nifty, Bank Nifty, the 50 Nifty stocks and the Bank Nifty heavyweights, plus a Nifty option chain every minute the market is open. Missed candles are filled in later. Missed option chains can't be.

The app code, API secret and day's session are in `alice-blue.json` in the data folder. They are never in the Docker image or in Git. Never share that file. The app reads market data, and has no code to place a new order. The only order it can change is described under Auto exits.

## Layout

| Path | Contents |
| --- | --- |
| `crates/domain` | Trading rules and limits, with no I/O |
| `crates/server` | Local web server and Postgres storage |
| `apps/web` | React app |
| `deploy` | Setup and daily backup for a server |

## Develop

You need [Rust](https://rustup.rs), [Node.js](https://nodejs.org) 22 or later, and a Postgres server for development. This one is separate from your real data and forgets everything when it stops:

```sh
docker run -d --rm --name traders-dev-db -e POSTGRES_HOST_AUTH_METHOD=trust -p 127.0.0.1:5433:5432 postgres:18-alpine
export DATABASE_URL=postgres://postgres@127.0.0.1:5433/postgres
```

Run `npm ci --prefix apps/web` once. Then run `cargo run` and `npm run dev --prefix apps/web` side by side, and open http://localhost:5173. Stop the Docker app first, because both use port 8787.

To try the Alice Blue screens without an account, run a stand-in that serves made-up prices, then use app code `CODE1` and secret `SECRET1`:

```sh
cargo run -p server --example stand_in
ALICE_BLUE_API=http://127.0.0.1:8790 ALICE_BLUE_LOGIN=http://127.0.0.1:8790/login \
  ALICE_BLUE_CONTRACTS=http://127.0.0.1:8790/contracts DATA_DIR=/tmp/stand-in cargo run
```

Run the tests. They use the same development database, each with tables of its own:

```sh
cargo test
npm test --prefix apps/web
```

Money and prices are whole paise in the code, the API and the database. Times are India time.

## System design

The app is one server, one database and one web page, all on one machine: your own computer, or your Oracle machine. It is built for one trader, and a few choices shape everything else:

| Choice | Reason |
| --- | --- |
| Runs only on a machine of yours | Your trades and secret are kept in no one else's app |
| Decides on closed candles only | A forming candle can still change its answer |
| Says WAIT when anything is missing or old | A missed trade costs less than a wrong one |
| Never places an order | You take every trade. The app can only move an exit order you already placed |
| Keeps the rules apart from everything else | Each rule can be tested without a broker, a database or a clock |

### The parts

```mermaid
flowchart TB
    you(["You, in a browser"])
    subgraph computer["Your computer or Oracle machine, in Docker"]
        subgraph app["app container"]
            web["Web app<br/>React"]
            server["Server<br/>Rust and Axum"]
            rules["Trading rules<br/>pure Rust"]
        end
        db[("Postgres<br/>no network")]
        login[/"Alice Blue login file"/]
    end
    alice["Alice Blue ANT API"]
    gdelt["GDELT news"]

    you -->|"localhost, or your<br/>private https address"| web
    web -->|"/api, JSON"| server
    server --> rules
    server <-->|"socket file"| db
    server <--> login
    server <-->|"prices, one exit order"| alice
    server -->|"company name"| gdelt
```

| Part | Where | What it does |
| --- | --- | --- |
| Web app | `apps/web` | Draws the nine screens. It asks the server for every trading answer |
| Server | `crates/server` | Serves the web app and the API, collects prices, and runs auto exits |
| Trading rules | `crates/domain` | Indicators, entry rules, limits, charges, options maths, SMC, exits and the review. It does no input or output |
| Database | `db` in `compose.yaml` | Keeps trades, settings and prices |

The server runs two jobs in the background for as long as it is open. The **collector** wakes just after each minute ends. The **exit guard** looks at open trades every 5 seconds.

### From Alice Blue to each screen

```mermaid
flowchart TB
    api["Alice Blue"] --> collector["Collector<br/>every minute"]
    collector --> minutes[("minutes")]
    collector --> chains[("option_snapshots")]
    minutes --> five["5-minute candles<br/>closed and forming"]
    five --> study["EMA, VWAP<br/>and volume average"]
    study --> nifty["Nifty"]
    study --> checker["Rule checker<br/>on the Dashboard"]
    five --> smc["SMC"]
    minutes --> stocks["Stocks"]
    minutes --> review["Review"]
    trades[("trades")] --> checker
    trades --> review
    api -->|"live chain"| options["Options"]
```

1. **Collect.** Each minute, the collector saves the last closed one-minute candle for Nifty and Bank Nifty. The stocks follow when a 5-minute candle closes. It also saves the option chain for the two nearest expiries while the market is open.
2. **Fill gaps.** Each request starts an hour before the newest saved candle, or 21 days back when there is none, so a closed laptop leaves no hole in the candles. Missed option chains can't be downloaded later.
3. **Join.** One-minute candles become 5-minute candles. A candle counts as closed only when its last minute has arrived.
4. **Add volume.** Nifty's volume is the total of its 50 stocks. If any stock is missing from a candle, VWAP and the volume average stay empty and the rules that need them stay unanswered.
5. **Work out answers.** The rules run again each time a screen asks. Nothing calculated is stored, so changing a setting takes effect at once.

Requests to Alice Blue are at least 210 ms apart, which stays inside its limits. Until you connect an account, prices are made up and labelled as samples, and the decision is always WAIT.

### Logging in

```mermaid
sequenceDiagram
    participant You
    participant App
    participant Alice as Alice Blue
    You->>App: Press Log in
    App->>You: Send you to Alice Blue's page
    You->>Alice: Enter your password there
    Alice->>You: Send you back with a one-time code
    You->>App: Pass on the code
    App->>Alice: Code, plus a hash made with the API secret
    Alice->>App: Session for today
    App->>App: Save it in the login file
```

The app never sees your password. The session lasts for the day, so you log in once each trading day. A code is accepted only within 15 minutes of pressing the button.

### How the rule checker decides

```mermaid
flowchart TB
    match["Chart match passed?"] -->|Yes| fresh["Market open, prices up to date?"]
    fresh -->|Yes| account["Settings right, within your limits,<br/>no news event near?"]
    account -->|Yes| five["All five rules pass for CE or PE?"]
    five -->|Yes| buy(["BUY CE or BUY PE, open for 2 candles"])
    match -->|No| wait(["WAIT, and why"])
    fresh -->|No| wait
    account -->|No| wait
    five -->|No| wait
```

The diagram shows the order in which reasons are listed. The app checks everything each time and shows all the reasons that apply.

| Rule | What passes |
| --- | --- |
| 1. Time | 9:45 to 12:00, or 13:30 to 14:45. Tuesday's own expiry only before 11:00 |
| 2. Trend | CE: EMA 9 above 21 above 50, and price above a rising VWAP. PE is the reverse |
| 3. Pullback | A touch of EMA 21 or VWAP, no close beyond EMA 50, then the first close back beyond EMA 9 |
| 4. Volume | At least the average of 20 candles |
| 5. Stop and target | The stop fits the point limit and your risk limit, and the target is at least twice as far |

A BUY also names the strikes that fit your risk, the expiry, the price to enter beyond and the price at which the trade is gone. Limits cover buys a day, profit and loss for the day, loss for the week, drawdown and an open trade.

### How auto exits decide

```mermaid
flowchart TB
    tick(["Every 5 seconds, for an open trade"]) --> safe["Switch on, price under 2 minutes old,<br/>exactly one matching stop order?"]
    safe -->|Yes| next["Time to raise the stop, sell at the<br/>target, or put the stop back?"]
    next -->|Yes| held["Same quantity still held?"]
    held -->|Yes| modify(["Change that one order,<br/>then read it back"])
    safe -->|No| leave(["Leave the order alone,<br/>and say why"])
    next -->|No| leave
    held -->|No| leave
```

- **One order.** The stop and the target are the same order, changed as needed. Two separate sell orders could both fill and leave you short.
- **The order book decides.** Alice Blue's "Ok" only means that it received a request. The app believes a change when it reads it back.
- **Retries.** A change that doesn't happen is sent again after a minute, three times at most. Putting back a missing stop is tried every 10 seconds until it works.
- **Turning a switch off** stops new changes at once. If the order is at its target by then, the app still puts the stop back if the price falls away.
- **Restarts.** The best close so far and whether the order is at its target are saved, so the app carries on after a restart.
- **If the app stops,** your last order stays at Alice Blue as it was. If that was a sell order at the target, there is no stop until you or the app put one back.
- **Paper trades** follow the same plan without any order.

This part has been tested only against a pretend order book.

### The database

```mermaid
erDiagram
    trades ||--o| screenshots : "has"
    trades ||--o| exit_states : "followed by"
    trades ||--o{ exit_log : "records"
    trades {
        text id PK
        text mode "live or paper"
        text side "CE or PE"
        timestamp entry_at
        bigint entry_premium
        jsonb rules "five answers"
        bigint one_r "risk at entry"
        bigint version
    }
    exit_states {
        text trade_id PK
        bigint stop
        bigint best_close
        boolean at_target
    }
    exit_log {
        bigint id PK
        timestamp at
        boolean real
        text message
    }
    screenshots {
        text trade_id PK
        bytea bytes
    }
```

| Table | Holds |
| --- | --- |
| `settings` | Your capital, limits and lot size, in one row |
| `trades`, `screenshots` | The trade log. A trade is never deleted, only marked void with a reason |
| `cash_flows` | Deposits and withdrawals, for working out drawdown |
| `minutes` | Closed one-minute candles, by time and symbol |
| `option_snapshots` | The option chain at each minute |
| `chart_checks` | Whether the app and your TradingView chart agreed on each candle |
| `day_levels`, `events` | The support, resistance and news times you enter |
| `rule_decisions` | What you decided about each rule in a review |
| `exit_switches`, `exit_states`, `exit_log` | Auto exits: the switches, what they know, and what they did |
| `schema_version` | Which table changes have been applied |

- **Money and prices are whole paise,** so sums are exact. Times are India time.
- **The tables refuse bad data,** such as a stop above the entry or an exit before it.
- **Saving twice is safe.** Each trade has an id made by the browser, so a repeated save stores one trade. Each edit carries a version number, so an old browser tab can't overwrite a newer edit.
- **Table changes** are numbered scripts in `crates/server/src/schema`. The server runs any new ones as it starts, all together or not at all.

### Docker

| Container | Network | Volumes |
| --- | --- | --- |
| `app` | Port 8787, on the same machine only | `login` for the Alice Blue login, `database-socket` read-only |
| `db` | None | `database` for the data, `database-socket` |

The app image is built in three stages: the web app, the server, then a small Debian image with only the results. The app waits until the database is ready, and connects again by itself if the database restarts. Docker starts both again after a crash or a reboot.

### Security

| Risk | Protection |
| --- | --- |
| Someone else on your network opens the app | The port is published on `127.0.0.1` only |
| A stranger opens the app on a server | It has no public address. Only devices signed in to your Tailscale account can reach it, over `https` |
| A website in your browser calls the app | The server checks where each request came from, and refuses other sites |
| Someone reaches the database | It has no network. Only the app shares its socket file |
| The API secret leaks | It is only in the login volume. It is never sent to the browser, logged, built into the image or included in a database backup |
| A flaw in the app is used against the machine | Both containers run without admin rights, and the app's file system is read-only |
| The app changes the wrong order | Off by default, one matching order only, and the position is checked before each change |

The app has no login of its own, so anyone holding your unlocked computer or phone can open it. Keep a screen lock on both, and two-step sign-in on the account you use for Tailscale.

### When something fails

| Failure | What happens |
| --- | --- |
| Internet or Alice Blue stops | The decision becomes WAIT when candles are late, and gaps are filled later. Auto exits change nothing |
| The day's login ends | Collection and auto exits stop, and the dashboard says so if a switch is on |
| The database stops | Screens show an error, auto exits change nothing, and the app reconnects |
| The computer sleeps, or the server stops | Nothing runs. Your order stays at Alice Blue as it was |
| The clock falls behind | Auto exits refuse to act on a price that seems to come from the future |

### What isn't proven yet

The app has been tested with made-up data and a pretend Alice Blue. Its real login, prices, order replies and match with your TradingView chart still need checking with a real account. The server setup has been tested with a pretend Tailscale, not on a real Oracle machine.

## Data and credits

- **News:** headlines and links come from the [GDELT Project](https://www.gdeltproject.org/), which is free for any use with credit. Opening a stock sends that company's name to GDELT. It's a shared service that is often busy, so the app keeps headlines for 15 minutes and retries when it's refused.
- **Charts:** [TradingView Lightweight Charts](https://github.com/tradingview/lightweight-charts), Apache License 2.0, copyright TradingView, Inc. Keep the TradingView link on the chart.
- **NSE website:** the app doesn't collect data from it, because its [terms](https://www.nseindia.in/static/nse-terms-of-use) forbid automated collection.
