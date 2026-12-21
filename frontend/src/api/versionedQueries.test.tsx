// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  act,
  cleanup,
  render,
  renderHook,
  screen,
  waitFor,
} from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import * as queries from "./queries";
import type { OpportunityWindow, PriceHistoryResponse } from "./types";

const VERSION = {
  data_revision: "ledger-a:1",
  valuation_date: "2026-09-12",
  prices_refreshing: false,
  refresh_progress: null,
};

// Hooks that deliberately do not name a snapshot: the heartbeat itself, and
// health, which describes the process rather than the data.
const UNVERSIONED = new Set(["useDataVersion", "useHealth"]);

// Arguments for hooks that fetch nothing until they are given one.
const HOOK_ARGS: Record<string, unknown[]> = {
  useInstrumentPrices: [7],
  useRebalancePlan: ["1000", "sek"],
  useOpportunities: ["7d"],
};

function isMutationResult(value: unknown): value is { mutate: unknown } {
  return typeof value === "object" && value !== null && "mutate" in value;
}

function stubFetch(
  requests: string[] = [],
  dataVersion: () => typeof VERSION = () => VERSION,
) {
  vi.stubGlobal(
    "fetch",
    vi.fn((input: RequestInfo | URL) => {
      const url = String(input);
      if (!url.startsWith("/api/data-version")) requests.push(url);
      const body = url.startsWith("/api/data-version")
        ? dataVersion()
        : { rows: [] };
      return Promise.resolve({
        status: 200,
        ok: true,
        text: () => Promise.resolve(JSON.stringify(body)),
      } as unknown as Response);
    }),
  );
}

function HoldingsProbe({ onRender }: { onRender: () => void }) {
  onRender();
  const holdings = queries.useHoldings();
  return <p>{holdings.isSuccess ? "Holdings loaded" : "Loading holdings"}</p>;
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("every data hook names the snapshot", () => {
  const hookNames = Object.keys(queries).filter(
    (name) => name.startsWith("use") && !UNVERSIONED.has(name),
  );

  it("covers at least the known data hooks", () => {
    expect(hookNames).toEqual(
      expect.arrayContaining([
        "useGains",
        "useHoldings",
        "useInstruments",
        "useTransactions",
        "usePriceStatus",
        "usePortfolioValueHistory",
        "useOpportunities",
      ]),
    );
  });

  it.each(hookNames)(
    "%s puts the version token in its cache key",
    async (name) => {
      stubFetch();
      const queryClient = new QueryClient({
        defaultOptions: { queries: { retry: false } },
      });
      const wrapper = ({ children }: { children: ReactNode }) => (
        <QueryClientProvider client={queryClient}>
          {children}
        </QueryClientProvider>
      );
      const hook = (queries as Record<string, unknown>)[name] as (
        ...args: unknown[]
      ) => unknown;

      const { result } = renderHook(() => hook(...(HOOK_ARGS[name] ?? [])), {
        wrapper,
      });

      // Mutations are identified by the contract returned by useMutation,
      // rather than by an export-name convention that a future data hook could
      // accidentally match.
      if (isMutationResult(result.current)) return;

      // Active queries only: a versioned hook renders once with a null token
      // before the heartbeat resolves, and that disabled entry stays in the
      // cache until garbage collection.
      await waitFor(() => {
        const keys = queryClient
          .getQueryCache()
          .findAll({ type: "active" })
          .map((query) => query.queryKey)
          .filter((key) => key[0] !== "data-version");
        expect(keys.length).toBeGreaterThan(0);
        for (const key of keys) {
          expect(key[1]).toBe("ledger-a:1@2026-09-12");
        }
      });
    },
  );
});

describe("gains period request parameters", () => {
  it("sends a non-custom preset without explicit dates", async () => {
    const requests: string[] = [];
    stubFetch(requests);
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    const wrapper = ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
    );

    renderHook(
      () =>
        queries.useGains({
          period: "ytd",
          startDate: "2026-01-01",
          endDate: "2026-09-12",
        }),
      { wrapper },
    );

    await waitFor(() => expect(requests).toHaveLength(1));
    const request = new URL(requests[0], "http://localhost");
    expect(request.searchParams.get("period")).toBe("ytd");
    expect(request.searchParams.has("start_date")).toBe(false);
    expect(request.searchParams.has("end_date")).toBe(false);
  });

  it("sends explicit dates with the custom preset", async () => {
    const requests: string[] = [];
    stubFetch(requests);
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    const wrapper = ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
    );

    renderHook(
      () =>
        queries.useGains({
          period: "custom",
          startDate: "2026-01-01",
          endDate: "2026-09-12",
        }),
      { wrapper },
    );

    await waitFor(() => expect(requests).toHaveLength(1));
    const request = new URL(requests[0], "http://localhost");
    expect(request.searchParams.get("period")).toBe("custom");
    expect(request.searchParams.get("start_date")).toBe("2026-01-01");
    expect(request.searchParams.get("end_date")).toBe("2026-09-12");
  });
});

describe("instrument price history", () => {
  it("surfaces the running average cost block unchanged", async () => {
    const body: PriceHistoryResponse = {
      instrument_id: 7,
      currency: "USD",
      base_currency: "SEK",
      points: [],
      running_average_cost: {
        segments: [
          {
            steps: [
              { date: "2025-01-10", average: "100" },
              { date: "2025-03-02", average: "112.5" },
            ],
            closed_on: "2025-06-20",
          },
          {
            steps: [{ date: "2025-09-01", average: "95.1" }],
            closed_on: null,
          },
        ],
        current_average: "95.10",
      },
    };
    vi.stubGlobal(
      "fetch",
      vi.fn((input: RequestInfo | URL) => {
        const url = String(input);
        const responseBody = url.startsWith("/api/data-version")
          ? VERSION
          : body;
        return Promise.resolve({
          status: 200,
          ok: true,
          text: () => Promise.resolve(JSON.stringify(responseBody)),
        } as unknown as Response);
      }),
    );
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    const wrapper = ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
    );

    const { result } = renderHook(() => queries.useInstrumentPrices(7), {
      wrapper,
    });

    await waitFor(() => expect(result.current.isSuccess).toBe(true));
    expect(result.current.data?.running_average_cost).toEqual(
      body.running_average_cost,
    );
  });
});

describe("opportunities window request parameters", () => {
  it("sends the requested window and switches it on rerender", async () => {
    const requests: string[] = [];
    stubFetch(requests);
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    const wrapper = ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
    );

    const { rerender } = renderHook(
      ({ recentWindow }: { recentWindow: OpportunityWindow }) =>
        queries.useOpportunities(recentWindow),
      { wrapper, initialProps: { recentWindow: "7d" } },
    );

    await waitFor(() => expect(requests).toHaveLength(1));
    const first = new URL(requests[0], "http://localhost");
    expect(first.pathname).toBe("/api/opportunities");
    expect(first.searchParams.getAll("window")).toEqual(["7d"]);

    rerender({ recentWindow: "30d" });

    await waitFor(() => expect(requests).toHaveLength(2));
    const second = new URL(requests[1], "http://localhost");
    expect(second.pathname).toBe("/api/opportunities");
    expect(second.searchParams.getAll("window")).toEqual(["30d"]);
  });
});

describe("a snapshot change refetches data", () => {
  it("a progress-only version change neither refetches nor re-renders a panel", async () => {
    let done = 12;
    let renders = 0;
    const holdingsRequests: string[] = [];
    let releaseHoldings: () => void = () => undefined;
    const holdingsReady = new Promise<void>((resolve) => {
      releaseHoldings = resolve;
    });
    vi.stubGlobal(
      "fetch",
      vi.fn(async (input: RequestInfo | URL) => {
        const url = String(input);
        if (url === "/api/data-version") {
          return Response.json({
            ...VERSION,
            prices_refreshing: true,
            refresh_progress: {
              stage: "step",
              steps: [{ id: "prices", label: "Prices" }],
              step_index: 0,
              part: null,
              done,
              total: 40,
              prices_published: false,
            },
          });
        }
        if (url === "/api/holdings") {
          holdingsRequests.push(url);
          await holdingsReady;
          return Response.json({
            rows: [],
            data_revision: VERSION.data_revision,
          });
        }
        throw new Error(`Unexpected request: ${url}`);
      }),
    );
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    function activeHoldingsKeys() {
      return client
        .getQueryCache()
        .findAll({ queryKey: ["holdings"], type: "active" })
        .map((query) => query.queryKey);
    }

    vi.useFakeTimers();
    try {
      await act(async () => {
        render(
          <QueryClientProvider client={client}>
            <HoldingsProbe
              onRender={() => {
                renders++;
              }}
            />
          </QueryClientProvider>,
        );
      });
      // Enable holdings before releasing its response outside the timer callback.
      await act(async () => {
        await vi.advanceTimersByTimeAsync(0);
      });
      expect(holdingsRequests).toEqual(["/api/holdings"]);
      await act(async () => {
        releaseHoldings();
      });
      await act(async () => {
        await vi.advanceTimersByTimeAsync(0);
      });
      expect(screen.getByText("Holdings loaded")).toBeVisible();
      const keysBefore = activeHoldingsKeys();
      const rendersBefore = renders;

      done = 13;
      await act(async () => {
        await client.refetchQueries({ queryKey: ["data-version"] });
        await vi.advanceTimersByTimeAsync(0);
      });

      expect(client.getQueryData(["data-version"])).toMatchObject({
        refresh_progress: { done: 13 },
      });
      expect(holdingsRequests).toEqual(["/api/holdings"]);
      expect(activeHoldingsKeys()).toEqual(keysBefore);
      expect(renders).toBe(rendersBefore);
    } finally {
      releaseHoldings();
      cleanup();
      client.clear();
      vi.useRealTimers();
    }
  });

  it("surfaces a heartbeat failure and retries the heartbeat", async () => {
    let versionAvailable = false;
    let versionRequests = 0;
    const gainsRequests: string[] = [];
    vi.stubGlobal(
      "fetch",
      vi.fn((input: RequestInfo | URL) => {
        const url = String(input);
        const isVersion = url.startsWith("/api/data-version");
        if (isVersion) versionRequests += 1;
        else gainsRequests.push(url);

        const status = isVersion && !versionAvailable ? 503 : 200;
        const body = isVersion ? VERSION : { rows: [] };
        return Promise.resolve({
          status,
          ok: status === 200,
          text: () => Promise.resolve(JSON.stringify(body)),
        } as unknown as Response);
      }),
    );
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    const wrapper = ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
    );

    const { result } = renderHook(() => queries.useGains(), { wrapper });

    await waitFor(() => expect(result.current.isError).toBe(true));
    expect(result.current.isPending).toBe(false);
    expect(gainsRequests).toHaveLength(0);

    versionAvailable = true;
    await result.current.refetch();

    await waitFor(() => expect(result.current.isSuccess).toBe(true));
    expect(versionRequests).toBe(2);
    expect(gainsRequests).toHaveLength(1);
  });

  it("rechecks the heartbeat when a response has another revision", async () => {
    let versionRequests = 0;
    vi.stubGlobal(
      "fetch",
      vi.fn((input: RequestInfo | URL) => {
        const url = String(input);
        const isVersion = url.startsWith("/api/data-version");
        if (isVersion) versionRequests += 1;
        return Promise.resolve({
          status: 200,
          ok: true,
          text: () =>
            Promise.resolve(
              JSON.stringify(
                isVersion ? VERSION : { data_revision: "ledger-a:2", rows: [] },
              ),
            ),
        } as unknown as Response);
      }),
    );
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    const wrapper = ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
    );

    const { result } = renderHook(() => queries.useGains(), { wrapper });
    await waitFor(() => expect(result.current.isSuccess).toBe(true));
    await waitFor(() => expect(versionRequests).toBe(2));
  });

  it("refetches gains when the backend's revision moves", async () => {
    let version = { ...VERSION };
    const gainsRequests: string[] = [];
    stubFetch(gainsRequests, () => version);
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    const wrapper = ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
    );

    const { result } = renderHook(() => queries.useGains(), { wrapper });
    await waitFor(() => expect(result.current.isSuccess).toBe(true));
    expect(gainsRequests).toHaveLength(1);

    version = { ...VERSION, data_revision: "ledger-a:2" };
    await queryClient.refetchQueries({ queryKey: ["data-version"] });

    await waitFor(() => expect(gainsRequests).toHaveLength(2));
  });

  it("refetches gains when the server's day changes", async () => {
    let version = { ...VERSION };
    const gainsRequests: string[] = [];
    stubFetch(gainsRequests, () => version);
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    const wrapper = ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
    );

    const { result } = renderHook(() => queries.useGains(), { wrapper });
    await waitFor(() => expect(result.current.isSuccess).toBe(true));

    version = { ...VERSION, valuation_date: "2026-09-13" };
    await queryClient.refetchQueries({ queryKey: ["data-version"] });

    await waitFor(() => expect(gainsRequests).toHaveLength(2));
  });
});
