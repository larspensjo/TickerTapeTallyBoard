import { expect, it } from "vitest";
import { gainsScope } from "./gainsScopeViewModel";

const ytd = {
  preset: "ytd",
  startDate: "2026-01-01",
  endDate: "2026-12-22",
} as const;

it("names the period for the totals and income, and purchase for the rows", () => {
  expect(gainsScope(ytd, "2026-12-22")).toEqual({
    heading: "Portfolio gains, year to date",
    rowsNote:
      "Each holding: gains since purchase, through 2026-12-22, plus income (year to date). The bottom row adds up the holdings shown.",
    incomeDetail: "year to date",
    dayChangeDate: null,
  });
});

it("dates the day change when the range ended earlier", () => {
  const past = {
    preset: "custom",
    startDate: "2026-01-01",
    endDate: "2026-06-30",
  } as const;
  expect(gainsScope(past, "2026-12-22")).toMatchObject({
    heading: "Portfolio gains, 2026-01-01 to 2026-06-30",
    dayChangeDate: "2026-06-30",
  });
  expect(gainsScope(past, null).dayChangeDate).toBeNull();
});

it("claims no period or date for figures from an earlier selection", () => {
  expect(gainsScope(null, "2026-12-22")).toEqual({
    heading: "Portfolio gains",
    rowsNote:
      "Each holding: gains since purchase, plus income for the period. The bottom row adds up the holdings shown.",
    incomeDetail: "in period",
    dayChangeDate: null,
  });
});
