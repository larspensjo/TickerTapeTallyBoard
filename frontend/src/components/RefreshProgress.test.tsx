// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useRefreshPrices } from "../api/queries";
import { refreshResult } from "../test/priceRefresh";
import { AppBarActions } from "./AppBarActions";
import { PortfolioSummary } from "./PortfolioSummary";
import { RefreshProgressText } from "./RefreshProgress";
import { usePriceRefresh } from "./usePriceRefresh";

const steps = [
  { id: "symbol_matching", label: "Matching price sources" },
  { id: "prices", label: "Prices" },
  { id: "exchange_rates", label: "Exchange rates" },
  { id: "company_figures", label: "Company figures" },
  { id: "price_history", label: "Price history" },
  { id: "market_indexes", label: "Market indexes" },
];

const progressName = { name: "Refresh progress" };

function RefreshControls() {
  const priceRefresh = usePriceRefresh();
  return (
    <>
      <AppBarActions canMutate priceRefresh={priceRefresh} />
      <PortfolioSummary
        summary={undefined}
        rows={undefined}
        isCheckingPrices={false}
        refreshStatus={priceRefresh.status}
      />
    </>
  );
}

function BackfillAction() {
  const backfill = useRefreshPrices();
  return (
    <button type="button" onClick={() => backfill.mutate({ mode: "backfill" })}>
      Backfill full price history
    </button>
  );
}

let client: QueryClient;

beforeEach(() => {
  vi.useFakeTimers();
  client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
});

afterEach(() => {
  cleanup();
  client.clear();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

async function advanceTimers(ms: number) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
}

async function renderActions(readVersion: () => unknown, withBackfill = false) {
  let heartbeatRequests = 0;
  const posts: { body: unknown; resolve: (value: Response) => void }[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn((url: RequestInfo | URL, init?: RequestInit) => {
      if (String(url) === "/api/data-version") {
        heartbeatRequests++;
        return Promise.resolve(Response.json(readVersion()));
      }
      if (String(url) === "/api/prices/refresh" && init?.method === "POST") {
        return new Promise<Response>((resolve) => {
          posts.push({ body: JSON.parse(String(init.body)), resolve });
        });
      }
      throw new Error(`Unexpected request: ${url}`);
    }),
  );

  await act(async () => {
    render(
      <QueryClientProvider client={client}>
        <RefreshControls />
        {withBackfill ? <BackfillAction /> : null}
      </QueryClientProvider>,
    );
  });
  await advanceTimers(0);
  expect(client.getQueryState(["data-version"])?.status).toBe("success");

  return { heartbeatRequests: () => heartbeatRequests, posts };
}

function expectProgress(text: string) {
  expect(screen.getByRole("progressbar", progressName)).toHaveAttribute(
    "aria-valuetext",
    text,
  );
}

describe("refresh progress", () => {
  it("shows the step and count while a refresh runs", async () => {
    await renderActions(() => ({
      data_revision: "ledger-a:1",
      valuation_date: "2026-10-05",
      prices_refreshing: true,
      refresh_progress: {
        stage: "step",
        steps,
        step_index: 1,
        part: null,
        done: 12,
        total: 40,
        prices_published: false,
      },
    }));

    const text = "Step 2 of 6 · Prices 12 of 40";
    expectProgress(text);
    expect(screen.getByText("Step 2 of 6")).toBeVisible();
    expect(screen.getByText("Prices 12 of 40")).toBeVisible();
    expect(
      within(screen.getByRole("group", { name: "App actions" })).queryByRole(
        "progressbar",
      ),
    ).not.toBeInTheDocument();
  });

  it("says Refreshing… when another process runs the refresh", async () => {
    await renderActions(() => ({
      data_revision: "ledger-a:1",
      valuation_date: "2026-10-05",
      prices_refreshing: true,
      refresh_progress: null,
    }));

    expectProgress("Refreshing…");
  });

  it("says prices are updated while company figures run", async () => {
    await renderActions(() => ({
      data_revision: "ledger-a:2",
      valuation_date: "2026-10-05",
      prices_refreshing: true,
      refresh_progress: {
        stage: "step",
        steps,
        step_index: 3,
        part: { id: "figures", label: "Company figures" },
        done: 3,
        total: 12,
        prices_published: true,
      },
    }));

    const text = "Step 4 of 6 · Prices updated · Company figures 3 of 12";
    expectProgress(text);
    expect(screen.getByRole("progressbar", progressName)).toHaveAttribute(
      "title",
      text,
    );
    expect(screen.getByText("Company figures 3 of 12")).toBeVisible();
  });

  it("shows the label alone when a step has no known total", async () => {
    await renderActions(() => ({
      data_revision: "ledger-a:1",
      valuation_date: "2026-10-05",
      prices_refreshing: true,
      refresh_progress: {
        stage: "step",
        steps,
        step_index: 0,
        part: null,
        done: 0,
        total: null,
        prices_published: false,
      },
    }));

    const text = "Step 1 of 6 · Matching price sources";
    expectProgress(text);
    expect(screen.getByText("Matching price sources")).toBeVisible();
  });

  it("says Finishing… after the last step", async () => {
    await renderActions(() => ({
      data_revision: "ledger-a:2",
      valuation_date: "2026-10-05",
      prices_refreshing: true,
      refresh_progress: {
        stage: "finishing",
        steps,
        step_index: null,
        part: null,
        done: 0,
        total: null,
        prices_published: true,
      },
    }));

    expectProgress("Finishing…");
  });

  it("shows no line when no refresh runs", async () => {
    await renderActions(() => ({
      data_revision: "ledger-a:1",
      valuation_date: "2026-10-05",
      prices_refreshing: false,
      refresh_progress: {
        stage: "step",
        steps,
        step_index: 1,
        part: null,
        done: 12,
        total: 40,
        prices_published: false,
      },
    }));

    expect(
      screen.queryByRole("progressbar", progressName),
    ).not.toBeInTheDocument();
  });

  it("shows the whole line as text for pages without the Prices tile", async () => {
    vi.stubGlobal("fetch", () =>
      Promise.resolve(
        Response.json({
          data_revision: "ledger-a:1",
          valuation_date: "2026-10-05",
          prices_refreshing: true,
          refresh_progress: {
            stage: "step",
            steps: steps.slice(0, 3),
            step_index: 1,
            part: null,
            done: 5,
            total: 9,
            prices_published: false,
          },
        }),
      ),
    );
    await act(async () => {
      render(
        <QueryClientProvider client={client}>
          <RefreshProgressText />
        </QueryClientProvider>,
      );
    });
    await advanceTimers(0);

    const text = "Step 2 of 3 · Prices 5 of 9";
    expectProgress(text);
    expect(screen.getByText(text)).toBeVisible();
  });

  it("a manual click re-checks the version at once and then polls fast", async () => {
    let serverRefreshing = false;
    const { heartbeatRequests, posts } = await renderActions(() => ({
      data_revision: "ledger-a:1",
      valuation_date: "2026-10-05",
      prices_refreshing: serverRefreshing,
      refresh_progress: serverRefreshing
        ? {
            stage: "step",
            steps,
            step_index: 1,
            part: null,
            done: 12,
            total: 40,
            prices_published: false,
          }
        : null,
    }));
    const beforeClick = heartbeatRequests();

    try {
      await act(async () => {
        fireEvent.click(screen.getByRole("button", { name: "Refresh prices" }));
      });
      expect(posts.map(({ body }) => body)).toEqual([{ mode: "latest" }]);

      const afterClick = heartbeatRequests();
      expect
        .soft(afterClick, "heartbeats immediately after clicking Refresh")
        .toBe(beforeClick + 1);
      await advanceTimers(0);
      // The tile that appears re-checks once as it mounts.
      const beforePoll = heartbeatRequests();
      const line = screen.queryByRole("progressbar", progressName);
      if (line) expect(line).toHaveAttribute("aria-valuetext", "Refreshing…");

      serverRefreshing = true;
      await advanceTimers(2500);

      expect
        .soft(heartbeatRequests(), "heartbeats after 2.5 seconds")
        .toBe(beforePoll + 1);
      const text = "Step 2 of 6 · Prices 12 of 40";
      expectProgress(text);
      expect(screen.getByText("Prices 12 of 40")).toBeVisible();
    } finally {
      await act(async () => {
        for (const post of posts) post.resolve(Response.json(refreshResult()));
      });
    }
  });

  it("a backfill in flight polls fast and shows its progress", async () => {
    let serverRefreshing = false;
    const { heartbeatRequests, posts } = await renderActions(
      () => ({
        data_revision: "ledger-a:1",
        valuation_date: "2026-10-05",
        prices_refreshing: serverRefreshing,
        refresh_progress: serverRefreshing
          ? {
              stage: "step",
              steps: steps.slice(0, 3),
              step_index: 1,
              part: null,
              done: 5,
              total: 9,
              prices_published: false,
            }
          : null,
      }),
      true,
    );

    try {
      await act(async () => {
        fireEvent.click(
          screen.getByRole("button", { name: "Backfill full price history" }),
        );
      });
      expect(posts.map(({ body }) => body)).toEqual([{ mode: "backfill" }]);
      await advanceTimers(0);
      const beforePoll = heartbeatRequests();

      serverRefreshing = true;
      await advanceTimers(2500);

      expect
        .soft(heartbeatRequests(), "heartbeats after 2.5 seconds")
        .toBe(beforePoll + 1);
      const text = "Step 2 of 3 · Prices 5 of 9";
      expectProgress(text);
      expect(screen.getByText("Prices 5 of 9")).toBeVisible();
    } finally {
      await act(async () => {
        for (const post of posts) {
          post.resolve(Response.json({ ...refreshResult(), mode: "backfill" }));
        }
      });
    }
  });
});
