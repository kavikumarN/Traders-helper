import type { TrailBar } from "./api";
import { toPaise } from "./format";

/** Reads "high low close" lines, or says which line is wrong. */
export function readBars(text: string): TrailBar[] | string {
  const bars: TrailBar[] = [];
  for (const [i, line] of text.split("\n").entries()) {
    if (!line.trim()) continue;
    const [high, low, close, ...rest] = line.trim().split(/[\s,]+/).map(toPaise);
    if (!high || !low || !close || rest.length > 0) return `Line ${i + 1} needs three numbers: high, low, close.`;
    bars.push({ high, low, close });
  }
  return bars.length > 0 ? bars : "Enter at least one candle.";
}
