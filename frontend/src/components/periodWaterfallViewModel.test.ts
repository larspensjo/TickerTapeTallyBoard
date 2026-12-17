import { describe, expect, it } from "vitest";
import {
  gainsResponse,
  money,
  periodBlock,
  periodTotals,
  unavailablePeriodBlock,
} from "../test/periodWaterfallFixtures";
import { periodDividendCaveatApplies } from "./portfolioValueViewModel";
import { periodWaterfallView } from "./waterfallViewModel";

describe("periodWaterfallView", () => {
  // Red until Phase 5b (recorded on 740b5f8): periodWaterfallView throws not implemented.
  it.fails("period rows run from start value to end value", () => {
    const block = periodBlock();
    const { rows } = periodWaterfallView(
      block,
      periodTotals(block),
      "money_weighted",
      "absolute",
    );

    expect(rows.map(({ label }) => label)).toEqual([
      "Value at start",
      "Bought",
      "Price effect",
      "FX effect",
      "Dividends",
      "Brokerage costs",
      "Taken out (sales, dividends)",
      "Value at end",
      "Total return",
    ]);
    expect(rows[1]).toMatchObject({
      kind: "flow",
      direction: null,
      value: money("50.00"),
    });
    expect(rows[6]).toMatchObject({
      kind: "flow",
      direction: null,
      value: money("-41.00"),
    });
    expect(rows[5].value).toEqual(money("-3.00"));
    const levels = [0, 100, 150, 178, 171, 182, 179, 138];
    expect(rows.slice(0, 7).map(({ span }) => span)).toEqual(
      levels.slice(1).map((to, i) => ({ from: levels[i], to })),
    );
    expect(rows[7]).toMatchObject({
      kind: "subtotal",
      value: block.end_value_base,
      span: { to: 138 },
    });
  });

  // Red until Phase 5b (recorded on 740b5f8): periodWaterfallView throws not implemented.
  it.fails("total row floats from start plus bought and stacks the four gain steps", () => {
    const block = periodBlock();
    const { rows } = periodWaterfallView(
      block,
      periodTotals(block),
      "money_weighted",
      "absolute",
    );
    const total = rows.at(-1);

    expect(total).toMatchObject({
      kind: "total",
      value: block.total_return_base,
      span: { from: 150, to: 179 },
    });
    expect(
      total?.stackedSegments?.map(({ direction, span }) => ({
        direction,
        span,
      })),
    ).toEqual([
      { direction: "up", span: { from: 150, to: 178 } },
      { direction: "down", span: { from: 178, to: 171 } },
      { direction: "up", span: { from: 171, to: 182 } },
      { direction: "down", span: { from: 182, to: 179 } },
    ]);
  });

  // Red until Phase 5b (recorded on 740b5f8): periodWaterfallView throws not implemented.
  it.fails("rounding differences are shown, never absorbed", () => {
    const zero = money("0.00");
    const rounded = periodBlock({
      start_value_base: money("10.00"),
      bought_base: zero,
      price_effect_base: zero,
      fx_effect_base: zero,
      income_base: zero,
      brokerage_base: zero,
      taken_out_base: zero,
      end_value_base: money("10.01"),
      total_return_base: zero,
    });
    const view = (block: typeof rounded) =>
      periodWaterfallView(block, periodTotals(block), "simple", "absolute");

    // At full precision, 10.004 + 0.002 = 10.006.
    const runningRows = view(rounded).rows;
    expect(runningRows.slice(-3).map(({ label }) => label)).toEqual([
      "Rounding",
      "Value at end",
      "Total return",
    ]);
    expect(runningRows.at(-3)).toMatchObject({
      kind: "flow",
      direction: null,
      value: money("0.01"),
      span: { from: 10, to: 10.01 },
    });
    expect(
      runningRows.find(({ label }) => label === "FX effect")?.value,
    ).toEqual(zero);
    expect(
      runningRows.find(({ label }) => label === "Taken out (sales, dividends)")
        ?.value,
    ).toEqual(zero);
    expect(
      runningRows
        .at(-1)
        ?.stackedSegments?.filter(({ direction }) => direction === null) ?? [],
    ).toHaveLength(0);

    // At full precision, 9.996 + 0.004 price + 0.004 FX = 10.004.
    const totalRows = view({
      ...rounded,
      end_value_base: money("10.00"),
      total_return_base: money("0.01"),
    }).rows;
    expect(totalRows.some(({ label }) => label === "Rounding")).toBe(false);
    expect(totalRows.at(-1)?.stackedSegments?.at(-1)).toMatchObject({
      direction: null,
      span: { from: 10, to: 10.01 },
    });
    expect(totalRows.find(({ label }) => label === "FX effect")?.value).toEqual(
      zero,
    );

    const exactRows = view(periodBlock()).rows;
    expect(exactRows.some(({ label }) => label === "Rounding")).toBe(false);
    expect(exactRows.at(-1)?.stackedSegments).toHaveLength(4);
  });

  // Red until Phase 5b (recorded on 740b5f8): periodWaterfallView throws not implemented.
  it.fails("only the total row has a percent, and the caption names the method", () => {
    const block = periodBlock();
    for (const [method, kind, name, percent] of [
      ["money_weighted", "absolute", "Money-weighted", "12.34"],
      ["simple", "absolute", "Simple", "19.33"],
      ["modified_dietz", "absolute", "Modified Dietz", "15.60"],
      ["modified_dietz", "annualised", "Modified Dietz", "16.70"],
    ] as const) {
      const totals = periodTotals(block, money(percent));
      const view = periodWaterfallView(block, totals, method, kind);

      expect(view.rows.at(-1)?.percent).toEqual(totals.total_return_percent);
      expect(view.rows.slice(0, -1).map(({ percent }) => percent)).toEqual(
        Array(view.rows.length - 1).fill(null),
      );
      expect(view.percentHeading).toBe("% return");
      expect(view.caption).toContain(name);
      expect(view.caption.includes("annualised")).toBe(kind === "annualised");
    }
  });

  // Red until Phase 5b (recorded on 740b5f8): periodWaterfallView throws not implemented.
  it.fails("unavailable amounts stay unavailable", () => {
    const block = unavailablePeriodBlock();
    const totals = periodTotals(block, block.total_return_base);
    const { rows } = periodWaterfallView(block, totals, "simple", "absolute");

    expect(rows).toHaveLength(9);
    for (const row of rows) {
      expect(row.value).toEqual(block.total_return_base);
      expect(row.span).toBeNull();
    }
    expect(rows.at(-1)?.percent).toEqual(totals.total_return_percent);
  });
});

// Red until Phase 5b (recorded on 740b5f8): periodDividendCaveatApplies throws not implemented.
it.fails("dividend caveat follows period income", () => {
  for (const income of ["11.00", "-11.00"]) {
    expect(
      periodDividendCaveatApplies(
        gainsResponse({}, periodBlock({ income_base: money(income) })),
      ),
    ).toBe(true);
  }
  expect(
    periodDividendCaveatApplies(
      gainsResponse({}, periodBlock({ income_base: money("0.00") })),
    ),
  ).toBe(false);
  expect(
    periodDividendCaveatApplies(gainsResponse({}, unavailablePeriodBlock())),
  ).toBe(false);
  expect(periodDividendCaveatApplies(undefined)).toBe(false);
});
