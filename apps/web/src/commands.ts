import type { Quote } from "./api";

export type Tab = "dashboard" | "nifty" | "stocks" | "options" | "smc" | "log" | "exits" | "review" | "settings";
export type Command = { tab: Tab } | { stock: string } | { newTrade: true };

export const TABS: { tab: Tab; label: string; word: string }[] = [
  { tab: "dashboard", label: "Dashboard", word: "DASH" },
  { tab: "nifty", label: "Nifty", word: "NIFTY" },
  { tab: "stocks", label: "Stocks", word: "STOCKS" },
  { tab: "options", label: "Options", word: "OPTIONS" },
  { tab: "smc", label: "SMC", word: "SMC" },
  { tab: "log", label: "Trade log", word: "LOG" },
  { tab: "exits", label: "Auto exits", word: "EXITS" },
  { tab: "review", label: "Review", word: "REVIEW" },
  { tab: "settings", label: "Settings", word: "SET" },
];

/** Works out what was typed: a screen, "NEW", or a stock by symbol or name. */
export function readCommand(text: string, stocks: Pick<Quote, "symbol" | "name">[]): Command | undefined {
  const typed = text.trim().toUpperCase();
  if (!typed) return undefined;
  if (typed === "NEW") return { newTrade: true };
  const screen = TABS.find((t) => t.word === typed || t.label.toUpperCase() === typed);
  if (screen) return { tab: screen.tab };
  const match =
    stocks.find((s) => s.symbol === typed) ??
    stocks.find((s) => s.symbol.startsWith(typed)) ??
    stocks.find((s) => s.name.toUpperCase().includes(typed));
  return match && { stock: match.symbol };
}
