// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { useState } from "react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { DateRange, GainsPeriod, GainsResponse } from "../api/types";
import {
  dataRevision,
  gainsResponse,
  money,
  periodBlock,
  periodTotals,
  unavailablePeriodBlock,
  valuationDate,
} from "../test/periodWaterfallFixtures";
import { Dashboard } from "./Dashboard";

const KEY = "gains.returnMethod";
let client: QueryClient;

beforeEach(() => {
  localStorage.clear();
  client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
});

afterEach(() => {
  cleanup();
  client.clear();
  vi.unstubAllGlobals();
  localStorage.clear();
});

function DashboardWithDateSelection({
  preset = "ytd",
  customRange = { startDate: null, endDate: null },
}: {
  preset?: GainsPeriod;
  customRange?: DateRange;
}) {
  const [selected, setSelected] = useState(preset);
  const [range, setRange] = useState(customRange);
  return (
    <Dashboard
      selectedDatePreset={selected}
      customRange={range}
      valuationDate={valuationDate}
      onDatePresetChange={setSelected}
      onDateRangeChange={setRange}
    />
  );
}

function renderDashboard(preset?: GainsPeriod, customRange?: DateRange) {
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <DashboardWithDateSelection preset={preset} customRange={customRange} />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

function stubFetch(
  gains: (url: URL) => GainsResponse | Promise<GainsResponse> = () =>
    gainsResponse(),
) {
  const gainsRequests: URL[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn(async (path: string) => {
      const url = new URL(path, "http://localhost");
      switch (url.pathname) {
        case "/api/gains":
          gainsRequests.push(url);
          return Response.json(await gains(url));
        case "/api/data-version":
          return Response.json({
            data_revision: dataRevision,
            valuation_date: valuationDate,
            prices_refreshing: false,
          });
        case "/api/portfolio/value-history":
          return Response.json({
            data_revision: dataRevision,
            base_currency: "SEK",
            start_date: "2025-01-01",
            points: [],
          });
        case "/api/health":
          return Response.json({ mode: "demo" });
        default:
          throw new Error(`Unexpected request ${path}`);
      }
    }),
  );
  return gainsRequests;
}

// Red until Phase 5b (recorded on 740b5f8): both gains URLs omit method: [null, null] instead of [simple, xirr].
it.fails("dashboard requests gains with the stored method", async () => {
  const requests = stubFetch();
  localStorage.setItem(KEY, "simple");
  const first = renderDashboard();
  await waitFor(() => expect(requests).toHaveLength(1));
  first.unmount();
  client.clear();

  localStorage.removeItem(KEY);
  renderDashboard();
  await waitFor(() => expect(requests).toHaveLength(2));

  expect(
    requests.map(({ searchParams }) => searchParams.get("method")),
  ).toEqual(["simple", "xirr"]);
});

// Red until Phase 5b (recorded on 740b5f8): no region named "Portfolio gains, year to date".
it.fails("breakdown heading names the displayed period", async () => {
  stubFetch((url) =>
    url.searchParams.get("period") === "custom"
      ? gainsResponse({
          report_period: { start_date: "2026-03-01", end_date: valuationDate },
        })
      : gainsResponse(),
  );
  const first = renderDashboard();
  expect(
    await screen.findByRole("region", {
      name: "Portfolio gains, year to date",
    }),
  ).toBeInTheDocument();
  first.unmount();

  // The backend defaults an omitted custom end date to its valuation date.
  renderDashboard("custom", { startDate: "2026-03-01", endDate: null });
  expect(
    await screen.findByRole("region", {
      name: `Portfolio gains, 2026-03-01 to ${valuationDate}`,
    }),
  ).toBeInTheDocument();
});

// Red until Phase 5b (recorded on 740b5f8): no region named "Portfolio gains" while the next range loads.
it.fails("breakdown says Updating and names no period while the range loads", async () => {
  let releaseToday: () => void = () => undefined;
  const todayPending = new Promise<void>((resolve) => {
    releaseToday = resolve;
  });
  const requests = stubFetch(async (url) => {
    if (url.searchParams.get("period") === "today") {
      await todayPending;
      return gainsResponse({
        report_period: { start_date: valuationDate, end_date: valuationDate },
      });
    }
    return gainsResponse();
  });

  renderDashboard();
  await screen.findByText("Total return");

  try {
    const dateRange = screen.getByRole("group", {
      name: "Dashboard date range",
    });
    fireEvent.click(within(dateRange).getByRole("button", { name: "Today" }));
    await waitFor(() =>
      expect(
        requests.some((url) => url.searchParams.get("period") === "today"),
      ).toBe(true),
    );

    const panel = within(
      screen.getByRole("region", { name: "Portfolio gains" }),
    );
    expect(
      panel.getByRole("heading", { name: "Portfolio gains" }),
    ).toBeInTheDocument();
    expect(panel.getByText("Updating")).toBeInTheDocument();
  } finally {
    releaseToday();
  }

  expect(
    await screen.findByRole("region", { name: "Portfolio gains, today" }),
  ).toBeInTheDocument();
});

// Red until Phase 5b (recorded on 740b5f8): the panel still shows "% of cost"; no "% return" heading.
it.fails("total row shows the method-named percent", async () => {
  localStorage.setItem(KEY, "simple");
  stubFetch(() =>
    gainsResponse({
      percentage_method: "simple",
      totals: periodTotals(periodBlock(), money("19.33")),
    }),
  );
  renderDashboard();

  await screen.findByText("Total return");
  const panel = within(
    screen.getByRole("region", { name: /^Portfolio gains\b/ }),
  );
  expect(panel.getByText("% return")).toBeInTheDocument();
  expect(panel.getByText(/^\+?19\.33%$/)).toBeInTheDocument();
  expect(panel.getByText(/\bSimple\b/)).toBeInTheDocument();
});

// Red until Phase 5b (recorded on 740b5f8): the empty state shows no "2 incomplete" chip.
it.fails("nothing valued still shows the incomplete count", async () => {
  stubFetch(() => gainsResponse({}, unavailablePeriodBlock()));
  renderDashboard();

  await screen.findByText("No valued holdings in this interval.");
  const panel = within(
    screen.getByRole("region", { name: /^Portfolio gains\b/ }),
  );
  expect(
    panel.getByText("No valued holdings in this interval."),
  ).toBeInTheDocument();
  expect(panel.getByText("2 incomplete")).toBeInTheDocument();
});
