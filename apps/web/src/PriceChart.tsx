import {
  CandlestickSeries,
  ColorType,
  HistogramSeries,
  LineSeries,
  LineStyle,
  type UTCTimestamp,
  createChart,
  createSeriesMarkers,
  createTextWatermark,
  type LogicalRange,
} from "lightweight-charts";
import { useEffect, useRef } from "react";
import type { Chart, Direction, Line } from "./api";

export const LINES = [
  { key: "ema9", label: "EMA 9", color: "#f2c14e" },
  { key: "ema21", label: "EMA 21", color: "#5fa8f5" },
  { key: "ema50", label: "EMA 50", color: "#c792ea" },
  { key: "vwap", label: "VWAP", color: "#e6e6e6" },
] as const;

const UP = "#3fb980";
const DOWN = "#ef6b62";

export interface Marks {
  /** Arrows on candles. */
  points: { time: string; direction: Direction; text: string }[];
  /** Price zones, drawn from where they began to the last candle. */
  zones: { from: string; low: number; high: number; direction: Direction }[];
}

/** The chart shows UTC, so India wall-clock times are passed as if they were UTC. */
const stamp = (time: string) => (Date.parse(`${time}Z`) / 1000) as UTCTimestamp;

export function PriceChart(props: { chart: Chart; intraday: boolean; label: string; marks?: Marks }) {
  const { chart, intraday, label, marks } = props;
  const box = useRef<HTMLDivElement>(null);
  // Where the trader had scrolled to, so a refresh doesn't move the chart under them.
  const seen = useRef<{ label: string; range: LogicalRange }>(undefined);
  useEffect(() => {
    if (!box.current) return;
    const view = createChart(box.current, {
      autoSize: true,
      layout: {
        background: { type: ColorType.Solid, color: "#0d1013" },
        textColor: "#a3adb5",
        fontFamily: "ui-monospace, Menlo, Consolas, monospace",
        fontSize: 11,
      },
      grid: { vertLines: { color: "#1a1f24" }, horzLines: { color: "#1a1f24" } },
      rightPriceScale: { borderColor: "#2a3138" },
      timeScale: { borderColor: "#2a3138", timeVisible: intraday, secondsVisible: false },
    });
    const candles = view.addSeries(CandlestickSeries, {
      upColor: UP, borderUpColor: UP, wickUpColor: UP,
      downColor: DOWN, borderDownColor: DOWN, wickDownColor: DOWN,
    });
    candles.setData(
      chart.candles.map((c) => ({
        time: stamp(c.time), open: c.open / 100, high: c.high / 100, low: c.low / 100, close: c.close / 100,
      })),
    );
    candles.priceScale().applyOptions({ scaleMargins: { top: 0.06, bottom: 0.24 } });

    const volume = view.addSeries(HistogramSeries, {
      priceScaleId: "volume", priceFormat: { type: "volume" }, priceLineVisible: false, lastValueVisible: false,
    });
    volume.setData(
      chart.candles.map((c) => ({ time: stamp(c.time), value: c.volume, color: `${c.close < c.open ? DOWN : UP}66` })),
    );
    volume.priceScale().applyOptions({ scaleMargins: { top: 0.82, bottom: 0 } });

    for (const { key, color } of LINES) {
      const values: Line | null = chart[key];
      if (!values) continue;
      view
        .addSeries(LineSeries, {
          color, lineWidth: 1, priceLineVisible: false, lastValueVisible: false, crosshairMarkerVisible: false,
        })
        .setData(
          chart.candles.flatMap((c, i) => {
            const value = values[i];
            return value == null ? [] : [{ time: stamp(c.time), value: value / 100 }];
          }),
        );
    }
    if (marks) {
      createSeriesMarkers(
        candles,
        marks.points.map(({ time, direction, text }) => ({
          time: stamp(time), text, color: direction === "up" ? UP : DOWN,
          position: direction === "up" ? "belowBar" : "aboveBar", shape: direction === "up" ? "arrowUp" : "arrowDown",
        })),
      );
      const end = chart.candles.at(-1);
      for (const zone of marks.zones) {
        for (const edge of [zone.low, zone.high]) {
          if (!end || end.time <= zone.from) continue;
          view
            .addSeries(LineSeries, {
              color: zone.direction === "up" ? UP : DOWN, lineWidth: 1, lineStyle: LineStyle.Dotted,
              priceLineVisible: false, lastValueVisible: false, crosshairMarkerVisible: false,
            })
            .setData([{ time: stamp(zone.from), value: edge / 100 }, { time: stamp(end.time), value: edge / 100 }]);
        }
      }
    }
    if (chart.source === "sample") {
      createTextWatermark(view.panes()[0]!, {
        lines: [{ text: "SAMPLE DATA", color: "rgba(242, 193, 78, 0.16)", fontSize: 44 }],
      });
    }
    const shown = intraday ? 150 : 120;
    const latest = { from: chart.candles.length - shown, to: chart.candles.length + 3 };
    view.timeScale().setVisibleLogicalRange(seen.current?.label === label ? seen.current.range : latest);
    return () => {
      const range = view.timeScale().getVisibleLogicalRange();
      const atEnd = range && range.to >= chart.candles.length;
      seen.current = range && !atEnd ? { label, range } : undefined;
      view.remove();
    };
  }, [chart, intraday, label, marks]);
  return <div ref={box} className="chart" role="img" aria-label={label} />;
}
