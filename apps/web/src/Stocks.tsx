import { useCallback, useEffect, useState } from "react";
import { type IndexName, type Interval, type Quote, type Quotes, market } from "./api";
import { ago, date, dateTime, percent, price, shares, signedPrice } from "./format";
import { LINES, PriceChart } from "./PriceChart";
import { Choice, Problem, isTyping, tone, useLoad } from "./ui";

const GROUPS = { all: "All", NIFTY: "Nifty", BANKNIFTY: "Bank Nifty" };
/** New 5-minute candles are the only change, so once a minute is enough. */
const REFRESH_MS = 60_000;
const INTERVALS: Record<Interval, string> = { "5m": "5 min", "1d": "Daily" };

export function Stocks(props: {
  quotes: Quotes | undefined;
  error: string | undefined;
  symbol: string;
  onSelect: (symbol: string) => void;
}) {
  const { quotes: data, error, symbol, onSelect } = props;
  const [group, setGroup] = useState<keyof typeof GROUPS>("all");
  const shown = data?.quotes.filter((q) => group === "all" || partOf(q, group)) ?? [];
  const selected = data?.quotes.find((q) => q.symbol === symbol);

  useEffect(() => {
    const move = (event: KeyboardEvent) => {
      const step = event.key === "ArrowDown" ? 1 : event.key === "ArrowUp" ? -1 : 0;
      if (!step || isTyping(event) || shown.length === 0) return;
      event.preventDefault();
      const next = shown[Math.min(shown.length - 1, Math.max(0, shown.findIndex((q) => q.symbol === symbol) + step))];
      if (next) onSelect(next.symbol);
    };
    addEventListener("keydown", move);
    return () => removeEventListener("keydown", move);
  });

  if (!data) return error ? <Problem>{error}</Problem> : <p className="muted">Loading…</p>;
  return (
    <>
      {error && <Problem>{error} The prices below are old.</Problem>}
      {data.source === "sample" && (
        <p className="notice" role="note">
          <b>Sample prices, not real.</b> Every price, volume and chart here is made up. Connect Alice Blue in Settings for
          real prices. Headlines are real.
        </p>
      )}
      <div className="terminal">
        <section className="panel watch">
          <h2>Heavyweights</h2>
          <Choice label="Index" value={group} options={GROUPS} onChange={setGroup} />
          <table>
            <thead>
              <tr><th>Stock</th>{group === "all" && <th className="num">Last</th>}<th className="num">Chg%</th>{group !== "all" && <th className="num">Points</th>}</tr>
            </thead>
            <tbody>
              {shown.map((q) => (
                <tr key={q.symbol} className={q.symbol === symbol ? "selected" : ""} onClick={() => onSelect(q.symbol)}>
                  <td>
                    <button type="button" className="link" aria-current={q.symbol === symbol || undefined}>{q.symbol}</button>
                  </td>
                  {group === "all" && <td className="num">{price(q.last)}</td>}
                  <td className={`num ${tone(q.last - q.previous_close)}`}>{percent(change(q))}</td>
                  {group !== "all" && <Points points={partOf(q, group)?.points ?? null} />}
                </tr>
              ))}
            </tbody>
          </table>
          {group !== "all" && <Together data={data} index={group} />}
        </section>
        {selected && <Detail key={selected.symbol} quote={selected} sample={data.source === "sample"} />}
        {selected && <Headlines key={`news-${selected.symbol}`} quote={selected} />}
      </div>
    </>
  );
}

const partOf = (q: Quote, index: string) => q.parts.find((p) => p.index === index);

function Points({ points }: { points: number | null }) {
  return points === null ? <td className="num">—</td> : <td className={`num ${tone(points)}`}>{signedPrice(points)}</td>;
}

/** The heavyweights' push on the index beside the index's own move. */
function Together({ data, index }: { data: Quotes; index: IndexName }) {
  const parts = data.quotes.flatMap((q) => partOf(q, index) ?? []);
  const total = parts.reduce((sum, p) => sum + (p.points ?? 0), 0);
  const weight = parts.reduce((sum, p) => sum + p.weight, 0);
  const quote = data.indices.find((i) => i.index === index);
  if (!quote) return <p className="muted">The index price is missing, so points can't be worked out.</p>;
  const moved = quote.last - quote.previous_close;
  return (
    <>
      <p>
        These {parts.length} stocks: <b className={tone(total)}>{signedPrice(total)}</b> points
        <br />
        {GROUPS[index]} itself: <b className={tone(moved)}>{signedPrice(moved)}</b> points
      </p>
      <p className="muted">
        They are {weight.toFixed(1)}% of the index. Points are an estimate from NSE's weights of {date(data.weights_from)}.
      </p>
    </>
  );
}

const change = (q: Quote) => ((q.last - q.previous_close) / q.previous_close) * 100;

function Detail({ quote: q, sample }: { quote: Quote; sample: boolean }) {
  const [interval, setInterval] = useState<Interval>("5m");
  const load = useCallback(() => market.chart(q.symbol, interval), [q.symbol, interval]);
  const { data: chart, error } = useLoad(load, REFRESH_MS);
  const [drawn, setDrawn] = useState<{ interval: Interval; chart: NonNullable<typeof chart> }>();
  // Keep the interval beside the chart it belongs to, so the axis never mislabels old data.
  useEffect(() => {
    if (chart) setDrawn({ interval: chart.vwap ? "5m" : "1d", chart });
  }, [chart]);
  const facts: [string, string][] = [
    ["Open", price(q.open)],
    ["High", price(q.high)],
    ["Low", price(q.low)],
    ["Prev close", price(q.previous_close)],
    ["VWAP", q.vwap === null ? "—" : price(q.vwap)],
    ["Volume", shares(q.volume)],
    ["52-wk high", q.year_high === null ? "—" : price(q.year_high)],
    ["52-wk low", q.year_low === null ? "—" : price(q.year_low)],
  ];
  return (
    <section className="panel detail">
      <div className="heading">
        <div>
          <h2>{q.name}</h2>
          <p className="quote">
            <b>{price(q.last)}</b>{" "}
            <span className={tone(q.last - q.previous_close)}>
              {signedPrice(q.last - q.previous_close)} ({percent(change(q))})
            </span>
            {sample && <span className="tag warn">Sample</span>}
          </p>
          <p className="muted">{q.symbol} · {dateTime(q.time)} IST</p>
        </div>
        <Choice label="Candles" value={interval} options={INTERVALS} onChange={setInterval} />
      </div>
      <dl className="facts">
        {facts.map(([name, value]) => (
          <div key={name}><dt>{name}</dt><dd>{value}</dd></div>
        ))}
      </dl>
      <Problem>{error}</Problem>
      <p className="legend">
        {LINES.filter((l) => drawn?.chart[l.key]).map((l) => (
          <span key={l.key}><i style={{ background: l.color }} />{l.label}</span>
        ))}
      </p>
      {drawn ? (
        <PriceChart
          chart={drawn.chart}
          intraday={drawn.interval === "5m"}
          label={`${q.name} ${INTERVALS[drawn.interval]} candles with volume${sample ? ", sample data" : ""}`}
        />
      ) : (
        <div className="chart" />
      )}
    </section>
  );
}

function Headlines({ quote: q }: { quote: Quote }) {
  const load = useCallback(() => market.news(q.symbol), [q.symbol]);
  const { data: news, error, reload } = useLoad(load);
  return (
    <section className="panel news">
      <h2>News: {q.name}</h2>
      {error && (
        <>
          <Problem>{error}</Problem>
          <button type="button" onClick={() => void reload()}>Try again</button>
        </>
      )}
      {!news && !error && <p className="muted">Looking for headlines. This can take up to a minute.</p>}
      {news?.stale && <p className="muted">Couldn't refresh. These loaded {ago(news.fetched_at)}.</p>}
      {news?.articles.length === 0 && <p className="muted">No headlines name this company in the last 3 days.</p>}
      <ul>
        {news?.articles.map((a) => (
          <li key={a.url}>
            <a href={a.url} target="_blank" rel="noopener noreferrer">{a.title}</a>
            <span className="muted">{a.site} · {ago(a.seen_at)}</span>
          </li>
        ))}
      </ul>
      <p className="muted credit">
        Headlines found by the{" "}
        <a href="https://www.gdeltproject.org/" target="_blank" rel="noopener noreferrer">GDELT Project</a>. Not checked for
        accuracy or relevance.
      </p>
    </section>
  );
}
