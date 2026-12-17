import "../styles.css";
import { QueryClient } from "@tanstack/react-query";
import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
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

const client = new QueryClient({
  defaultOptions: { queries: { retry: false } },
});

afterEach(() => {
  cleanup();
  client.clear();
  vi.unstubAllGlobals();
});

function tokenColour(token: string): string {
  const probe = document.createElement("span");
  probe.style.color = `var(${token})`;
  document.body.append(probe);
  const colour = getComputedStyle(probe).color;
  probe.remove();
  return colour;
}

// Red before Plan.PeriodFigures Phase 8b: there is no money summary line.
it.fails("keeps rounding neutral, gain amounts signed and the money summary muted", async () => {
  const gain = periodBlock({ total_return_base: money("29.01") });
  const loss = periodBlock({
    price_effect_base: money("-30.00"),
    end_value_base: money("80.00"),
    total_return_base: money("-29.01"),
  });

  for (const [block, percent, priceText, totalText, gainColour] of [
    [gain, "19.33", /^\+?28\.00$/, /^\+?29\.01$/, "--up"],
    [loss, "-19.33", /^[-−]30\.00$/, /^[-−]29\.01$/, "--down"],
  ] as const) {
    stubFetch(() =>
      gainsResponse({ totals: periodTotals(block, money(percent)) }, block),
    );
    const { unmount } = render(periodDashboard(client));
    const panel = await screen.findByRole("region", {
      name: "Portfolio gains, year to date",
    });
    const amounts = within(panel);
    const summary = amounts.getByText(matchesMoneyMovedSummary);
    expect(getComputedStyle(summary).color).toBe(tokenColour("--text-muted"));

    const roundingBar = amounts
      .getByText("Rounding")
      .closest(".wf-row")
      ?.querySelector(".wf-bar");
    if (!roundingBar) throw new Error("Missing rounding bar");
    for (const bar of [
      roundingBar,
      amounts.getByRole("img", { name: /^Rounding / }),
    ]) {
      expect(getComputedStyle(bar).backgroundColor).toBe(
        tokenColour("--wf-bar-subtotal"),
      );
    }

    for (const text of [priceText, totalText]) {
      expect(getComputedStyle(amounts.getByText(text)).color).toBe(
        tokenColour(gainColour),
      );
    }
    expect(getComputedStyle(amounts.getByText(/^[-−]7\.00$/)).color).toBe(
      tokenColour("--down"),
    );
    unmount();
    client.clear();
  }
});
