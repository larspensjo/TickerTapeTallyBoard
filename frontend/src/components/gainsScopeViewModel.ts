import {
  type ChartHeadingPeriod,
  periodHeading,
} from "./portfolioValueViewModel";

export interface GainsScope {
  heading: string;
  rowsNote: string;
  incomeDetail: string;
  /** Set when the day change is for a day before today's valuation date. */
  dayChangeDate: string | null;
}

/** Says what each Gains figure covers. The totals cover the period; the rows
 * hold gains since purchase plus the period's income. A null period means the
 * figures shown belong to an earlier selection, so no period is named. */
export function gainsScope(
  period: ChartHeadingPeriod | null,
  valuationDate: string | null,
): GainsScope {
  const name = periodHeading(period);
  const endDate = period?.endDate ?? null;
  const through = endDate ? `, through ${endDate}` : "";
  const income = `plus income${name ? ` (${name})` : " for the period"}`;

  return {
    heading: name ? `Portfolio gains, ${name}` : "Portfolio gains",
    rowsNote: `Each holding: gains since purchase${through}, ${income}. The bottom row adds up the holdings shown.`,
    incomeDetail: name || "in period",
    dayChangeDate:
      endDate && valuationDate && endDate < valuationDate ? endDate : null,
  };
}
