import { expect, test } from "vitest";
import { dateTime, estimatedCharges, inR, istNow, pointsDown, rupees, signedRupees, suggestedExpiry, toPaise } from "./format";

test("rupees use Indian grouping and a real minus sign", () => {
  expect(rupees(1_23_456_00)).toBe("₹1,23,456");
  expect(rupees(-1_071_50)).toBe("−₹1,071");
  expect(signedRupees(585_00)).toBe("+₹585");
  expect(signedRupees(20)).toBe("₹0");
});

test("typed prices become whole paise", () => {
  expect(toPaise("150.05")).toBe(150_05);
  expect(toPaise("26,000")).toBe(26_000_00);
  expect(toPaise(" ")).toBeNull();
  for (const bad of ["abc", "1.2.3", "1e5", "-", "."]) expect(toPaise(bad)).toBeNaN();
});

test("a stop limit is never rounded up", () => {
  expect(pointsDown(28_59)).toBe("28.5");
});

test("a tiny loss is not shown as minus zero", () => {
  expect(inR(-0.001)).toBe("0.00R");
  expect(inR(-1)).toBe("−1.00R");
});

test("charges match the server's estimate", () => {
  expect(estimatedCharges(65, 150_00, 150_00)).toBe(70_21);
  expect(estimatedCharges(65, 250_00, 278_00)).toBe(89_02);
});

test("times show as stored, whatever this computer's time zone", () => {
  expect(dateTime("2026-12-28T10:05:00")).toContain("10:05");
  expect(istNow(Date.UTC(2026, 11, 28, 20, 0))).toBe("2026-12-29T01:30");
});

test("expiry follows the Wednesday-to-Friday and Monday-to-Tuesday rule", () => {
  expect(suggestedExpiry("2026-12-28")).toBe("2027-01-05"); // Monday
  expect(suggestedExpiry("2026-12-29")).toBe("2027-01-05"); // Tuesday
  expect(suggestedExpiry("2026-12-30")).toBe("2027-01-05"); // Wednesday
  expect(suggestedExpiry("2027-01-01")).toBe("2027-01-05"); // Friday
});
