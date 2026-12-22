import type { RefreshProgress } from "../api/dataVersion";
import type { RefreshPricesResult } from "../api/types";
import type { PriceRefreshFeedbackState } from "./priceRefreshFeedback";
import { formatGroupedNumber } from "./valuationDisplay";

export interface PriceRefreshInputs {
  serverRefreshing: boolean;
  requestInFlight: boolean;
  feedback: PriceRefreshFeedbackState;
}

export interface PriceRefreshStatus {
  running: boolean;
  warning: null | {
    kind: "request_failed";
    label: string;
    detail: string;
  };
}

export function priceRefreshStatus({
  serverRefreshing,
  requestInFlight,
  feedback,
}: PriceRefreshInputs): PriceRefreshStatus {
  return {
    running: serverRefreshing || requestInFlight,
    warning: feedback.requestFailure
      ? {
          kind: "request_failed",
          label: "Refresh failed",
          detail: feedback.requestFailure.message,
        }
      : null,
  };
}

export interface RefreshProgressLine {
  /** Everything in one line. */
  text: string;
  /** The position among the steps, when a step is running. */
  stepText: string | null;
  /** What is being done now, with its count when known. */
  workText: string;
}

function stageLine(text: string): RefreshProgressLine {
  return { text, stepText: null, workText: text };
}

export function refreshProgressLine({
  serverRefreshing,
  requestInFlight,
  progress,
}: {
  serverRefreshing: boolean;
  requestInFlight: boolean;
  progress: RefreshProgress | null | undefined;
}): RefreshProgressLine | null {
  if (!serverRefreshing && !requestInFlight) return null;

  const refreshing = stageLine("Refreshing…");
  if (!progress) return refreshing;

  const { steps, step_index: stepIndex, part, done, total } = progress;
  if (
    !Array.isArray(steps) ||
    (stepIndex !== null && typeof stepIndex !== "number") ||
    part === undefined ||
    typeof done !== "number" ||
    (total !== null && typeof total !== "number") ||
    typeof progress.prices_published !== "boolean"
  ) {
    return refreshing;
  }

  if (progress.stage === "starting") {
    return stageLine("Starting…");
  }
  if (progress.stage === "finishing") {
    return stageLine("Finishing…");
  }
  if (progress.stage !== "step" || stepIndex === null) return refreshing;

  const step = steps[stepIndex];
  if (!step?.label) return refreshing;
  const label = part === null ? step.label : part.label;
  if (!label) return refreshing;

  const stepText = `Step ${stepIndex + 1} of ${steps.length}`;
  const workText = total === null ? label : `${label} ${done} of ${total}`;
  const published = progress.prices_published ? "Prices updated · " : "";
  return {
    text: `${stepText} · ${published}${workText}`,
    stepText,
    workText,
  };
}

export function backfillOutcome(result: RefreshPricesResult): {
  tone: "info" | "warning";
  message: string;
} {
  if (result.status === "running") {
    return {
      tone: "warning",
      message:
        "Another price refresh was already running, so the backfill did not start. Try again when it finishes.",
    };
  }

  return {
    tone: result.status === "succeeded" ? "info" : "warning",
    message: `Backfill ${result.status}: wrote ${formatGroupedNumber(result.prices_written)} price rows and ${formatGroupedNumber(result.fx_rates_written)} FX rates.`,
  };
}
