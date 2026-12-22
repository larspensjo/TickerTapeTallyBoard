import { describe, expect, it } from "vitest";
import { heartbeatInterval, type RefreshProgress } from "../api/dataVersion";
import { refreshResult } from "../test/priceRefresh";
import {
  initialPriceRefreshFeedback,
  priceRefreshFeedbackReducer,
} from "./priceRefreshFeedback";
import {
  backfillOutcome,
  priceRefreshStatus,
  refreshProgressLine,
} from "./priceRefreshViewModel";

const pricesProgress: RefreshProgress = {
  stage: "step",
  steps: [
    { id: "symbol_matching", label: "Matching price sources" },
    { id: "prices", label: "Prices" },
    { id: "exchange_rates", label: "Exchange rates" },
    { id: "company_figures", label: "Company figures" },
    { id: "price_history", label: "Price history" },
    { id: "market_indexes", label: "Market indexes" },
  ],
  step_index: 1,
  part: null,
  done: 12,
  total: 40,
  prices_published: false,
};

function line(progress: RefreshProgress | null) {
  return refreshProgressLine({
    serverRefreshing: true,
    requestInFlight: false,
    progress,
  });
}

it("refreshProgressLine covers every stage", () => {
  expect(
    refreshProgressLine({
      serverRefreshing: false,
      requestInFlight: false,
      progress: pricesProgress,
    }),
  ).toBeNull();
  expect(line(null)?.text).toBe("Refreshing…");
  expect(
    refreshProgressLine({
      serverRefreshing: false,
      requestInFlight: true,
      progress: undefined,
    })?.text,
  ).toBe("Refreshing…");
  expect(
    line({ ...pricesProgress, stage: "starting", step_index: null })?.text,
  ).toBe("Starting…");
  expect(
    line({ ...pricesProgress, stage: "finishing", step_index: null })?.text,
  ).toBe("Finishing…");
  expect(line(pricesProgress)?.text).toBe("Step 2 of 6 · Prices 12 of 40");
  expect(line({ ...pricesProgress, total: null })?.text).toBe(
    "Step 2 of 6 · Prices",
  );
  expect(
    line({
      ...pricesProgress,
      step_index: 3,
      part: { id: "report_dates", label: "Report dates" },
      done: 3,
      total: 12,
      prices_published: true,
    })?.text,
  ).toBe("Step 4 of 6 · Prices updated · Report dates 3 of 12");
  expect(line({ ...pricesProgress, step_index: 6 })?.text).toBe("Refreshing…");

  const { part: _part, ...withoutPart } = pricesProgress;
  const { done: _done, ...withoutDone } = pricesProgress;
  expect(line(withoutPart as RefreshProgress)?.text).toBe("Refreshing…");
  expect(line(withoutDone as RefreshProgress)?.text).toBe("Refreshing…");
});

it("refreshProgressLine splits the step from the work", () => {
  expect(line(pricesProgress)).toMatchObject({
    stepText: "Step 2 of 6",
    workText: "Prices 12 of 40",
  });
  expect(line(null)).toMatchObject({
    stepText: null,
    workText: "Refreshing…",
  });
  expect(
    line({
      ...pricesProgress,
      step_index: 3,
      part: { id: "figures", label: "Company figures" },
      done: 3,
      total: 12,
      prices_published: true,
    })?.workText,
  ).toBe("Company figures 3 of 12");
});

it("heartbeatInterval is fast while refreshing or requesting", () => {
  expect(
    heartbeatInterval({ serverRefreshing: true, requestInFlight: false }),
  ).toBe(2000);
  expect(
    heartbeatInterval({ serverRefreshing: false, requestInFlight: true }),
  ).toBe(2000);
  expect(
    heartbeatInterval({ serverRefreshing: true, requestInFlight: true }),
  ).toBe(2000);
  expect(
    heartbeatInterval({ serverRefreshing: false, requestInFlight: false }),
  ).toBe(15_000);
});

describe("priceRefreshStatus", () => {
  it.each(["failed", "missing", "unavailable"] as const)(
    "does not show a notice for a %s history item",
    (status) => {
      const baseline = refreshResult("succeeded");
      const result = {
        ...baseline,
        items: [
          {
            kind: "history" as const,
            instrument_id: 1,
            provider: "YAHOO",
            symbol_or_pair: "TEST.ST",
            status,
            reason: "provider_error",
            rows_written: 0,
          },
        ],
      };
      const feedback = priceRefreshFeedbackReducer(
        initialPriceRefreshFeedback,
        { type: "requestSucceeded", result },
      );
      expect(
        priceRefreshStatus({
          serverRefreshing: false,
          requestInFlight: false,
          feedback,
        }),
      ).toEqual({ running: false, warning: null });
      expect(backfillOutcome(result)).toEqual(backfillOutcome(baseline));
    },
  );
  it("does not show a notice or change price/FX status text for a failed market index item", () => {
    const baseline = refreshResult("succeeded");
    const result = {
      ...baseline,
      items: [
        {
          kind: "market_index" as const,
          instrument_id: null,
          provider: "YAHOO",
          symbol_or_pair: "SP500",
          status: "failed" as const,
          reason: "provider_error",
          rows_written: 0,
        },
      ],
    };
    const feedback = priceRefreshFeedbackReducer(initialPriceRefreshFeedback, {
      type: "requestSucceeded",
      result,
    });
    expect(
      priceRefreshStatus({
        serverRefreshing: false,
        requestInFlight: false,
        feedback,
      }),
    ).toEqual({ running: false, warning: null });
    expect(backfillOutcome(result)).toEqual(backfillOutcome(baseline));
  });
  it.each([
    [true, false, true],
    [false, true, true],
    [true, true, true],
    [false, false, false],
  ])(
    "combines server %s and request %s into running %s",
    (serverRefreshing, requestInFlight, running) => {
      expect(
        priceRefreshStatus({
          serverRefreshing,
          requestInFlight,
          feedback: initialPriceRefreshFeedback,
        }),
      ).toEqual({ running, warning: null });
    },
  );

  it.each([false, true])(
    "keeps unresolved request feedback while running=%s",
    (running) => {
      expect(
        priceRefreshStatus({
          serverRefreshing: running,
          requestInFlight: false,
          feedback: {
            ...initialPriceRefreshFeedback,
            requestFailure: { message: "Could not connect" },
          },
        }),
      ).toEqual({
        running,
        warning: {
          kind: "request_failed",
          label: "Refresh failed",
          detail: "Could not connect",
        },
      });
    },
  );
});

describe("backfillOutcome", () => {
  it("explains that a merged request started no backfill", () => {
    expect(backfillOutcome(refreshResult("running"))).toEqual({
      tone: "warning",
      message:
        "Another price refresh was already running, so the backfill did not start. Try again when it finishes.",
    });
  });

  it.each(["succeeded", "partial", "failed"] as const)(
    "reports a finished %s backfill",
    (status) => {
      expect(backfillOutcome(refreshResult(status))).toEqual({
        tone: status === "succeeded" ? "info" : "warning",
        message: `Backfill ${status}: wrote 12 price rows and 2 FX rates.`,
      });
    },
  );
});
