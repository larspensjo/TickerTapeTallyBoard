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
  effectiveConviction,
  gapBarGeometry,
  hasConvictionEdits,
  holdingConvictionSearchText,
  holdingValueSortField,
  initialConvictionEditState,
  pendingConvictionChanges,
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

describe("conviction edits reducer", () => {
  const staged = (edits: ConvictionEdits): ConvictionEditState => ({
    edits,
    justSaved: null,
  });

  it("stages a change that differs from the saved value", () => {
    const state = convictionEditsReducer(initialConvictionEditState, {
      type: "stage",
      instrumentId: 1,
      saved: "Other",
      conviction: "High",
    });
    expect(state.edits).toEqual({ 1: "High" });
    expect(hasConvictionEdits(state.edits)).toBe(true);
  });

  it("clears a pending change when the saved value is re-selected", () => {
    const state = convictionEditsReducer(staged({ 1: "High" }), {
      type: "stage",
      instrumentId: 1,
      saved: "Other",
      conviction: "Other",
    });
    expect(state.edits).toEqual({});
    expect(hasConvictionEdits(state.edits)).toBe(false);
  });

  it("discards all staged changes", () => {
    expect(
      convictionEditsReducer(staged({ 1: "High", 2: "Low" }), {
        type: "discard",
      }).edits,
    ).toEqual({});
  });

  it("does not mutate the previous state", () => {
    const before = staged({ 1: "High" });
    convictionEditsReducer(before, {
      type: "stage",
      instrumentId: 2,
      saved: "Other",
      conviction: "Low",
    });
    expect(before).toEqual(staged({ 1: "High" }));
  });

  it("drops edits that arriving data matches and keeps the unlisted ones", () => {
    const state = convictionEditsReducer(
      staged({ 1: "High", 2: "Low", 3: "Medium" }),
      {
        type: "holdingsReceived",
        revision: "2",
        holdings: [holding(1, "High"), holding(2, "Other")],
      },
    );
    expect(state.edits).toEqual({ 2: "Low", 3: "Medium" });
  });

  it("shows saved values over old data until newer data arrives", () => {
    const old = [holding(1, "Other")];
    const saved = convictionEditsReducer(staged({ 1: "High" }), {
      type: "saved",
      changes: [{ instrument_id: 1, conviction: "High" }],
      shownRevision: "1",
    });
    expect(saved.edits).toEqual({});
    expect(
      withSavedConvictions(old, saved.justSaved)[0].instrument.conviction,
    ).toBe("High");

    const same = convictionEditsReducer(saved, {
      type: "holdingsReceived",
      revision: "1",
      holdings: old,
    });
    expect(same).toBe(saved);

    const newer = convictionEditsReducer(saved, {
      type: "holdingsReceived",
      revision: "2",
      holdings: [holding(1, "Medium")],
    });
    expect(newer.justSaved).toBeNull();
  });
});

describe("conviction edits serialization", () => {
  it("converts staged edits into API changes", () => {
    const changes = convictionEditsToChanges({ 3: "Medium", 7: "Low" });
    expect(changes).toEqual([
      { instrument_id: 3, conviction: "Medium" },
      { instrument_id: 7, conviction: "Low" },
    ]);
  });

  it("drops staged edits that already match the saved conviction", () => {
    // Instrument 1's saved value is "Other" (from the holding factory), so a
    // staged "Other" is a no-op; a staged "High" is a real change.
    const holdings = [holding(1, "Other"), holding(2, "Other")];
    const changes = pendingConvictionChanges(
      { 1: "Other", 2: "High" },
      holdings,
    );
    expect(changes).toEqual([{ instrument_id: 2, conviction: "High" }]);
  });
});

describe("conviction edits status", () => {
  const holdings = [holding(1, "Other"), holding(2, "Other")];
  const change = (instrument_id: number) =>
    ({ instrument_id, conviction: "High" }) as const;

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
    expect(effectiveConviction(h, { 1: "High" })).toBe("High");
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
