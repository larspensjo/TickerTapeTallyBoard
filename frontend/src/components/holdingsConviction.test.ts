import { describe, expect, it } from "vitest";
import type {
  AvailabilityValue,
  Conviction,
  ConvictionTarget,
  Holding,
} from "../api/types";
import { holdingsFundamentals } from "../test/companyFiguresFixtures";
import {
  type ConvictionEditState,
  type ConvictionEdits,
  convictionEditsReducer,
  convictionEditsStatus,
  convictionEditsToChanges,
  droppedConvictionNote,
  effectiveConviction,
  gapBarGeometry,
  holdingConvictionSearchText,
  holdingValueSortField,
  initialConvictionEditState,
  TARGET_GAP_BAR_CLAMP_PERCENT,
  targetGapBar,
  targetGapPercentField,
  targetStatusRank,
  watchlistTargetsHint,
  withSavedConvictions,
} from "./holdingsConviction";

function holding(id: number, conviction: Conviction): Holding {
  const money = { status: "available", value: "0.00" } as const;
  return {
    instrument: {
      id,
      symbol: `S${id}`,
      ticker: `S${id}`,
      exchange: "STO",
      name: `Name ${id}`,
      type: "Stock",
      currency: "SEK",
      conviction,
    },
    quantity: 1,
    cost_basis_native: "100.00",
    average_cost_native: "100.00",
    base: {
      status: "available",
      cost_basis_base: "100.00",
      average_cost_base: "100.00",
      fee_component_base: "0.00",
    },
    valuation: {
      market_value_base: money,
      unrealized_gain_base: money,
      unrealized_gain_percent: money,
      day_change_base: money,
    },
    conviction_target: {
      conviction,
      status: "below",
      target_value_base: { status: "available", value: "100.00" },
      target_gap_base: { status: "available", value: "-10.00" },
      target_gap_percent: { status: "available", value: "-10.00" },
    },
    row_kind: "open",
    fundamentals: holdingsFundamentals(),
  };
}

const edit = (to: Conviction, from: Conviction = "Other") => ({
  name: "Alpha",
  from,
  to,
  revision: "a:5",
});

describe("conviction edits reducer", () => {
  const staged = (edits: ConvictionEdits): ConvictionEditState => ({
    ...initialConvictionEditState,
    edits,
  });
  const stage = (
    instrumentId: number,
    conviction: Conviction,
    revision = "a:5",
  ) =>
    ({
      type: "stage",
      instrumentId,
      name: "Alpha",
      saved: "Other",
      conviction,
      revision,
    }) as const;
  const received = (revision: string, holdings: Holding[]) =>
    ({ type: "allHoldingsReceived", revision, holdings }) as const;
  const saved = convictionEditsReducer(staged({ 1: edit("High") }), {
    type: "saved",
    changes: [
      { instrument_id: 1, conviction: "High", expected_conviction: "Other" },
    ],
    revision: "a:7",
  });

  it("stages a change with the value it replaces, without mutating", () => {
    const before = staged({ 1: edit("High") });
    const state = convictionEditsReducer(before, stage(2, "Low"));
    expect(state.edits).toEqual({ 1: edit("High"), 2: edit("Low") });
    expect(before).toEqual(staged({ 1: edit("High") }));
  });

  it("clears a pending change when the saved value is re-selected", () => {
    const state = convictionEditsReducer(
      staged({ 1: edit("High") }),
      stage(1, "Other"),
    );
    expect(state.edits).toEqual({});
  });

  it("discards all staged changes", () => {
    expect(
      convictionEditsReducer(staged({ 1: edit("High"), 2: edit("Low") }), {
        type: "discard",
      }).edits,
    ).toEqual({});
  });

  it("keeps an edit only while the value it replaces still stands", () => {
    const state = convictionEditsReducer(
      staged({
        1: edit("High"),
        2: edit("Low"),
        3: edit("Medium"),
        4: edit("Low"),
      }),
      received("a:6", [
        holding(1, "High"),
        holding(2, "Other"),
        holding(3, "Low"),
      ]),
    );
    expect(state.edits).toEqual({ 2: edit("Low") });
    expect(state.dropped.map(droppedConvictionNote)).toEqual([
      "Alpha was changed to Low elsewhere, so your unsaved Medium was dropped.",
      "Alpha no longer exists, so your unsaved Low was dropped.",
    ]);
  });

  it("leaves the state alone when no edit is affected", () => {
    const before = staged({ 1: edit("High") });
    expect(
      convictionEditsReducer(before, received("a:6", [holding(1, "Other")])),
    ).toBe(before);
  });

  it.each([
    ["another value", [holding(1, "Low")]],
    ["the wanted value", [holding(1, "High")]],
    ["no such instrument", []],
  ])("ignores older data that shows %s", (_name, holdings) => {
    const before = staged({ 1: edit("High") });
    expect(convictionEditsReducer(before, received("a:4", holdings))).toBe(
      before,
    );
  });

  it("drops edits of another ledger, even where id and value agree", () => {
    const before = staged({ 1: edit("High") });
    const note =
      "Alpha belongs to another ledger than the one now open, so your unsaved High was dropped.";
    const arrived = convictionEditsReducer(
      before,
      received("b:1", [holding(1, "Other")]),
    );
    expect(arrived.edits).toEqual({});
    expect(arrived.dropped.map(droppedConvictionNote)).toEqual([note]);

    const editedThere = convictionEditsReducer(before, stage(2, "Low", "b:1"));
    expect(Object.keys(editedThere.edits)).toEqual(["2"]);
    expect(editedThere.dropped.map(droppedConvictionNote)).toEqual([note]);
  });

  it("forgets the note about an instrument that is edited again", () => {
    const dropped = convictionEditsReducer(
      staged({ 1: edit("High") }),
      received("a:6", [holding(1, "Low")]),
    );
    expect(dropped.dropped).toHaveLength(1);
    expect(convictionEditsReducer(dropped, stage(1, "Medium")).dropped).toEqual(
      [],
    );
  });

  it("shows saved values over all data from before the save", () => {
    const shown = (revision: string) =>
      withSavedConvictions(revision, [holding(1, "Medium")], saved.justSaved)[0]
        .instrument.conviction;
    expect(saved.edits).toEqual({});
    expect(["a:5", "a:6", "a:7", "b:1"].map(shown)).toEqual([
      "High",
      "High",
      "Medium",
      "Medium",
    ]);
  });

  it("judges an edit made after a save only by data that contains the save", () => {
    const again = convictionEditsReducer(saved, {
      ...stage(1, "Other"),
      saved: "High",
    });
    // A price refresh that overlapped the save: newer than the screen, older
    // than the save, and still showing the value the user now wants back.
    expect(
      convictionEditsReducer(again, received("a:6", [holding(1, "Other")])),
    ).toBe(again);
    expect(
      convictionEditsReducer(again, received("a:7", [holding(1, "Other")]))
        .edits,
    ).toEqual({});
  });
});

describe("conviction edits serialization", () => {
  it("sends each change with the value it expects to replace", () => {
    expect(
      convictionEditsToChanges({ 3: edit("Medium"), 7: edit("Low", "High") }),
    ).toEqual([
      { instrument_id: 3, conviction: "Medium", expected_conviction: "Other" },
      { instrument_id: 7, conviction: "Low", expected_conviction: "High" },
    ]);
  });
});

describe("conviction edits status", () => {
  const holdings = [holding(1, "Other"), holding(2, "Other")];
  const change = (instrument_id: number) =>
    ({
      instrument_id,
      conviction: "High",
      expected_conviction: "Other",
    }) as const;

  it("is empty when nothing is unsaved", () => {
    expect(convictionEditsStatus([], holdings, new Set([1]))).toBeNull();
  });

  it("counts one or several changes in the visible rows", () => {
    const visible = new Set([1, 2]);
    expect(convictionEditsStatus([change(1)], holdings, visible)).toBe(
      "1 unsaved change",
    );
    expect(
      convictionEditsStatus([change(1), change(2)], holdings, visible),
    ).toBe("2 unsaved changes");
  });

  it("separates rows the filter hides from rows missing from the list", () => {
    expect(
      convictionEditsStatus(
        [change(1), change(2), change(3)],
        holdings,
        new Set([1]),
      ),
    ).toBe("3 unsaved changes: 1 hidden by the filter, 1 not in this list");
  });
});

describe("effective conviction", () => {
  it("prefers a staged edit over the saved value", () => {
    const h = holding(1, "Other");
    expect(effectiveConviction(h, {})).toBe("Other");
    expect(effectiveConviction(h, { 1: edit("High") })).toBe("High");
  });
});

describe("sort ranks and tones", () => {
  it("gives a stable rank to each target status", () => {
    expect(targetStatusRank("below")).toBeLessThan(targetStatusRank("above"));
    expect(targetStatusRank("above")).toBeLessThan(
      targetStatusRank("unavailable"),
    );
  });
});

function target(
  status: ConvictionTarget["status"],
  value: string | null,
  gap: string | null,
  gapPercent: string | null,
): ConvictionTarget {
  return {
    conviction: "High",
    status,
    target_value_base: value
      ? { status: "available", value }
      : { status: "unavailable", reasons: ["no_target"] },
    target_gap_base: gap
      ? { status: "available", value: gap }
      : { status: "unavailable", reasons: ["no_target"] },
    target_gap_percent: gapPercent
      ? { status: "available", value: gapPercent }
      : { status: "unavailable", reasons: ["no_target"] },
  };
}

describe("target gap bar", () => {
  it("puts an above-target gap on the right, proportional to the gap percent", () => {
    const bar = targetGapBar(target("above", "2000.00", "500.00", "25.00"));
    expect(bar).toEqual({
      side: "above",
      widthPercent: 25,
      tooltip: "Target SEK 2,000.00\nGap SEK 500.00 (25.00%)\nAbove",
    });
  });

  it("puts a below-target gap on the left", () => {
    const bar = targetGapBar(target("below", "2000.00", "-717.00", "-35.85"));
    expect(bar?.side).toBe("below");
    expect(bar?.widthPercent).toBeCloseTo(35.85);
  });

  it("clamps gaps beyond +/-50% to a full half-bar", () => {
    expect(
      targetGapBar(target("above", "1000.00", "800.00", "80.00"))?.widthPercent,
    ).toBe(50);
    expect(
      targetGapBar(target("below", "1000.00", "-900.00", "-90.00"))
        ?.widthPercent,
    ).toBe(50);
  });

  it("renders an on-target gap as the bare axis", () => {
    const bar = targetGapBar(target("on_target", "1000.00", "0.00", "0.00"));
    expect(bar?.side).toBe("on_target");
    expect(bar?.widthPercent).toBe(0);
  });

  it("returns null when no gap can be computed", () => {
    expect(targetGapBar(target("no_target", null, null, null))).toBeNull();
  });

  it("sorts the target column by the signed gap percent", () => {
    const field = targetGapPercentField(
      target("below", "2000.00", "-717.00", "-35.85"),
    );
    expect(field).toEqual({ status: "available", value: "-35.85" });
  });
});

describe("gapBarGeometry", () => {
  it("maps sign to side and clamps magnitude to the half-track", () => {
    expect(gapBarGeometry(0)).toEqual({ side: "on_target", widthPercent: 0 });
    expect(gapBarGeometry(25)).toEqual({ side: "above", widthPercent: 25 });
    expect(gapBarGeometry(-25)).toEqual({ side: "below", widthPercent: 25 });
    expect(gapBarGeometry(TARGET_GAP_BAR_CLAMP_PERCENT * 3)).toEqual({
      side: "above",
      widthPercent: 50,
    });
  });
});

describe("search text", () => {
  it("includes conviction and target status", () => {
    const text = holdingConvictionSearchText(holding(1, "Medium"));
    expect(text).toContain("Medium");
    expect(text).toContain("Below");
  });
});

describe("holdings value sort", () => {
  it("sorts watchlist rows as zero while leaving open holdings unchanged", () => {
    const open = holding(1, "High");
    const watchlistBase = holding(2, "Low");
    const valuation = watchlistBase.valuation;
    if (valuation == null) {
      throw new Error("expected valuation for test fixture");
    }
    const watchlist: Holding = {
      ...watchlistBase,
      quantity: 0,
      cost_basis_native: null,
      average_cost_native: null,
      base: null,
      valuation: {
        ...valuation,
        market_value_base: { status: "available", value: "0.00" },
      },
      row_kind: "watchlist",
      fundamentals: holdingsFundamentals(),
    };

    expect(holdingValueSortField(open)).toEqual({
      status: "available",
      value: "0.00",
    } satisfies AvailabilityValue<string>);
    expect(holdingValueSortField(watchlist)).toEqual({
      status: "available",
      value: "0.00",
    } satisfies AvailabilityValue<string>);
  });
});

describe("watchlist hint", () => {
  it("formats the hidden watchlist count as a hint", () => {
    expect(watchlistTargetsHint(0)).toBeNull();
    expect(watchlistTargetsHint(1)).toBe(
      "Targets include 1 watchlist instruments",
    );
    expect(watchlistTargetsHint(12)).toBe(
      "Targets include 12 watchlist instruments",
    );
  });
});
