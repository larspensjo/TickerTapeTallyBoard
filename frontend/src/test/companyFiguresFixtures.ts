import type {
  Figure,
  FigureReasonCode,
  HoldingsFundamentals,
  QuarterValuation,
  ReportDate,
} from "../api/types";

export function unavailableFigure(
  code: FigureReasonCode = "no_fundamentals_source",
): Figure {
  return {
    certainty: "unavailable",
    value: null,
    reasons: [{ code }],
  };
}
export function quarterValuation(
  date: string,
  overrides: Partial<QuarterValuation> = {},
): QuarterValuation {
  return {
    price: { date, close: "106.7", currency: "EUR" },
    fx_conversion: null,
    pe: { certainty: "complete", value: "18.274", reasons: [] },
    ps: { certainty: "complete", value: "6.456", reasons: [] },
    ...overrides,
  };
}
export function reportDate(overrides: Partial<ReportDate> = {}): ReportDate {
  return {
    certainty: "unavailable",
    basis: null,
    date: null,
    days_until: null,
    period_end: null,
    observed_between: null,
    reasons: [{ code: "too_few_quarters" }],
    ...overrides,
  };
}
export function holdingsFundamentals(): HoldingsFundamentals {
  return {
    pe: unavailableFigure(),
    ps: unavailableFigure(),
    next_report: reportDate(),
  };
}
