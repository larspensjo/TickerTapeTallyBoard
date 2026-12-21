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

export function refreshProgressLine({
  serverRefreshing,
  requestInFlight,
  progress,
}: {
  serverRefreshing: boolean;
  requestInFlight: boolean;
  progress: RefreshProgress | null | undefined;
}): { text: string; shortText: string } | null {
  if (!serverRefreshing && !requestInFlight) return null;

  const refreshing = { text: "Refreshing…", shortText: "Refreshing…" };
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
    return { text: "Starting…", shortText: "Starting…" };
  }
  if (progress.stage === "finishing") {
    return { text: "Finishing…", shortText: "Finishing…" };
  }
  if (progress.stage !== "step" || stepIndex === null) return refreshing;

  const step = steps[stepIndex];
  if (!step?.label) return refreshing;
  const label = part === null ? step.label : part.label;
  if (!label) return refreshing;

  const shortText = total === null ? label : `${label} ${done} of ${total}`;
  const published = progress.prices_published ? "Prices updated · " : "";
  const text = `Step ${stepIndex + 1} of ${steps.length} · ${published}${shortText}`;
  return { text, shortText };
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
