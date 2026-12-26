const rupeeFormat = new Intl.NumberFormat("en-IN", { maximumFractionDigits: 0 });
const pointFormat = new Intl.NumberFormat("en-IN", { minimumFractionDigits: 2, maximumFractionDigits: 2 });

const MINUS = "\u2212";

export function rupees(paise: number): string {
  const rounded = Math.round(paise / 100);
  return `${rounded < 0 ? MINUS : ""}₹${rupeeFormat.format(Math.abs(rounded))}`;
}

export function signedRupees(paise: number): string {
  return Math.round(paise / 100) > 0 ? `+${rupees(paise)}` : rupees(paise);
}

export function price(paise: number): string {
  return pointFormat.format(paise / 100);
}

/** One decimal, rounded down: a stop limit must never be rounded up. */
export function pointsDown(paise: number): string {
  return (Math.floor(paise / 10) / 10).toFixed(1);
}

/** The server's estimate, repeated here for the live sums while typing: see `estimated_charges` in Rust. */
export function estimatedCharges(quantity: number, buy: number, sell: number): number {
  const [bought, sold] = [buy * quantity, sell * quantity];
  return Math.ceil((4000 + 0.0003513 * (bought + sold)) * 1.18 + 0.00003 * bought + 0.0015 * sold);
}

export function inR(value: number): string {
  const text = Math.abs(value).toFixed(2);
  if (Number(text) === 0) return "0.00R";
  return `${value < 0 ? MINUS : "+"}${text}R`;
}

/** Reads a typed amount as paise. Empty is null; anything that isn't a number is NaN. */
export function toPaise(text: string): number | null {
  const clean = text.replaceAll(",", "").trim();
  if (clean === "") return null;
  return /^-?\d*\.?\d+$|^-?\d+\.$/.test(clean) ? Math.round(Number(clean) * 100) : Number.NaN;
}

export function fromPaise(paise: number | null): string {
  return paise === null ? "" : String(paise / 100);
}

export function dateTime(text: string): string {
  // Read as UTC and shown as UTC, so the wall-clock time stays as stored on any computer.
  return new Date(`${text}Z`).toLocaleString("en-IN", {
    timeZone: "UTC",
    weekday: "short",
    day: "numeric",
    month: "short",
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  });
}

export function date(text: string): string {
  return new Date(`${text}T00:00:00Z`).toLocaleDateString("en-IN", {
    timeZone: "UTC",
    day: "numeric",
    month: "short",
    year: "numeric",
  });
}

/** Current India time as `YYYY-MM-DDTHH:MM`. */
export function istNow(now = Date.now()): string {
  return new Date(now + 330 * 60_000).toISOString().slice(0, 16);
}

/**
 * The expiry your rules point to: this week's Tuesday from Wednesday to Friday, and next
 * week's on Monday and Tuesday. A holiday can move the real expiry, so it stays editable.
 */
export function suggestedExpiry(day: string): string {
  const d = new Date(`${day}T00:00:00Z`);
  let ahead = (2 - d.getUTCDay() + 7) % 7;
  if (ahead <= 1) ahead += 7;
  d.setUTCDate(d.getUTCDate() + ahead);
  return d.toISOString().slice(0, 10);
}

export function percent(value: number): string {
  const text = Math.abs(value).toFixed(2);
  if (Number(text) === 0) return "0.00%";
  return `${value < 0 ? MINUS : "+"}${text}%`;
}

export function signedPrice(paise: number): string {
  return `${paise < 0 ? MINUS : paise > 0 ? "+" : ""}${price(Math.abs(paise))}`;
}

/** Share counts in lakh and crore. */
export function shares(count: number): string {
  if (count >= 1_00_00_000) return `${(count / 1_00_00_000).toFixed(2)} Cr`;
  if (count >= 1_00_000) return `${(count / 1_00_000).toFixed(2)} L`;
  return rupeeFormat.format(count);
}

export function ago(utc: string, now = Date.now()): string {
  const minutes = Math.max(0, Math.round((now - Date.parse(utc)) / 60_000));
  if (minutes < 60) return `${minutes}m ago`;
  if (minutes < 48 * 60) return `${Math.floor(minutes / 60)}h ago`;
  return `${Math.floor(minutes / (24 * 60))}d ago`;
}
