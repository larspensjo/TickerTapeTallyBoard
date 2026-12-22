// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  act,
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
  ignoredSecurity,
  importAsset,
  importPreview,
  importResult,
  refreshPreview,
} from "../test/importPreview";
import { ImportView } from "./ImportView";

vi.mock("./useRefreshProgressLine", () => ({
  useRefreshProgressLine: () => null,
}));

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

    const reason = "Confirm the removals to update this import.";
    expect(await screen.findByText(reason)).toBeVisible();
    const updateButton = screen.getByRole("button", update);
    expect(updateButton).toBeDisabled();
    expect(updateButton).toHaveAccessibleDescription(reason);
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

  it("shows why the append confirmation is disabled", async () => {
    respondWith(refreshPreview());
    respondWith(importPreview({ replace_candidate_batch_id: 7 }));
    renderImport();
    chooseFile();

    fireEvent.click(await screen.findByRole("button", append));

    const reason = "Nothing to import for the selected securities.";
    expect(await screen.findByText(reason)).toBeVisible();
    const confirmButton = screen.getByRole("button", confirmAppend);
    expect(confirmButton).toBeDisabled();
    expect(confirmButton).toHaveAccessibleDescription(reason);
  });

  it("shows why importing a duplicate is disabled", async () => {
    respondWith(importPreview({ duplicate_of_batch_id: 7 }));
    renderImport();
    chooseFile();

    const reason = "Nothing to import for the selected securities.";
    expect(await screen.findByText(reason)).toBeVisible();
    const duplicateButton = screen.getByRole("button", {
      name: "Import anyway...",
    });
    expect(duplicateButton).toBeDisabled();
    expect(duplicateButton).toHaveAccessibleDescription(reason);
  });

  it("shows and describes the disabled refresh action when the ledger already matches", async () => {
    respondWith(
      refreshPreview(
        {},
        {
          assets: [
            importAsset("sto:unchanged", {
              name: "Unchanged AB",
              has_proposed_change: false,
            }),
          ],
        },
      ),
    );
    renderImport();
    chooseFile();

    const reason = "Nothing to update: the ledger already matches this export.";
    expect(await screen.findByText(reason)).toBeVisible();
    const updateButton = screen.getByRole("button", update);
    expect(updateButton).toBeDisabled();
    expect(updateButton).toHaveAccessibleDescription(reason);
  });
});

describe("Sharesight import preview", () => {
  it("has no Portfolio column or ignore action", async () => {
    respondWith(
      importPreview({
        assets: [importAsset("sto:example", { can_ignore: true })],
      }),
    );
    renderImport();
    fireEvent.click(screen.getByRole("button", { name: "Sharesight" }));
    chooseFile();

    expect(
      await screen.findByRole("columnheader", { name: "Asset" }),
    ).toBeVisible();
    expect(
      screen.queryByRole("columnheader", { name: "Portfolio" }),
    ).toBeNull();
    expect(
      screen.queryByRole("button", { name: "Not part of this portfolio" }),
    ).toBeNull();
  });
});

describe("Avanza ignore list controls", () => {
  const stock = importAsset("US0000000001", {
    name: "Alder Systems",
    can_ignore: true,
  });
  const fundKey = "se0000000002";
  const fund = ignoredSecurity("SE0000000002", {
    name: "Birch Index Fund",
    asset_keys: [fundKey],
    rows_after_ignored: 3,
    has_ledger_rows: true,
  });
  const absent = ignoredSecurity("IE0000000003", {
    name: "Cedar ETF",
    ignored_on: "2026-10-11",
    asset_keys: [],
    default_selected: false,
  });

  it("ignored line is collapsed with its count and un-ignore calls the endpoint", async () => {
    const locked = importAsset("LU0000000004", {
      name: "Dogwood Fractional Fund",
      default_selected: false,
      skipped_reason: "Fractional quantity",
      has_proposed_change: false,
    });
    respondWith(
      importPreview({
        assets: [stock, locked],
        excluded: [fundKey, locked.asset_key],
        ignored: [fund, absent],
      }),
    );
    fetchImport.mockResolvedValueOnce(Response.json({ removed: true }));
    respondWith(
      importPreview({
        assets: [stock, locked, importAsset(fundKey, { name: fund.name })],
        excluded: [locked.asset_key],
        ignored: [absent],
      }),
    );
    renderImport();
    chooseFile();

    expect(await screen.findByText("2 ignored securities")).toBeVisible();
    for (const entry of [fund, absent]) {
      const name = screen.queryByText(entry.name);
      if (name) {
        expect(name).not.toBeVisible();
      }
    }
    expect(screen.queryByRole("button", { name: /^Un-ignore\b/ })).toBeNull();
    expect(requestQuery(0).has("exclude")).toBe(false);

    fireEvent.click(screen.getByRole("button", { name: "Show" }));
    for (const entry of [fund, absent]) {
      expect(screen.getByText(entry.name)).toBeVisible();
      expect(screen.getByText(entry.isin)).toBeVisible();
      expect(screen.getByText(entry.ignored_on)).toBeVisible();
    }
    expect(screen.getByText("3 rows dated after you ignored it")).toBeVisible();
    expect(screen.getByText("has ledger rows")).toBeVisible();
    expect(screen.getByText("not in this export")).toBeVisible();
    fireEvent.click(screen.getAllByRole("button", { name: /^Un-ignore\b/ })[0]);

    await waitFor(() =>
      expect(fetchImport).toHaveBeenNthCalledWith(
        2,
        "/api/import/avanza/ignore-list/SE0000000002",
        expect.objectContaining({ method: "DELETE" }),
      ),
    );
    expect(
      await screen.findByRole("checkbox", { name: `Include ${fund.name}` }),
    ).toBeChecked();
    expect(requestQuery(2).get("exclude")).toBe(locked.asset_key);
  });

  it("ignore controls and file change are disabled while a change is pending or the preview is stale", async () => {
    respondWith(
      importPreview({ assets: [stock], excluded: [fundKey], ignored: [fund] }),
    );
    const respond: ((response: Response) => void)[] = [];
    const deferResponse = () =>
      new Promise<Response>((resolve) => {
        respond.push(resolve);
      });
    fetchImport
      .mockImplementationOnce(deferResponse)
      .mockImplementationOnce(deferResponse);
    renderImport();
    chooseFile();

    const mark = { name: "Not part of this portfolio" };
    fireEvent.click(await screen.findByRole("button", { name: "Show" }));
    expect(screen.getByRole("columnheader", { name: "Import" })).toBeVisible();
    expect(
      screen.getByRole("columnheader", { name: "Portfolio" }),
    ).toBeVisible();
    const stockRow = screen.getByRole("row", { name: new RegExp(stock.name) });
    expect(within(stockRow).getByRole("button", mark)).toBeVisible();
    const controls = () => [
      screen.getByRole("button", mark),
      screen.getByRole("button", { name: /^Un-ignore\b/ }),
      screen.getByRole("checkbox", { name: "Select all assets" }),
      screen.getByRole("checkbox", { name: `Include ${stock.name}` }),
      screen.getByLabelText("CSV file"),
    ];
    for (const control of controls()) {
      expect(control).toBeEnabled();
    }

    const markButton = screen.getByRole("button", mark);
    expect(markButton).toHaveAccessibleDescription(stock.name);
    fireEvent.click(markButton);
    await waitFor(() =>
      expect(fetchImport).toHaveBeenNthCalledWith(
        2,
        "/api/import/avanza/ignore-list/US0000000001",
        expect.objectContaining({ method: "PUT" }),
      ),
    );
    for (const control of controls()) {
      expect(control).toBeDisabled();
    }

    await act(async () => {
      respond[0](
        Response.json({
          isin: stock.asset_key,
          name: stock.name,
          ignored_on: fund.ignored_on,
        }),
      );
    });
    await waitFor(() => expect(fetchImport).toHaveBeenCalledTimes(3));
    expect(screen.getByRole("status")).toHaveTextContent("Updating preview…");
    expect(screen.queryByText("The preview needs to be updated.")).toBeNull();
    expect(requestQuery(2).get("exclude")?.split(",").sort()).toEqual([
      stock.asset_key,
      fundKey,
    ]);
    for (const control of controls()) {
      expect(control).toBeDisabled();
    }

    await act(async () => {
      respond[1](
        Response.json(
          importPreview({
            excluded: [stock.asset_key, fundKey],
            ignored: [
              ignoredSecurity(stock.asset_key, { name: stock.name }),
              fund,
            ],
          }),
        ),
      );
    });
    await waitFor(() =>
      expect(screen.getByLabelText("CSV file")).toBeEnabled(),
    );
  });
});
