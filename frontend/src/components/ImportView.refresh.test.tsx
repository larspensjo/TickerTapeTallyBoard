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
import { MemoryRouter } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ImportPreview, ImportResult } from "../api/types";
import {
  importAsset,
  importPreview,
  importResult,
  refreshPreview,
} from "../test/importPreview";
import { ImportView } from "./ImportView";

const fetchImport = vi.fn<typeof fetch>();

beforeEach(() => {
  vi.stubGlobal("fetch", fetchImport);
});

afterEach(() => {
  cleanup();
  fetchImport.mockReset();
  vi.unstubAllGlobals();
});

function renderImport() {
  const client = new QueryClient({
    defaultOptions: { mutations: { gcTime: 0 } },
  });
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <ImportView priceRefreshRunning={false} />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

function respondWith(response: ImportPreview | ImportResult) {
  fetchImport.mockResolvedValueOnce(Response.json(response));
}

function chooseFile() {
  const file = Object.assign(new File(["synthetic CSV"], "trades.csv"), {
    arrayBuffer: async () => new ArrayBuffer(4),
  });
  fireEvent.change(screen.getByLabelText("CSV file"), {
    target: { files: [file] },
  });
}

function requestQuery(callIndex: number) {
  return new URL(
    String(fetchImport.mock.calls[callIndex][0]),
    "http://localhost",
  ).searchParams;
}

const update = { name: "Update Avanza import" };
const append = { name: "Append as new batch…" };
const confirmAppend = { name: "Confirm append" };
const undo = { name: "Undo this import" };

function appendPreview() {
  return importPreview({
    replace_candidate_batch_id: 7,
    assets: [importAsset("sto:example", { name: "Example AB" })],
  });
}

describe("Avanza import preview", () => {
  it("preview names an absent kind and its kept count without blocking", async () => {
    respondWith(
      refreshPreview({ kept_absent_kinds: [{ kind: "DIVIDEND", count: 3 }] }),
    );
    renderImport();
    chooseFile();

    const notice = await screen.findByText(
      "dividend rows kept because the export contains no dividend rows.",
    );
    expect(notice).toHaveTextContent(
      "3 dividend rows kept because the export contains no dividend rows.",
    );
    expect(
      screen.queryByRole("checkbox", { name: /Avanza no longer lists/ }),
    ).toBeNull();
    await waitFor(() =>
      expect(screen.getByRole("button", update)).toBeEnabled(),
    );
  });

  it("refresh result has no Undo this import", async () => {
    const fund = importAsset("sto:fictional-fund", {
      name: "Fictional Fractional Fund",
      default_selected: false,
      skipped_reason: "Fractional quantity",
      has_proposed_change: false,
    });
    respondWith(
      refreshPreview(
        {
          removals: [
            {
              asset_key: "sto:example",
              name: "Example AB",
              kind: "DIVIDEND",
              trade_date: "2026-09-10",
              quantity: 5,
              labels: ["dividend re-stated by Avanza"],
            },
          ],
          removal_count: 1,
          requires_removal_tick: true,
          change_token: "confirmed-removal",
        },
        {
          assets: [importAsset("sto:example", { name: "Example AB" }), fund],
          excluded: [fund.asset_key],
        },
      ),
    );
    respondWith({ ...importResult(false), removed: 1, redated: 2, filled: 3 });
    renderImport();
    chooseFile();

    const updateButton = await screen.findByRole("button", update);
    expect(updateButton).toBeDisabled();
    expect(updateButton).toHaveAccessibleDescription(
      "Confirm the removals to update this import.",
    );
    expect(
      screen.getByRole("region", { name: "Will be removed" }),
    ).toBeVisible();
    const lockedFund = screen.getByRole("checkbox", {
      name: "Include Fictional Fractional Fund",
    });
    expect(lockedFund).toBeDisabled();
    expect(lockedFund).not.toBeChecked();
    expect(screen.getByText(/dividend re-stated by Avanza/)).toBeVisible();
    fireEvent.click(
      screen.getByRole("checkbox", {
        name: "Remove 1 row Avanza no longer lists",
      }),
    );
    await waitFor(() => expect(updateButton).toBeEnabled());
    fireEvent.click(updateButton);

    await screen.findByRole("button", { name: "View transactions" });
    expect(screen.getByText("Removed 1 · Re-dated 2 · Filled 3")).toBeVisible();
    expect(screen.queryByRole("button", undo)).toBeNull();
    expect(requestQuery(1).get("exclude")).toBe(fund.asset_key);
    expect(requestQuery(1).get("confirm_changes")).toBe("confirmed-removal");

    respondWith(refreshPreview());
    respondWith(appendPreview());
    respondWith(importResult(true));
    fireEvent.click(
      screen.getByRole("button", { name: "Import another file" }),
    );
    chooseFile();
    fireEvent.click(await screen.findByRole("button", append));
    const confirmButton = screen.getByRole("button", confirmAppend);
    await waitFor(() => expect(confirmButton).toBeEnabled());
    fireEvent.click(confirmButton);

    expect(await screen.findByRole("button", undo)).toBeEnabled();
    expect(
      screen.queryByText(/^Removed .* · Re-dated .* · Filled /),
    ).toBeNull();
  });

  it("preview lists a re-dated trade with both dates and the covered period", async () => {
    respondWith(
      refreshPreview({
        redated: [
          {
            asset_key: "sto:example",
            name: "Example AB",
            kind: "SELL",
            quantity: 4,
            old_date: "2026-05-10",
            new_date: "2026-05-13",
          },
        ],
      }),
    );
    renderImport();
    chooseFile();

    const changes = await screen.findByRole("region", {
      name: "Re-dated by Avanza",
    });
    expect(
      within(changes).getByRole("heading", { name: "Re-dated by Avanza" }),
    ).toBeVisible();
    expect(within(changes).getByText("2026-05-10 → 2026-05-13")).toBeVisible();
    expect(screen.getByText("Covers")).toHaveTextContent(
      "Covers 2026-01-01 – 2026-12-01",
    );
    expect(screen.getByText("Account Example account")).toBeVisible();
  });

  it("preview shows one date for same-day updates and labels settlement details", async () => {
    respondWith(
      refreshPreview({
        redated: [
          {
            asset_key: "sto:example",
            name: "Example AB",
            kind: "SELL",
            quantity: 4,
            old_date: "2026-05-10",
            new_date: "2026-05-10",
          },
        ],
        fills: [
          {
            asset_key: "sto:example",
            name: "Example AB",
            kind: "BUY",
            quantity: 8,
            trade_date: "2026-05-11",
            fx_rate_to_base: "10.5",
            source_value: null,
            source_currency: null,
            brokerage: null,
            brokerage_currency: null,
          },
        ],
      }),
    );
    renderImport();
    chooseFile();

    const changes = await screen.findByRole("region", {
      name: "Re-dated by Avanza",
    });
    expect(within(changes).getByRole("listitem").textContent).toMatch(
      /^Example AB · sell 4 · 2026-05-10 · Updated by Avanza$/,
    );
    expect(
      screen.getByRole("region", { name: "Settlement details will be added" }),
    ).toBeVisible();
  });

  it("append path validates against the append preview", async () => {
    const message = "A refresh requires an export from one account.";
    respondWith(
      refreshPreview({ refusal: { code: "refresh_account_unclear", message } }),
    );
    respondWith(appendPreview());
    respondWith(importResult(true));
    renderImport();
    chooseFile();

    const updateButton = await screen.findByRole("button", update);
    expect(updateButton).toBeDisabled();
    expect(updateButton).toHaveAccessibleDescription(message);
    expect(screen.getByText(message)).toBeVisible();
    const appendButton = screen.getByRole("button", append);
    expect(appendButton).toBeEnabled();
    fireEvent.click(appendButton);

    const confirmButton = screen.getByRole("button", confirmAppend);
    expect(confirmButton).toBeDisabled();
    await waitFor(() => expect(confirmButton).toBeEnabled());
    expect(requestQuery(1).get("mode")).toBe("append");
    fireEvent.click(confirmButton);

    await screen.findByRole("button", undo);
    expect(requestQuery(2).get("mode")).toBe("append");
    expect(requestQuery(2).has("confirm_changes")).toBe(false);
  });
});
