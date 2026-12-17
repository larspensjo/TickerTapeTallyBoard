import "@fontsource/inter/latin-400.css";
import "@fontsource/inter/latin-600.css";
import "@fontsource/jetbrains-mono/latin-500.css";
import "../styles.css";
import { QueryClient } from "@tanstack/react-query";
import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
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
} from "../test/periodWaterfallFixtures";
import { GainsWaterfall } from "./GainsWaterfall";
import { periodWaterfallView } from "./waterfallViewModel";

const client = new QueryClient({
  defaultOptions: { queries: { retry: false } },
});

afterEach(() => {
  cleanup();
  client.clear();
  vi.unstubAllGlobals();
});

function textRects(element: HTMLElement): DOMRect[] {
  const range = document.createRange();
  range.selectNodeContents(element);
  return Array.from(range.getClientRects());
}

// Red before Plan.PeriodFigures Phase 8b: there is no money summary line or step percent.
it.fails("fits the percent column and wraps the money summary and caption in a 420 px panel", async () => {
  await page.viewport(800, 900);
  const block = periodBlock({
    start_value_base: money("6252064.93"),
    bought_base: money("1111111.11"),
    price_effect_base: money("26595.70"),
    taken_out_base: money("3333333.33"),
    end_value_base: money("4056439.41"),
    total_return_base: money("26596.70"),
  });
  stubFetch(() =>
    gainsResponse(
      {
        percentage_method: "modified_dietz",
        display_percent_kind: "annualised",
      },
      block,
    ),
  );
  render(<main style={{ width: 420 }}>{periodDashboard(client)}</main>);

  const panel = await screen.findByRole("region", {
    name: "Portfolio gains, year to date",
  });
  await document.fonts.ready;
  const contents = within(panel);
  const summary = contents.getByText(matchesMoneyMovedSummary);
  const caption = contents.getByText(/Modified Dietz, annualised/);
  const panelBounds = panel.getBoundingClientRect();
  for (const text of ["% return", /^\+?0\.36%$/, /^\+?12\.34%$/]) {
    const cell = contents.getByText(text);
    const cellBounds = cell.getBoundingClientRect();
    const rects = textRects(cell);
    expect(new Set(rects.map(({ top }) => top)).size).toBe(1);
    expect(cell.scrollWidth).toBeLessThanOrEqual(cell.clientWidth);
    for (const rect of rects) {
      expect(rect.left).toBeGreaterThanOrEqual(cellBounds.left);
      expect(rect.right).toBeLessThanOrEqual(cellBounds.right);
      expect(rect.left).toBeGreaterThanOrEqual(panelBounds.left);
      expect(rect.right).toBeLessThanOrEqual(panelBounds.right);
    }
  }
  for (const text of [summary, caption]) {
    const rects = textRects(text);
    expect(new Set(rects.map(({ top }) => top)).size).toBeGreaterThan(1);
    for (const rect of rects) {
      expect(rect.left).toBeGreaterThanOrEqual(panelBounds.left);
      expect(rect.right).toBeLessThanOrEqual(panelBounds.right);
    }
  }
  expect(panelBounds.width).toBe(420);
  expect(panel.scrollWidth).toBeLessThanOrEqual(panel.clientWidth);
});

it("keeps the percent heading in lower case on a wide panel", async () => {
  await page.viewport(1400, 900);
  const block = periodBlock();
  const view = periodWaterfallView(
    block,
    periodTotals(block),
    "money_weighted",
    "absolute",
  );
  render(
    <main style={{ width: 700 }}>
      <GainsWaterfall
        view={view}
        title="Portfolio gains, all time"
        className="panel dashboard-waterfall"
        percentHeading={view.percentHeading}
        caption={view.caption}
      />
    </main>,
  );
  const panel = screen.getByRole("region", {
    name: "Portfolio gains, all time",
  });
  const heading = within(panel).getByText("% return");
  expect(getComputedStyle(heading).textTransform).toBe("none");
  expect(getComputedStyle(within(panel).getByText("SEK")).textTransform).toBe(
    "uppercase",
  );
});
