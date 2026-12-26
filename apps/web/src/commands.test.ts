import { expect, test } from "vitest";
import { readCommand } from "./commands";
import { ago, percent, shares, signedPrice } from "./format";

const stocks = [
  { symbol: "HDFCBANK", name: "HDFC Bank" },
  { symbol: "SBIN", name: "State Bank of India" },
  { symbol: "M&M", name: "Mahindra & Mahindra" },
];

test("commands open screens, a new trade or a stock", () => {
  expect(readCommand("log", stocks)).toEqual({ tab: "log" });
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
