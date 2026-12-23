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
import { App } from "../App";
import type { Conviction, Holding } from "../api/types";
import { holdingsFundamentals } from "../test/companyFiguresFixtures";
import { gainsResponse } from "../test/periodWaterfallFixtures";

vi.mock("./useAppMode", async () => {
  const { appModeViewModel } = await import("./appModeViewModel");
  return { useAppMode: () => appModeViewModel("development") };
});
vi.mock("./usePriceRefresh", () => ({
  usePriceRefresh: () => ({
    status: { running: false, warning: null },
    refresh: () => {},
  }),
}));
vi.mock("./RebalancePage", () => ({
  RebalancePage: () => <h1>Rebalance content</h1>,
}));
vi.mock("./AppFooter", () => ({ AppFooter: () => null }));

const zero = { status: "available", value: "0.00" } as const;
const noTarget = { status: "unavailable" as const, reasons: ["no_target"] };

function holding(
  id: number,
  name: string,
  conviction: Conviction,
  row_kind: Holding["row_kind"],
): Holding {
  return {
    instrument: {
      id,
      symbol: name.toUpperCase(),
      ticker: name.toUpperCase(),
      exchange: "STO",
      name,
      type: "Stock",
      currency: "SEK",
      conviction,
    },
    quantity: 1,
    cost_basis_native: "100.00",
    average_cost_native: "100.00",
    base: {
      status: "available",
      cost_basis_base: "100.00",
      average_cost_base: "100.00",
      fee_component_base: "0.00",
    },
    valuation: {
      market_value_base: { status: "available", value: "100.00" },
      unrealized_gain_base: zero,
      unrealized_gain_percent: zero,
      day_change_base: zero,
    },
    conviction_target: {
      conviction,
      status: "no_target",
      target_value_base: noTarget,
      target_gap_base: noTarget,
      target_gap_percent: noTarget,
    },
    row_kind,
    fundamentals: holdingsFundamentals(),
  };
}

/** A stand-in for the backend: every write moves the revision. */
function fakeServer() {
  return {
    revision: 1,
    saved: { Alpha: "Other", Beta: "Other", Gamma: "Other" } as Record<
      string,
      Conviction
    >,
    // Every instrument that is not open is on the watchlist, as in the backend.
    existing: ["Alpha", "Beta", "Gamma"],
    open: ["Alpha", "Beta"],
    ledger: "ledger-a",
    /** What the heartbeat reports, when it lags behind. */
    heartbeat: null as number | null,
    holdingsFail: false,
    fullListFails: false,
    saveFails: false,
    holdSave: null as Promise<void> | null,
    holdHoldings: null as Promise<void> | null,
    puts: [] as unknown[],
  };
}

let server = fakeServer();
let client: QueryClient;
const revision = (counter = server.revision) => `${server.ledger}:${counter}`;
const ids = ["Alpha", "Beta", "Gamma"];

async function respond(input: RequestInfo | URL, init?: RequestInit) {
  const url = new URL(String(input), "http://localhost");
  if (url.pathname === "/api/data-version") {
    return Response.json({
      data_revision: revision(server.heartbeat ?? server.revision),
      valuation_date: "2026-12-22",
      prices_refreshing: false,
      refresh_progress: null,
    });
  }
  if (url.pathname === "/api/instruments/convictions") {
    const { changes, ledger_id } = JSON.parse(String(init?.body)) as {
      ledger_id: string;
      changes: {
        instrument_id: number;
        conviction: Conviction;
        expected_conviction: Conviction;
      }[];
    };
    server.puts.push(changes);
    await server.holdSave;
    if (server.saveFails) {
      return Response.json({ error: "offline" }, { status: 500 });
    }
    if (ledger_id !== server.ledger) {
      return Response.json(
        { error: { code: "other_ledger", message: "another ledger" } },
        { status: 409 },
      );
    }
    if (
      changes.some(
        (change) => !server.existing.includes(ids[change.instrument_id - 1]),
      )
    ) {
      return Response.json(
        { error: { code: "not_found", message: "no such instrument" } },
        { status: 404 },
      );
    }
    if (
      changes.some(
        (change) =>
          server.saved[ids[change.instrument_id - 1]] !==
          change.expected_conviction,
      )
    ) {
      return Response.json(
        { error: { code: "conviction_changed", message: "changed elsewhere" } },
        { status: 409 },
      );
    }
    for (const change of changes) {
      server.saved[ids[change.instrument_id - 1]] = change.conviction;
    }
    server.revision += 1;
    return Response.json([], { headers: { "x-data-revision": revision() } });
  }
  if (url.pathname === "/api/holdings") {
    await server.holdHoldings;
    if (server.holdingsFail) {
      return Response.json({ error: "offline" }, { status: 500 });
    }
    const all = url.searchParams.get("include_watchlist") === "true";
    if (all && server.fullListFails) {
      return Response.json({ error: "offline" }, { status: 500 });
    }
    return Response.json({
      data_revision: revision(),
      holdings: [
        ...server.open.map((name) => ({ name, kind: "open" as const })),
        ...(all
          ? server.existing.filter((name) => !server.open.includes(name))
          : []
        ).map((name) => ({
          name,
          kind: "watchlist" as const,
        })),
      ].map(({ name, kind }) =>
        holding(ids.indexOf(name) + 1, name, server.saved[name], kind),
      ),
      hidden_watchlist_pool_count: 0,
    });
  }
  if (url.pathname === "/api/gains") {
    return Response.json(
      gainsResponse({ data_revision: revision(), rows: [] }),
    );
  }
  return Response.json({}, { status: 404 });
}

function gate() {
  let open = () => {};
  const closed = new Promise<void>((resolve) => {
    open = resolve;
  });
  return { closed, open };
}

/** What the heartbeat does when the backend's data has moved. */
async function refreshInBackground(change: () => void) {
  change();
  server.revision += 1;
  await act(async () => {
    await client.invalidateQueries({ queryKey: ["data-version"] });
  });
}

async function openPage() {
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={["/holdings"]}>
        <App />
      </MemoryRouter>
    </QueryClientProvider>,
  );
  await screen.findByRole("combobox", { name: "Conviction for Alpha" });
}

const select = (name: string) =>
  screen.getByRole("combobox", { name: `Conviction for ${name}` });
const choose = (name: string, value: Conviction) =>
  fireEvent.change(select(name), { target: { value } });
const filterBy = (value: string) =>
  fireEvent.change(screen.getByPlaceholderText("Filter instrument"), {
    target: { value },
  });
const button = (name: string) => screen.getByRole("button", { name });
const toolbar = () =>
  screen.getByRole("button", { name: /^Discard/ }).parentElement as HTMLElement;
const status = () => within(toolbar()).getByRole("status").textContent;
async function goTo(page: "Rebalance" | "Holdings") {
  fireEvent.click(screen.getByRole("link", { name: page }));
  await screen.findByRole("heading", {
    name: page === "Rebalance" ? "Rebalance content" : "Holdings",
  });
}
async function returnToHoldings() {
  await goTo("Holdings");
  await screen.findByRole("combobox", { name: "Conviction for Beta" });
}
const toggleWatchlist = () =>
  fireEvent.click(screen.getByRole("checkbox", { name: "Include watchlist" }));

beforeEach(() => {
  server = fakeServer();
  client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  vi.stubGlobal("fetch", respond);
});

afterEach(() => {
  cleanup();
  client.clear();
  localStorage.clear();
  vi.unstubAllGlobals();
});

describe("counting, saving and discarding", () => {
  it("shows no count and offers nothing to save before an edit", async () => {
    await openPage();

    expect(status()).toBe("");
    expect(button("Discard")).toBeDisabled();
    expect(button("Save changes")).toBeDisabled();
  });

  it("counts changes and drops one that is set back", async () => {
    await openPage();
    choose("Alpha", "High");
    choose("Beta", "Low");
    expect(status()).toBe("2 unsaved changes");

    choose("Beta", "Other");
    expect(status()).toBe("1 unsaved change");
    expect(button("Save 1 change")).toBeEnabled();
  });

  it("says how many the filter hides, and saves those too", async () => {
    await openPage();
    choose("Alpha", "High");
    choose("Beta", "Low");
    filterBy("alpha");

    expect(status()).toBe("2 unsaved changes: 1 hidden by the filter");
    fireEvent.click(button("Save 2 changes"));

    await waitFor(() => expect(status()).toBe(""));
    expect(server.puts).toEqual([
      [
        {
          instrument_id: 1,
          conviction: "High",
          expected_conviction: "Other",
        },
        {
          instrument_id: 2,
          conviction: "Low",
          expected_conviction: "Other",
        },
      ],
    ]);
  });

  it("discards hidden changes without saving", async () => {
    await openPage();
    choose("Beta", "Low");
    filterBy("alpha");
    fireEvent.click(button("Discard 1 change"));
    filterBy("");

    expect(status()).toBe("");
    expect(select("Beta")).toHaveValue("Other");
    expect(server.puts).toEqual([]);
  });

  it("still counts and saves a watchlist change after the watchlist is hidden", async () => {
    await openPage();
    toggleWatchlist();
    await screen.findByRole("combobox", { name: "Conviction for Gamma" });
    choose("Gamma", "Low");
    toggleWatchlist();

    await waitFor(() =>
      expect(status()).toBe("1 unsaved change: 1 not in this list"),
    );
    fireEvent.click(button("Save 1 change"));
    await waitFor(() => expect(server.saved.Gamma).toBe("Low"));
  });
});

describe("while and after saving", () => {
  it("locks the selectors during a save, so no edit is lost", async () => {
    const save = gate();
    server.holdSave = save.closed;
    await openPage();
    choose("Alpha", "High");
    fireEvent.click(button("Save 1 change"));

    await waitFor(() => expect(button("Saving…")).toBeDisabled());
    expect(select("Beta")).toBeDisabled();
    expect(button("Discard 1 change")).toBeDisabled();

    save.open();
    await waitFor(() => expect(select("Beta")).toBeEnabled());
  });

  it("measures new edits against the saved value before the refresh arrives", async () => {
    await openPage();
    const refresh = gate();
    server.holdHoldings = refresh.closed;
    choose("Alpha", "High");
    fireEvent.click(button("Save 1 change"));
    await waitFor(() => expect(status()).toBe(""));

    expect(select("Alpha")).toHaveValue("High");
    choose("Alpha", "Low");
    choose("Alpha", "Other");
    expect(status()).toBe("1 unsaved change");

    refresh.open();
    await waitFor(() => expect(client.isFetching()).toBe(0));
    expect(select("Alpha")).toHaveValue("Other");
    expect(status()).toBe("1 unsaved change");
  });

  it("follows a later outside change after a save", async () => {
    await openPage();
    choose("Alpha", "High");
    fireEvent.click(button("Save 1 change"));
    await waitFor(() => expect(status()).toBe(""));
    await waitFor(() => expect(client.isFetching()).toBe(0));

    await refreshInBackground(() => {
      server.saved.Alpha = "Medium";
    });
    await waitFor(() => expect(select("Alpha")).toHaveValue("Medium"));
  });

  it("keeps the changes when saving fails, and a retry clears the error", async () => {
    server.saveFails = true;
    await openPage();
    choose("Alpha", "High");
    fireEvent.click(button("Save 1 change"));

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Could not save conviction changes",
    );
    expect(status()).toBe("1 unsaved change");
    expect(select("Alpha")).toHaveValue("High");

    server.saveFails = false;
    fireEvent.click(button("Save 1 change"));
    await waitFor(() => expect(status()).toBe(""));
    expect(screen.queryByRole("alert")).toBeNull();
    expect(server.saved.Alpha).toBe("High");
  });

  it.each([
    ["Discard", () => fireEvent.click(button("Discard 1 change"))],
    ["setting it back", () => choose("Alpha", "Other")],
  ])("drops the save error after %s", async (_name, abandon) => {
    server.saveFails = true;
    await openPage();
    choose("Alpha", "High");
    fireEvent.click(button("Save 1 change"));
    await screen.findByRole("alert");

    abandon();
    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
    choose("Beta", "Low");
    expect(screen.queryByRole("alert")).toBeNull();
  });
});

describe("when the holdings data changes underneath", () => {
  it("forgets a change the data has caught up with, for good", async () => {
    await openPage();
    choose("Alpha", "High");
    await refreshInBackground(() => {
      server.saved.Alpha = "High";
    });
    await waitFor(() => expect(status()).toBe(""));

    await refreshInBackground(() => {
      server.saved.Alpha = "Low";
    });
    await waitFor(() => expect(select("Alpha")).toHaveValue("Low"));
    expect(status()).toBe("");
  });

  it("does not judge a new change by an older copy of the full list", async () => {
    await openPage();
    choose("Alpha", "Low");
    await waitFor(() => expect(client.isFetching()).toBe(0));
    fireEvent.click(button("Discard 1 change"));
    await refreshInBackground(() => {
      server.saved.Alpha = "High";
    });
    await waitFor(() => expect(select("Alpha")).toHaveValue("High"));

    const fullList = gate();
    server.holdHoldings = fullList.closed;
    choose("Alpha", "Low");
    expect(status()).toBe("1 unsaved change");
    fullList.open();
    await waitFor(() => expect(client.isFetching()).toBe(0));
    expect(status()).toBe("1 unsaved change");
    expect(screen.queryByText(/was dropped/)).toBeNull();
  });

  it("keeps the changes through a failed refresh", async () => {
    await openPage();
    choose("Alpha", "High");
    await refreshInBackground(() => {
      server.holdingsFail = true;
    });
    expect(
      await screen.findByText(
        "Could not load data. Your 1 unsaved change is kept.",
      ),
    ).toBeTruthy();

    server.holdingsFail = false;
    fireEvent.click(button("Retry"));
    await waitFor(() => expect(status()).toBe("1 unsaved change"));
    expect(select("Alpha")).toHaveValue("High");
  });

  it("keeps the changes and their buttons when the list becomes empty", async () => {
    await openPage();
    choose("Alpha", "High");
    await refreshInBackground(() => {
      server.open = [];
    });

    await waitFor(() =>
      expect(status()).toBe("1 unsaved change: 1 not in this list"),
    );
    fireEvent.click(button("Discard 1 change"));
    expect(await screen.findByText(/No holdings yet/)).toBeTruthy();
  });
});

describe("leaving the page and coming back", () => {
  it("keeps the changes, still unsaved, and saves them afterwards", async () => {
    await openPage();
    choose("Alpha", "High");
    choose("Beta", "Low");
    await goTo("Rebalance");
    await returnToHoldings();

    expect(status()).toBe("2 unsaved changes");
    expect(select("Alpha")).toHaveValue("High");
    expect(server.puts).toEqual([]);

    fireEvent.click(button("Save 2 changes"));
    await waitFor(() => expect(status()).toBe(""));
    expect(server.saved).toMatchObject({ Alpha: "High", Beta: "Low" });
  });

  it("gives way to a newer value and says so", async () => {
    await openPage();
    choose("Alpha", "High");
    choose("Beta", "Low");
    await goTo("Rebalance");
    await refreshInBackground(() => {
      server.saved.Alpha = "Medium";
    });
    await returnToHoldings();

    await screen.findByText(
      "Alpha was changed to Medium elsewhere, so your unsaved High was dropped.",
    );
    expect(select("Alpha")).toHaveValue("Medium");
    expect(status()).toBe("1 unsaved change");

    fireEvent.click(button("Save 1 change"));
    await waitFor(() => expect(server.saved.Beta).toBe("Low"));
    expect(server.saved.Alpha).toBe("Medium");

    fireEvent.click(button("Dismiss"));
    expect(screen.queryByText(/was dropped/)).toBeNull();
  });

  it("notices a newer value on a watchlist row that is not listed", async () => {
    await openPage();
    toggleWatchlist();
    await screen.findByRole("combobox", { name: "Conviction for Gamma" });
    choose("Gamma", "Low");
    await goTo("Rebalance");
    await returnToHoldings();
    expect(status()).toBe("1 unsaved change: 1 not in this list");

    await refreshInBackground(() => {
      server.saved.Gamma = "High";
    });
    await screen.findByText(
      "Gamma was changed to High elsewhere, so your unsaved Low was dropped.",
    );
    expect(status()).toBe("");
  });

  it("drops a change to a deleted instrument and says so", async () => {
    await openPage();
    choose("Alpha", "High");
    choose("Beta", "Low");
    await goTo("Rebalance");
    await refreshInBackground(() => {
      server.existing = ["Beta", "Gamma"];
      server.open = ["Beta"];
    });
    await returnToHoldings();

    await screen.findByText(
      "Alpha no longer exists, so your unsaved High was dropped.",
    );
    expect(status()).toBe("1 unsaved change");
  });

  it("keeps a change to a holding that was sold meanwhile", async () => {
    await openPage();
    choose("Alpha", "High");
    await goTo("Rebalance");
    await refreshInBackground(() => {
      server.open = ["Beta"];
    });
    await returnToHoldings();

    await waitFor(() =>
      expect(status()).toBe("1 unsaved change: 1 not in this list"),
    );
    expect(screen.queryByText(/was dropped/)).toBeNull();
  });

  it("refuses to overwrite a value that changed just before the save", async () => {
    await openPage();
    choose("Alpha", "High");
    choose("Beta", "Low");
    await waitFor(() => expect(client.isFetching()).toBe(0));
    // The app has not heard about this change yet.
    server.saved.Alpha = "Medium";
    server.revision += 1;
    fireEvent.click(button("Save 2 changes"));

    await screen.findByText(
      "Alpha was changed to Medium elsewhere, so your unsaved High was dropped.",
    );
    expect(server.puts).toHaveLength(1);
    expect(server.saved).toMatchObject({ Alpha: "Medium", Beta: "Other" });
    expect(status()).toBe("1 unsaved change");
  });

  it("lets the other changes be saved once a failed full list recovers", async () => {
    await openPage();
    choose("Alpha", "High");
    choose("Beta", "Low");
    await waitFor(() => expect(client.isFetching()).toBe(0));
    server.fullListFails = true;
    await refreshInBackground(() => {
      server.existing = ["Beta", "Gamma"];
      server.open = ["Beta"];
    });
    await waitFor(() =>
      expect(status()).toBe("2 unsaved changes: 1 not in this list"),
    );

    // The refusal does not move the revision, yet the list is asked for again.
    server.fullListFails = false;
    fireEvent.click(button("Save 2 changes"));
    await screen.findByText(
      "Alpha no longer exists, so your unsaved High was dropped.",
    );
    fireEvent.click(button("Save 1 change"));
    await waitFor(() => expect(server.saved.Beta).toBe("Low"));
  });

  it("does not let an older full list cancel a change made on newer data", async () => {
    await openPage();
    choose("Alpha", "Low");
    await waitFor(() => expect(client.isFetching()).toBe(0));
    fireEvent.click(button("Discard 1 change"));
    // The shown list moves ahead while the heartbeat still names the old data.
    server.heartbeat = 1;
    server.revision = 2;
    server.saved.Alpha = "High";
    await act(async () => {
      await client.refetchQueries({
        predicate: ({ queryKey }) =>
          queryKey[0] === "holdings" && queryKey[2] === false,
      });
    });
    await waitFor(() => expect(select("Alpha")).toHaveValue("High"));

    const fullList = gate();
    server.holdHoldings = fullList.closed;
    choose("Alpha", "Other");
    expect(status()).toBe("1 unsaved change");
    fullList.open();
    await waitFor(() => expect(client.isFetching()).toBe(0));
    expect(status()).toBe("1 unsaved change");
  });

  it("never carries a change over to another ledger", async () => {
    await openPage();
    choose("Alpha", "High");
    await waitFor(() => expect(client.isFetching()).toBe(0));
    // The backend restarts on another ledger; the app has not noticed.
    server.ledger = "ledger-b";
    fireEvent.click(button("Save 1 change"));

    await screen.findByText(
      "Alpha belongs to another ledger than the one now open, so your unsaved High was dropped.",
    );
    expect(server.puts).toHaveLength(1);
    expect(server.saved.Alpha).toBe("Other");
    expect(status()).toBe("");
  });

  it("finishes a save that was running when the page was left", async () => {
    const save = gate();
    server.holdSave = save.closed;
    await openPage();
    choose("Alpha", "High");
    fireEvent.click(button("Save 1 change"));
    await waitFor(() => expect(button("Saving…")).toBeDisabled());
    await goTo("Rebalance");
    await returnToHoldings();
    expect(button("Saving…")).toBeDisabled();
    expect(select("Beta")).toBeDisabled();

    save.open();
    await waitFor(() => expect(status()).toBe(""));
    expect(select("Alpha")).toHaveValue("High");
    expect(server.puts).toHaveLength(1);
  });
});
