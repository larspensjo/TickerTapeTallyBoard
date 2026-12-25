import type {
  FundamentalsQuarter,
  FundamentalsSource,
  FxConversion,
  InstrumentFundamentals,
  QuarterValuation,
} from "../api/types";
import {
  type CompanyFigureView,
  companyFigureView,
  reportDateView,
} from "./companyFiguresViewModel";
import {
  formatCompactAmount,
  formatExchangeRate,
  formatGroupedNumber,
  formatUnitPrice,
} from "./valuationDisplay";

interface QuarterRatioView extends CompanyFigureView {
  compactText: string | null;
}

export interface QuarterBar {
  periodEnd: string;
  dateText: string;
  label: string;
  title: string;
  missing: boolean;
  negative: boolean;
  height: number;
  bottom: number;
  text: string;
  ratio: QuarterRatioView;
  ratioLabel: string;
}

const compactRatioFormatter = new Intl.NumberFormat("en-US", {
  notation: "compact",
  maximumSignificantDigits: 2,
});

function fxConversionNote(fx: FxConversion | null | undefined): string | null {
  if (!fx || fx.from === fx.to) return null;
  const rateDates =
    fx.from_rate_date !== fx.date || fx.to_rate_date !== fx.date
      ? `; rates from ${fx.from_rate_date} and ${fx.to_rate_date}`
      : "";
  return `Converted ${fx.from}→${fx.to} at ${formatExchangeRate(fx.rate)} (${fx.date})${rateDates}`;
}

function compactRatioText(figure: CompanyFigureView): string | null {
  const narrowLimit = 6 - figure.prefix.length;
  if (figure.text.length <= narrowLimit) return null;
  const ratio = Number(figure.text.replaceAll(",", ""));
  const compact = compactRatioFormatter.format(ratio);
  return compact.length <= narrowLimit
    ? compact
    : ratio.toExponential(0).replace("e+", "e");
}

function quarterRatioView(
  valuation: QuarterValuation | null,
  metric: "pe" | "ps",
  periodEnd: string,
  timing: "quarter-end" | "now",
): QuarterRatioView {
  const figure = companyFigureView(
    valuation?.[metric] ?? {
      certainty: "unavailable",
      value: null,
      reasons: [],
    },
  );
  const price = valuation?.price;
  const quarter =
    timing === "now"
      ? `Latest quarter (ending ${periodEnd}) ×4`
      : `Quarter ending ${periodEnd} ×4`;
  const priceLabel = timing === "now" ? "latest price" : "quarter-end close";
  const basis = [
    price
      ? `${quarter} at the ${priceLabel} of ${formatUnitPrice(price.close)} ${price.currency} on ${price.date}`
      : quarter,
    price && timing === "quarter-end"
      ? "The close predates the quarter’s results"
      : null,
    fxConversionNote(valuation?.fx_conversion),
    valuation ? null : "No quarter valuation supplied",
  ]
    .filter(Boolean)
    .join(". ");
  const compactText = compactRatioText(figure);
  const fullText = `${figure.prefix}${figure.text}`;
  // Wide slots fit eight mono characters. Keep longer values compact at both sizes.
  const alwaysCompact = compactText !== null && fullText.length > 8;
  return {
    ...figure,
    text: alwaysCompact ? compactText : figure.text,
    compactText: alwaysCompact ? null : compactText,
    title: [compactText ? fullText : null, basis, figure.title]
      .filter(Boolean)
      .join(". "),
    accessibleLabel: `${figure.accessibleLabel}. ${basis}`,
  };
}
export function quarterChartView(
  quarters: FundamentalsQuarter[],
  metric: "sales" | "eps",
  latestQuarterNow: InstrumentFundamentals["latest_quarter_now"] = null,
) {
  const ratioMetric = metric === "sales" ? "ps" : "pe";
  const ratioName = metric === "sales" ? "P/S" : "P/E";
  const quarterRatioLabel = `${ratioName} quarter ×4`;
  const now = latestQuarterNow
    ? {
        label: "now",
        ratioLabel: `${quarterRatioLabel}, now`,
        ratio: quarterRatioView(
          latestQuarterNow,
          ratioMetric,
          latestQuarterNow.period_end,
          "now",
        ),
      }
    : null;
  const latestCurrency = [...quarters]
    .reverse()
    .find((q) => !q.missing && q.currency)?.currency;
  const missingKey = metric === "sales" ? "sales_missing" : "eps_missing";
  const exclusions = quarters.map((q) => {
    if (
      !q.missing &&
      q.currency &&
      latestCurrency &&
      q.currency !== latestCurrency
    ) {
      return `Reporting currency ${q.currency} differs from latest report currency ${latestCurrency}`;
    }
    const figure = q[metric];
    return figure.value === null &&
      !q.missing &&
      (!q[missingKey] ||
        figure.reasons.some((r) => r.code !== "quarter_missing"))
      ? companyFigureView(figure).title || "Figures unavailable"
      : null;
  });
  const values = quarters.map((q, i) => {
    const figure = q[metric];
    const missing =
      exclusions[i] !== null ||
      q.missing ||
      q[missingKey] ||
      figure.value === null;
    return missing ? null : Number(figure.value);
  });
  const low = Math.min(0, ...values.map((v) => v ?? 0));
  const high =
    Math.max(0, ...values.map((v) => v ?? 0)) || Math.max(1, -low * 0.25);
  const range = high - low || 1;
  const axis = (-low / range) * 100;
  return {
    axis,
    quarterRatioLabel,
    ratioLabel: `${ratioName} · quarter ×4`,
    slotCount: Math.max(1, quarters.length + (now ? 1 : 0)),
    bars: quarters.map((q, i): QuarterBar => {
      const value = values[i];
      const figure = companyFigureView(q[metric]);
      const text =
        value === null
          ? "—"
          : `${formatCompactAmount(q[metric].value ?? "")} ${q.currency ?? "currency unknown"}`;
      const fullText =
        value === null
          ? "—"
          : `${formatGroupedNumber((q[metric].value ?? "").replace(/\.0+$/, ""))} ${q.currency ?? "currency unknown"}`;
      return {
        periodEnd: q.period_end,
        dateText: q.period_end.slice(0, 7),
        label:
          value === null
            ? exclusions[i]
              ? `Figures excluded for the quarter ending ${q.period_end}: ${exclusions[i]}`
              : `No figures reported for the quarter ending ${q.period_end}`
            : `${metric === "sales" ? "Sales" : "EPS"} for the quarter ending ${q.period_end}: ${fullText}${figure.prefix ? "; approximate" : ""}`,
        title: exclusions[i] ?? figure.title,
        missing: value === null,
        negative: value !== null && value < 0,
        height: value === null ? 100 - axis : (Math.abs(value) / range) * 100,
        bottom:
          value !== null && value < 0
            ? axis - (Math.abs(value) / range) * 100
            : axis,
        text,
        ratioLabel: `${ratioName} for the quarter ending ${q.period_end}`,
        ratio: quarterRatioView(
          q.valuation,
          ratioMetric,
          q.period_end,
          "quarter-end",
        ),
      };
    }),
    now,
  };
}
export function companyFiguresPanelView(data: InstrumentFundamentals) {
  return {
    figures: [
      { label: "P/E", value: companyFigureView(data.pe) },
      { label: "P/S", value: companyFigureView(data.ps) },
      {
        label: "Profit margin",
        value: companyFigureView(data.profit_margin, "percentage"),
      },
      {
        label: "Sales growth",
        value: companyFigureView(data.sales_growth, "percentage"),
      },
    ],
    nextReport: reportDateView(data.next_report),
    lastReport: reportDateView(data.last_report),
    lastPeriod:
      data.last_report.certainty !== "period_only" &&
      data.last_report.period_end
        ? `quarter ending ${data.last_report.period_end}`
        : null,
    observedWindow: data.last_report.observed_between
      ? `Observed between ${data.last_report.observed_between.join(" and ")}`
      : null,
    fxNote: fxConversionNote(data.fx_conversion),
    awaiting:
      data.source.awaiting_figures ||
      (data.source.pending_update && !data.source.has_active_figures)
        ? `Awaiting figures. Figures${data.source.symbol ? ` for ${data.source.symbol}` : ""} load on the next refresh.`
        : null,
    sales: quarterChartView(data.quarters, "sales", data.latest_quarter_now),
    eps: quarterChartView(data.quarters, "eps", data.latest_quarter_now),
  };
}
const SOURCE_REASONS: Record<string, string> = {
  no_match: "No matching company found",
  source_ambiguous: "More than one company matches",
  ambiguous: "More than one company matches",
  security_type_unknown: "Security type could not be established",
  no_quarterly_data: "No quarterly figures returned",
  figures_incomplete:
    "The latest answer left out figures the app needs, so some values may be missing",
  provider_unavailable: "Provider unavailable",
  rate_limited: "Provider rate limit reached",
  not_listed: "Symbol is not listed",
  fund_or_etf: "Fund or ETF",
  not_a_company: "Marked as not a company",
  certificate: "Certificate",
};
const SECURITY_TYPES: Record<string, string> = {
  EQUITY: "Equity",
  ETF: "ETF",
  MUTUALFUND: "Fund",
};
function securityTypeLabel(type: string | null) {
  if (!type) return "type unknown";
  return (
    SECURITY_TYPES[type] ??
    `${type.charAt(0).toUpperCase()}${type.slice(1).toLowerCase()}`
  );
}
export interface SourceUpdateRow {
  label: string;
  value: string;
  /** The value is a date (or "Never") and uses mono type. */
  numeric: boolean;
  date: string | null;
}
// A successful attempt on the day of the last success says the same thing
// twice, so it collapses into one "Updated" row.
function sourceUpdateRows(
  source: FundamentalsSource,
  outcome: string,
): SourceUpdateRow[] {
  if (
    source.last_attempt_outcome === "SUCCEEDED" &&
    source.last_success_on !== null &&
    source.last_success_on === source.last_attempt_on
  ) {
    return [
      {
        label: "Updated",
        value: source.last_success_on,
        numeric: true,
        date: null,
      },
    ];
  }
  return [
    {
      label: "Last successful update",
      value: source.last_success_on ?? "Never",
      numeric: true,
      date: null,
    },
    {
      label: "Last attempt",
      value: outcome,
      numeric: false,
      date: source.last_attempt_on,
    },
  ];
}
export function fundamentalsSourceView(source: FundamentalsSource) {
  const reason = source.last_attempt_reason;
  const outcome =
    source.last_attempt_outcome === "SUCCEEDED"
      ? "Figures updated"
      : source.last_attempt_outcome === "EMPTY"
        ? "No figures returned"
        : source.last_attempt_outcome === "FAILED"
          ? "Update failed"
          : "Not attempted yet";
  return {
    symbol:
      source.symbol ??
      (source.classification === "NOT_COMPANY"
        ? "Not a company"
        : "No symbol selected"),
    origin: source.origin === "MANUAL" ? "set by hand" : "automatic",
    securityType: securityTypeLabel(source.security_type),
    outcome,
    updateRows: sourceUpdateRows(source, outcome),
    reason: reason
      ? (SOURCE_REASONS[reason] ?? reason.replaceAll("_", " "))
      : source.status === "AMBIGUOUS"
        ? "More than one company matches"
        : source.status === "NO_MATCH"
          ? "No matching company found"
          : null,
    candidates: source.candidates.map(
      (c) => `${c.symbol}${c.name ? ` — ${c.name}` : ""}`,
    ),
  };
}
