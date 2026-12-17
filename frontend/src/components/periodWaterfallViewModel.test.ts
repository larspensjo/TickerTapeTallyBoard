import { describe, expect, it } from "vitest";
import {
  money,
  periodBlock,
  periodTotals,
  unavailablePeriodBlock,
} from "../test/periodWaterfallFixtures";
import { periodWaterfallView } from "./waterfallViewModel";

const gainStepKeys = ["price", "fx", "income", "brokerage"];

describe("periodWaterfallView", () => {
  it("gain steps run from zero to total return", () => {
    const block = periodBlock();
    const { rows } = periodWaterfallView(
      block,
      periodTotals(block),
      "money_weighted",
      "absolute",
    );

    expect(rows.map(({ key }) => key)).toEqual([
      ...gainStepKeys,
      "total-return",
    ]);
    const steps = rows.slice(0, -1);
    const gainSegments = [
      { direction: "up", span: { from: 0, to: 28 } },
      { direction: "down", span: { from: 28, to: 21 } },
      { direction: "up", span: { from: 21, to: 32 } },
      { direction: "down", span: { from: 32, to: 29 } },
    ];
    expect(steps.map(({ direction, span }) => ({ direction, span }))).toEqual(
      gainSegments,
    );
    expect(steps.at(-1)?.value).toEqual(money("-3.00"));

    const total = rows.at(-1);
    expect(total).toMatchObject({
      kind: "total",
      value: block.total_return_base,
      span: { from: 0, to: 29 },
    });
    expect(
      total?.stackedSegments?.map(({ direction, span }) => ({
        direction,
        span,
      })),
    ).toEqual(gainSegments);
  });

  it("money moved is one summary, not rows", () => {
    const block = periodBlock();
    const { flowSummary } = periodWaterfallView(
      block,
      periodTotals(block),
      "simple",
      "absolute",
    );

    expect(flowSummary).toEqual([
      { key: "start", label: "Value at start", value: block.start_value_base },
      { key: "bought", label: "Bought", value: block.bought_base },
      {
        key: "taken-out",
        label: "Taken out (sales, dividends)",
        value: block.taken_out_base,
      },
      { key: "end", label: "Value at end", value: block.end_value_base },
    ]);
  });

  it("rounding stays visible", () => {
    const exact = periodBlock();
    const view = (block: typeof exact) =>
      periodWaterfallView(block, periodTotals(block), "simple", "absolute");

    // Gain rounding only: Total return 29.01 reconciles 100 + 50 + 29.01 - 41
    // with the end value, so the cent appears once, among the bars.
    const gainRounding = view({
      ...exact,
      total_return_base: money("29.01"),
      end_value_base: money("138.01"),
    });
    expect(gainRounding.rows.at(-2)).toMatchObject({
      key: "rounding",
      label: "Rounding",
      kind: "flow",
      direction: null,
      value: money("0.01"),
      percent: null,
      span: { from: 29, to: 29.01 },
    });
    expect(gainRounding.rows.at(-1)?.stackedSegments?.at(-1)).toMatchObject({
      key: "rounding",
      direction: null,
      span: { from: 29, to: 29.01 },
    });
    expect(gainRounding.rows.find(({ key }) => key === "fx")?.value).toEqual(
      exact.fx_effect_base,
    );
    expect(gainRounding.flowSummary.some(({ key }) => key === "rounding")).toBe(
      false,
    );

    const flowRounding = view({ ...exact, end_value_base: money("138.01") });
    expect(flowRounding.flowSummary.at(-1)).toEqual({
      key: "rounding",
      label: "Rounding",
      value: money("0.01"),
    });
    expect(flowRounding.rows.find(({ key }) => key === "fx")?.value).toEqual(
      exact.fx_effect_base,
    );
    expect(flowRounding.rows.some(({ key }) => key === "rounding")).toBe(false);
    expect(flowRounding.rows.at(-1)?.stackedSegments).toHaveLength(4);

    // A Total return that does not reconcile with the end value shows the
    // money-moved difference in the summary.
    const unreconciled = view({ ...exact, total_return_base: money("29.01") });
    expect(unreconciled.flowSummary.at(-1)).toEqual({
      key: "rounding",
      label: "Rounding",
      value: money("-0.01"),
    });

    const noRounding = view(exact);
    expect(noRounding.rows.some(({ key }) => key === "rounding")).toBe(false);
    expect(noRounding.flowSummary.some(({ key }) => key === "rounding")).toBe(
      false,
    );
    expect(noRounding.rows.at(-1)?.stackedSegments).toHaveLength(4);
  });

  it("each gain step has a percent of start plus bought", () => {
    const block = periodBlock({
      start_value_base: money("6252064.93"),
      bought_base: money("0.00"),
      price_effect_base: money("26595.70"),
      fx_effect_base: money("-700.00"),
      income_base: money("1100.00"),
      brokerage_base: money("3000.00"),
      taken_out_base: money("3700000.00"),
      end_value_base: money("2576060.63"),
      total_return_base: money("23995.70"),
    });
    for (const [method, kind, name, percent] of [
      ["money_weighted", "absolute", "Money-weighted", "12.34"],
      ["simple", "absolute", "Simple", "19.33"],
      ["modified_dietz", "absolute", "Modified Dietz", "15.60"],
      ["modified_dietz", "annualised", "Modified Dietz", "16.70"],
    ] as const) {
      const totals = periodTotals(block, money(percent));
      const view = periodWaterfallView(block, totals, method, kind);

      expect(view.rows.at(-1)?.percent).toEqual(totals.total_return_percent);
      expect(
        gainStepKeys.map(
          (step) => view.rows.find(({ key }) => key === step)?.percent,
        ),
      ).toEqual(["0.43", "-0.01", "0.02", "-0.05"].map(money));
      expect(view.percentHeading).toBe("% return");
      expect(view.caption).toMatch(/value at start plus bought/i);
      expect(view.caption).toContain("6,252,064.93 SEK");
      expect(view.caption).toContain(name);
      expect(view.caption.includes("annualised")).toBe(kind === "annualised");
    }

    const withBuys = periodBlock();
    const { rows } = periodWaterfallView(
      withBuys,
      periodTotals(withBuys),
      "simple",
      "absolute",
    );
    expect(rows.find(({ key }) => key === "price")?.percent).toEqual(
      money("18.67"),
    );
  });

  it("step percents are unavailable without a positive base", () => {
    const unavailable = unavailablePeriodBlock();
    for (const start of [
      money("-50.00"),
      money("-60.00"),
      unavailable.start_value_base,
    ]) {
      const block = periodBlock({ start_value_base: start });
      const totals = periodTotals(block);
      const { rows, caption } = periodWaterfallView(
        block,
        totals,
        "simple",
        "absolute",
      );

      expect(
        gainStepKeys.map(
          (step) => rows.find(({ key }) => key === step)?.percent,
        ),
      ).toEqual([null, null, null, null]);
      expect(rows.at(-1)?.percent).toEqual(totals.total_return_percent);
      expect(caption).toMatch(
        /^Step % needs a positive value at start plus bought\. Total return %/,
      );
    }
  });

  it("an all-unavailable money summary is left out", () => {
    const block = unavailablePeriodBlock();
    const { flowSummary } = periodWaterfallView(
      block,
      periodTotals(block),
      "simple",
      "absolute",
    );
    expect(flowSummary).toEqual([]);

    const partly = periodBlock({
      bought_base: unavailablePeriodBlock().bought_base,
    });
    expect(
      periodWaterfallView(partly, periodTotals(partly), "simple", "absolute")
        .flowSummary.length,
    ).toBeGreaterThan(0);
  });

  it("the bar domain spans only the gains", () => {
    const block = periodBlock({
      price_effect_base: money("-8.00"),
      fx_effect_base: money("14.00"),
      end_value_base: money("123.00"),
      total_return_base: money("14.00"),
    });
    const { minValue, maxValue } = periodWaterfallView(
      block,
      periodTotals(block),
      "simple",
      "absolute",
    );

    // The gain spans reach −8 and 17, with a little room at the right edge.
    expect(minValue).toBe(-8);
    expect(maxValue).toBeGreaterThanOrEqual(17);
    expect(maxValue).toBeLessThan(18);
  });

  it("unavailable amounts stay unavailable", () => {
    const block = unavailablePeriodBlock();
    const totals = periodTotals(block, block.total_return_base);
    const { rows } = periodWaterfallView(block, totals, "simple", "absolute");

    expect(rows.map(({ key }) => key)).toEqual(
      expect.arrayContaining([...gainStepKeys, "total-return"]),
    );
    for (const row of rows) {
      expect(row.value).toEqual(block.total_return_base);
      expect(row.span).toBeNull();
    }
    expect(rows.at(-1)?.percent).toEqual(totals.total_return_percent);
  });
});
