import "../styles.css";
import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import {
  money,
  periodBlock,
  periodTotals,
} from "../test/periodWaterfallFixtures";
import { GainsWaterfall } from "./GainsWaterfall";
import { periodWaterfallView } from "./waterfallViewModel";

afterEach(cleanup);

function tokenColour(token: string): string {
  const probe = document.createElement("span");
  probe.style.color = `var(${token})`;
  document.body.append(probe);
  const colour = getComputedStyle(probe).color;
  probe.remove();
  return colour;
}

// Red until Phase 5b (recorded on 740b5f8): periodWaterfallView throws not implemented.
it.fails("keeps period flows neutral and colours total amounts by sign", () => {
  const gain = periodBlock();
  const loss = periodBlock({
    price_effect_base: money("-30.00"),
    end_value_base: money("80.00"),
    total_return_base: money("-29.00"),
  });

  for (const [block, percent, totalText, totalColour] of [
    [gain, "19.33", /^\+?29\.00$/, "--up"],
    [loss, "-19.33", /^[-−]29\.00$/, "--down"],
  ] as const) {
    const view = periodWaterfallView(
      block,
      periodTotals(block, money(percent)),
      "simple",
      "absolute",
    );
    const { unmount } = render(
      <GainsWaterfall
        view={view}
        title="Portfolio gains, year to date"
        className="panel dashboard-waterfall"
        percentHeading={view.percentHeading}
        caption={view.caption}
      />,
    );
    const panel = screen.getByRole("region", {
      name: "Portfolio gains, year to date",
    });
    const flows = panel.querySelectorAll(".wf-bar.flow");
    expect(flows).toHaveLength(2);
    for (const bar of flows) {
      expect(getComputedStyle(bar).backgroundColor).toBe(
        tokenColour("--wf-bar-subtotal"),
      );
    }
    const amounts = within(panel);
    for (const text of [/^\+?50\.00$/, /^[-−]41\.00$/]) {
      expect(getComputedStyle(amounts.getByText(text)).color).toBe(
        tokenColour("--text-primary"),
      );
    }
    expect(getComputedStyle(amounts.getByText(totalText)).color).toBe(
      tokenColour(totalColour),
    );
    unmount();
  }
});
