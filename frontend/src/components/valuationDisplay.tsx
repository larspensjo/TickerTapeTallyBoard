import type { Row, RowData, TableFeatures } from "@tanstack/react-table";
import { Clock3 } from "lucide-react";
import type { AvailabilityValue } from "../api/types";

type ValueTone = "plain" | "signed";

export function unavailableValue(reason: string): AvailabilityValue<string> {
  return { status: "unavailable", reasons: [reason] };
}

export function isAvailable<T>(
  value: AvailabilityValue<T> | undefined,
): value is { status: "available"; value: T } {
  return value?.status === "available";
}

export function availabilityNumber(value: AvailabilityValue<string>): number {
  if (value.status === "unavailable") {
    return Number.NEGATIVE_INFINITY;
  }

  const parsed = Number(value.value);
  return Number.isFinite(parsed) ? parsed : Number.NEGATIVE_INFINITY;
}

export function availabilitySortValues(
  left: AvailabilityValue<string>,
  right: AvailabilityValue<string>,
): number {
  return availabilityNumber(left) - availabilityNumber(right);
}

export function availabilitySortRows<
  TFeatures extends TableFeatures,
  TData extends RowData,
>(
  rowA: Row<TFeatures, TData>,
  rowB: Row<TFeatures, TData>,
  columnId: string,
): number {
  return availabilitySortValues(
    rowA.getValue<AvailabilityValue<string>>(columnId),
    rowB.getValue<AvailabilityValue<string>>(columnId),
  );
}

export function signedTone(value: string): "up" | "down" | "flat" {
  const parsed = Number(value);

  if (!Number.isFinite(parsed) || parsed === 0) {
    return "flat";
  }

  return parsed > 0 ? "up" : "down";
}

export function parseFiniteNumber(value: string | number): number | null {
  const parsed = Number(value);
  return Number.isFinite(parsed) ? parsed : null;
}

export function formatGroupedNumber(value: string | number): string {
  const rawValue = String(value).trim();
  const match = rawValue.match(/^([+-]?)(\d+)(\.\d+)?$/);

  if (!match) {
    return rawValue;
  }

  const [, sign, integerPart, fractionalPart = ""] = match;
  const groupedInteger = integerPart.replace(/\B(?=(\d{3})+(?!\d))/g, ",");

  return `${sign}${groupedInteger}${fractionalPart}`;
}

/** A quantity change with an explicit sign, e.g. `+1,000` or `-5`. */
export function formatSignedQuantity(value: number): string {
  const formatted = formatGroupedNumber(Math.abs(value));
  if (value > 0) return `+${formatted}`;
  if (value < 0) return `-${formatted}`;
  return formatted;
}

function roundDecimal(value: string | number, maximumFractionDigits: number) {
  const rawValue = String(value).trim();
  const match = rawValue.match(/^([+-]?)(\d+)(?:\.(\d+))?$/);

  if (!match) {
    return rawValue;
  }

  const [, sign, integerPart, fractionalPart = ""] = match;
  if (fractionalPart.length <= maximumFractionDigits) {
    return rawValue;
  }

  const retainedFraction = fractionalPart.slice(0, maximumFractionDigits);
  const digits = [...`${integerPart}${retainedFraction}`];
  if (fractionalPart[maximumFractionDigits] >= "5") {
    let index = digits.length - 1;
    while (index >= 0 && digits[index] === "9") {
      digits[index] = "0";
      index -= 1;
    }

    if (index >= 0) {
      digits[index] = String(Number(digits[index]) + 1);
    } else {
      digits.unshift("1");
    }
  }

  if (maximumFractionDigits === 0) {
    return `${sign}${digits.join("")}`;
  }

  const decimalIndex = digits.length - maximumFractionDigits;
  return `${sign}${digits.slice(0, decimalIndex).join("")}.${digits
    .slice(decimalIndex)
    .join("")}`;
}

function unitPriceFractionDigits(value: string | number): number | null {
  const parsed = parseFiniteNumber(value);
  if (parsed === null) {
    return null;
  }

  const magnitude = Math.abs(parsed);
  if (magnitude >= 100) return 2;
  if (magnitude > 0 && magnitude < 0.01) return 6;
  return 4;
}

/**
 * Prices are display-rounded by magnitude: cent precision for prices of 100 or
 * more, four decimals below 100, and six for very small positive prices. This
 * keeps meaningful sub-unit precision without exposing provider/import noise.
 */
export function formatUnitPrice(value: string | number): string {
  const fractionDigits = unitPriceFractionDigits(value);
  if (fractionDigits === null) {
    return formatGroupedNumber(value);
  }

  let rounded = roundDecimal(value, fractionDigits);
  const roundedFractionDigits = unitPriceFractionDigits(rounded);
  if (
    roundedFractionDigits !== null &&
    roundedFractionDigits < fractionDigits
  ) {
    rounded = roundDecimal(value, roundedFractionDigits);
  }

  return formatGroupedNumber(rounded);
}

/** Company-figure amounts use one decimal at compact scales, unit-price precision below. */
export function formatCompactAmount(value: string | number): string {
  const parsed = parseFiniteNumber(value);
  if (parsed === null) return "—";
  if (parsed === 0) return "0";

  const magnitude = Math.abs(parsed);
  const scale =
    magnitude >= 1e9
      ? { divisor: 1e9, suffix: "B" }
      : magnitude >= 1e6
        ? { divisor: 1e6, suffix: "M" }
        : magnitude >= 1e3
          ? { divisor: 1e3, suffix: "k" }
          : null;
  if (scale) return `${(parsed / scale.divisor).toFixed(1)}${scale.suffix}`;

  return formatUnitPrice(value).replace(/\.0+$/, "");
}

/** FX quotes retain four decimals independently of the unit-price scale. */
export function formatExchangeRate(value: string | number): string {
  return formatGroupedNumber(roundDecimal(value, 4));
}

/** Ratios are fixed to one decimal; percentage inputs are fractions from the API. */
export type FigurePrecision = "ratio" | "percentage";
export function formatFigureNumber(
  value: string,
  precision: FigurePrecision,
): string {
  let decimal = value;
  if (precision === "percentage") {
    const match = value.match(/^([+-]?)(\d+)(?:\.(\d+))?$/);
    if (!match) return value;
    const [, sign, whole, fraction = ""] = match;
    const digits = whole + fraction.padEnd(2, "0");
    const split = whole.length + 2;
    decimal = `${sign}${digits.slice(0, split).replace(/^0+(?=\d)/, "")}.${digits.slice(split) || "0"}`;
  }
  const digits = precision === "ratio" ? 1 : 2;
  return `${formatFixedNumber(decimal, digits)}${precision === "percentage" ? "%" : ""}`;
}

function formatFixedNumber(value: string, digits: number): string {
  const rounded = roundDecimal(value, digits);
  const [whole, fraction = ""] = rounded.split(".");
  return `${formatGroupedNumber(whole)}.${fraction.padEnd(digits, "0")}`;
}

/** Percentage-point inputs are already scaled by the API. */
export function formatPercentagePoints(value: string): string {
  return formatFixedNumber(value, 2);
}

export function formatPercent(value: string): string {
  return `${formatPercentagePoints(value)}%`;
}

export function FormattedNumber({
  value,
  prefix = "",
  suffix = "",
}: {
  value: string | number;
  prefix?: string;
  suffix?: string;
}) {
  return (
    <>
      {prefix ? <span className="number-prefix">{prefix.trim()}</span> : null}
      {formatGroupedNumber(value)}
      {suffix}
    </>
  );
}

function numberClass(value: string, tone: ValueTone): string {
  return tone === "signed" ? `number ${signedTone(value)}` : "number";
}

export function AvailabilityValueCell({
  value,
  prefix = "",
  suffix = "",
  tone = "plain",
  unavailableLabel = "Unavailable",
}: {
  value: AvailabilityValue<string>;
  prefix?: string;
  suffix?: string;
  tone?: ValueTone;
  unavailableLabel?: string;
}) {
  if (value.status === "available") {
    return (
      <span className={numberClass(value.value, tone)}>
        <FormattedNumber value={value.value} prefix={prefix} suffix={suffix} />
      </span>
    );
  }

  return (
    <span className="status-chip warning" title={reasonSummary(value.reasons)}>
      {unavailableLabel}
    </span>
  );
}

export function SummaryAvailabilityValue({
  value,
  prefix = "",
  suffix = "",
  tone = "signed",
  unavailableLabel = "Unavailable",
}: {
  value: AvailabilityValue<string> | undefined;
  prefix?: string;
  suffix?: string;
  tone?: ValueTone;
  unavailableLabel?: string;
}) {
  if (!value) {
    return <span className="status-chip warning">{unavailableLabel}</span>;
  }

  if (!isAvailable(value)) {
    return (
      <span
        className="status-chip warning"
        title={reasonSummary(value.reasons)}
      >
        {unavailableLabel}
      </span>
    );
  }

  return (
    <strong className={numberClass(value.value, tone)}>
      <FormattedNumber value={value.value} prefix={prefix} suffix={suffix} />
    </strong>
  );
}

export function reasonLabel(code: string): string {
  const normalized = code.toLowerCase();

  if (normalized === "price_in_subunit_currency") {
    return "The price source quotes this listing in a sub-unit such as pence; converting it is not supported yet.";
  }

  if (normalized.startsWith("stale_price_")) {
    return normalized
      .replace("stale_price_", "Stale price ")
      .replace("_days", " days");
  }

  if (normalized.startsWith("stale_fx_")) {
    return normalized
      .replace("stale_fx_", "Stale FX ")
      .replace("_days", " days");
  }

  switch (normalized) {
    case "missing_price":
      return "Missing price";
    case "missing_fx":
      return "Missing FX";
    case "missing_previous_close":
      return "Missing previous close";
    case "missing_previous_fx":
      return "Missing previous FX";
    case "previous_close_source_mismatch":
      return "Day change unavailable across sources";
    case "split_scale_unknown":
      return "Price scale unknown around a split";
    case "symbol_unmapped":
      return "Symbol unmapped";
    case "base_cost_basis_unavailable":
      return "Cost basis unavailable";
    case "zero_cost_basis":
      return "Zero cost basis";
    case "zero_previous_market_value":
      return "Zero previous value";
    default:
      return normalized.replaceAll("_", " ");
  }
}

export function reasonSummary(reasons: string[]): string {
  return reasons.map(reasonLabel).join(", ");
}

export function unavailableChipLabel(reasons: string[]): string {
  return reasons.includes("price_in_subunit_currency")
    ? "Price unit unsupported"
    : "Valuation missing";
}

export function freshnessLabel(freshness: string): string {
  if (freshness === "fresh") {
    return "Fresh";
  }

  if (freshness.startsWith("minor_stale_")) {
    return freshness
      .replace("minor_stale_", "Minor stale ")
      .replace("_days", " days");
  }

  if (freshness.startsWith("warning_stale_")) {
    return freshness
      .replace("warning_stale_", "Stale ")
      .replace("_days", " days");
  }

  return freshness.replaceAll("_", " ");
}

export type FreshnessKind = "fresh" | "minor_stale" | "warning_stale";

/** Which stale signal a freshness value earns: none, the minor icon, or the warning chip. */
export function freshnessKind(freshness: string): FreshnessKind {
  if (freshness.startsWith("warning_stale_")) {
    return "warning_stale";
  }

  if (freshness.startsWith("minor_stale_")) {
    return "minor_stale";
  }

  return "fresh";
}

/**
 * The stale signal beside a value: nothing when fresh, a muted clock icon when
 * minor stale, and the warning chip when warning stale.
 */
export function StaleSignal({
  kind,
  label,
}: {
  kind: FreshnessKind;
  label: string;
}) {
  if (kind === "minor_stale") {
    return (
      <span className="freshness-icon" title={label}>
        <Clock3 aria-hidden="true" size={12} />
        <span className="sr-only">{label}</span>
      </span>
    );
  }

  if (kind === "warning_stale") {
    return (
      <span className="status-chip warning compact" title={label}>
        {label}
      </span>
    );
  }

  return null;
}

export function freshnessRank(freshness: string): number {
  const dayMatch = freshness.match(/_(\d+)_days$/);
  const days = dayMatch ? Number(dayMatch[1]) : 0;

  if (freshness.startsWith("warning_stale_")) {
    return 200 + days;
  }

  if (freshness.startsWith("minor_stale_")) {
    return 100 + days;
  }

  return freshness === "fresh" ? 0 : 50;
}

export function worstFreshness(freshnessValues: string[]): string | null {
  return freshnessValues.reduce<string | null>((worst, freshness) => {
    if (!worst || freshnessRank(freshness) > freshnessRank(worst)) {
      return freshness;
    }

    return worst;
  }, null);
}

export function freshnessTone(freshness: string): "warning" | "flat" {
  return freshness === "fresh" ? "flat" : "warning";
}
