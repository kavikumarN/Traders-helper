import { expect, test } from "vitest";
import { readCommand } from "./commands";
import { ago, percent, shares, signedPrice } from "./format";
import { readBars } from "./candles";

const stocks = [
  { symbol: "HDFCBANK", name: "HDFC Bank" },
  { symbol: "SBIN", name: "State Bank of India" },
  { symbol: "M&M", name: "Mahindra & Mahindra" },
];

test("commands open screens, a new trade or a stock", () => {
  expect(readCommand("log", stocks)).toEqual({ tab: "log" });
  expect(readCommand("exits", stocks)).toEqual({ tab: "exits" });
  expect(readCommand(" new ", stocks)).toEqual({ newTrade: true });
  expect(readCommand("hdfc", stocks)).toEqual({ stock: "HDFCBANK" });
  expect(readCommand("state bank", stocks)).toEqual({ stock: "SBIN" });
  expect(readCommand("m&m", stocks)).toEqual({ stock: "M&M" });
  expect(readCommand("xyz", stocks)).toBeUndefined();
  expect(readCommand("", stocks)).toBeUndefined();
});

test("market figures are signed and use lakh and crore", () => {
  expect(percent(-1.234)).toBe("−1.23%");
  expect(percent(-0.001)).toBe("0.00%");
  expect(signedPrice(12_35)).toBe("+12.35");
  expect(shares(1_23_45_678)).toBe("1.23 Cr");
  expect(shares(4_56_789)).toBe("4.57 L");
});

test("news age", () => {
  const now = Date.UTC(2026, 11, 28, 12);
  expect(ago("2026-12-28T11:15:00Z", now)).toBe("45m ago");
  expect(ago("2026-12-27T12:00:00Z", now)).toBe("24h ago");
});

test("candles are read one per line, and a bad line is named", () => {
  expect(readBars("166 149 165\n\n181.05, 163\t180")).toEqual([
    { high: 166_00, low: 149_00, close: 165_00 },
    { high: 181_05, low: 163_00, close: 180_00 },
  ]);
  expect(readBars("166 149 165\n181 163")).toBe("Line 2 needs three numbers: high, low, close.");
  expect(readBars("166 x 165")).toBe("Line 1 needs three numbers: high, low, close.");
  expect(readBars(" ")).toBe("Enter at least one candle.");
});
