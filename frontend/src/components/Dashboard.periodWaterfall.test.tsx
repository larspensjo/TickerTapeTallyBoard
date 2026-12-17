// @vitest-environment jsdom

import { QueryClient } from "@tanstack/react-query";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { DateRange, GainsPeriod } from "../api/types";
import {
  matchesMoneyMovedSummary,
  periodDashboard,
  stubFetch,
} from "../test/periodWaterfallDashboardFixture";
import {
  gainsResponse,
  money,
  periodBlock,
  periodTotals,
  unavailablePeriodBlock,
  valuationDate,
} from "../test/periodWaterfallFixtures";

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

function renderDashboard(preset?: GainsPeriod, customRange?: DateRange) {
  return render(periodDashboard(client, preset, customRange));
}

it("dashboard requests gains with the stored method", async () => {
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

it("breakdown heading names the displayed period", async () => {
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

it("breakdown says Updating and names no period while the range loads", async () => {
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

it("total row shows the method-named percent", async () => {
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

// Red before Plan.PeriodFigures Phase 8b: the flows render as chart rows, not one summary line.
it.fails("breakdown shows money moved as one line", async () => {
  stubFetch();
  renderDashboard();
  const panel = within(
    await screen.findByRole("region", {
      name: "Portfolio gains, year to date",
    }),
  );

  const summary = panel.getByText(matchesMoneyMovedSummary);
  expect(summary.textContent).toMatch(
    /Value at start\s*[:=]?\s*100\.00.*Bought\s*[:=]?\s*\+?50\.00.*Taken out \(sales, dividends\)\s*[:=]?\s*\+?41\.00.*Value at end\s*[:=]?\s*138\.00/s,
  );
  expect(
    panel.queryAllByText("Bought").filter((label) => !summary.contains(label)),
  ).toHaveLength(0);
});

it("nothing valued still shows the incomplete count", async () => {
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
