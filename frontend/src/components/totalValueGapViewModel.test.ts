import { describe, expect, it } from "vitest";
import type { GainsRow, GainsSummary } from "../api/types";
import { totalValueGap } from "./totalValueGapViewModel";

const known = { status: "available", value: "100.00" };
const missing = (...reasons: string[]) => ({ status: "unavailable", reasons });

function row(id: number, value: object, cost: object, status = "open") {
  return {
    instrument: { id, name: `Holding ${id}` },
    market_value_base: value,
    cost_basis_base: cost,
    position_status: status,
  } as GainsRow;
}

function summary(excluded_rows: number) {
  return { excluded_rows } as GainsSummary;
}

describe("totalValueGap", () => {
  it("is absent while loading and when every holding is counted", () => {
    expect(totalValueGap(undefined, undefined)).toBeNull();
    expect(totalValueGap(summary(0), [row(1, known, known)])).toBeNull();
  });

  it("names one holding, says why and links to it", () => {
    expect(
      totalValueGap(summary(1), [
        row(1, known, known),
        row(2, missing("missing_price"), known),
      ]),
    ).toEqual({
      text: "1 holding not included",
      detail: "Not included in the total: Holding 2 (Missing price)",
      href: "/asset/2",
    });
  });

  it("covers a missing cost, repeats no reason and ignores sold holdings", () => {
    const gap = totalValueGap(summary(2), [
      row(1, known, missing("missing_price")),
      row(2, missing("missing_price"), missing("missing_price")),
      row(3, missing("missing_price"), known, "closed"),
    ]);
    expect(gap).toEqual({
      text: "2 holdings not included",
      detail:
        "Not included in the total: Holding 1 (Missing price); Holding 2 (Missing price)",
      href: "/holdings",
    });
  });
});
