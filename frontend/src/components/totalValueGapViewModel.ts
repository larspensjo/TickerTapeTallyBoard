import type { GainsRow, GainsSummary } from "../api/types";
import { isAvailable, reasonSummary } from "./valuationDisplay";

export interface TotalValueGap {
  text: string;
  detail: string;
  href: string;
}

/** Open holdings left out of the portfolio's total value, or null when it is
 * complete. The server leaves out a holding without a market value or a cost. */
export function totalValueGap(
  summary: GainsSummary | undefined,
  rows: GainsRow[] | undefined,
): TotalValueGap | null {
  const count = summary?.excluded_rows ?? 0;
  if (count === 0) return null;

  const left = (rows ?? []).filter(
    (row) =>
      row.position_status === "open" &&
      !(isAvailable(row.market_value_base) && isAvailable(row.cost_basis_base)),
  );
  const names = left.map((row) => {
    const reasons = [row.market_value_base, row.cost_basis_base].flatMap(
      (value) => (value.status === "unavailable" ? value.reasons : []),
    );
    const why = reasonSummary([...new Set(reasons)]);
    return why ? `${row.instrument.name} (${why})` : row.instrument.name;
  });

  return {
    text: `${count} ${count === 1 ? "holding" : "holdings"} not included`,
    detail: names.length
      ? `Not included in the total: ${names.join("; ")}`
      : "Not included in the total",
    href:
      count === 1 && left.length === 1
        ? `/asset/${left[0].instrument.id}`
        : "/holdings",
  };
}
