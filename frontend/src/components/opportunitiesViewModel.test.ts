import { describe, expect, it } from "vitest";
import type {
  OpportunitiesResponse,
  OpportunityRow,
  OpportunityVerdictCode,
  OpportunityWindow,
  PriceChange,
} from "../api/types";
import { opportunityEvidence } from "../test/opportunityFixtures";
import {
  buildOpportunitiesViewModel,
  priceChangeReasonLabel,
  sortOpportunityRows,
} from "./opportunitiesViewModel";

let nextId = 1;

function opportunityRow(
  symbol: string,
  change: string | string[],
  options: { exchange?: string; freshness?: string; latest?: boolean } = {},
): OpportunityRow {
  const id = nextId++;
  const priceChange: PriceChange = Array.isArray(change)
    ? { status: "unavailable", reasons: change }
    : {
        status: "available",
        start_date: "2026-10-07",
        start_close: "412.512345",
        end_date: "2026-10-15",
        end_close: "377.8",
        change_percent: change,
      };
  return {
    evidence: null,
    instrument: {
      id,
      symbol,
      ticker: symbol,
      exchange: options.exchange ?? "STO",
      name: `${symbol} AB`,
      type: "Stock",
      currency: "SEK",
      conviction: "High",
    },
    quantity: 10,
    latest_close:
      options.latest === false
        ? null
        : {
            date: "2026-10-15",
            close: "377.8",
            currency: "SEK",
            source: "YAHOO",
            freshness: options.freshness ?? "fresh",
          },
    price_change: priceChange,
    average_cost_native: "398.20",
    price_vs_average_percent: { status: "available", value: "-5.12" },
    below_average: true,
    unrealized_gain_percent: { status: "available", value: "-6.03" },
    unrealized_gain_freshness: "fresh",
    conviction_target: {
      conviction: "High",
      status: "on_target",
      target_value_base: { status: "available", value: "1000.00" },
      target_gap_base: { status: "available", value: "0.00" },
      target_gap_percent: { status: "available", value: "0.00" },
    },
  };
}

function response(
  rows: OpportunityRow[],
  window: OpportunityWindow = "7d",
): OpportunitiesResponse {
  const startDates: Record<OpportunityWindow, string> = {
    "7d": "2026-10-08",
    "14d": "2026-10-01",
    "30d": "2026-09-15",
  };
  return {
    data_revision: "test",
    period: { window, start_date: startDates[window], end_date: "2026-10-15" },
    rows,
  };
}

function symbols(rows: { instrument: { symbol: string } }[]): string[] {
  return rows.map((row) => row.instrument.symbol);
}

describe("opportunity evidence disclosure", () => {
  const holding = {
    ...opportunityRow("DIP", "-8.00"),
    evidence: opportunityEvidence(),
  };
  const other = {
    ...opportunityRow("OTHER", "-3.00"),
    evidence: opportunityEvidence(),
  };
  const input = {
    requestedWindow: "7d" as const,
    order: "best_candidates_first" as const,
    isError: false,
    errorMessage: null,
  };

  it("starts collapsed and expands only the selected holding with a verdict", () => {
    expect(
      buildOpportunitiesViewModel({
        ...input,
        response: response([holding, other]),
      }).rows.every((row) => !row.isExpanded),
    ).toBe(true);
    const model = buildOpportunitiesViewModel({
      ...input,
      response: response([holding, other]),
      expandedInstrumentId: holding.instrument.id,
    });
    expect(
      model.rows
        .filter((row) => row.isExpanded)
        .map((row) => row.instrument.id),
    ).toEqual([holding.instrument.id]);
  });

  it.each(["7d", "14d", "30d"] as const)(
    "keeps expansion in window %s after sorting",
    (window) => {
      const model = buildOpportunitiesViewModel({
        ...input,
        response: response([holding, other], window),
        requestedWindow: window,
        order: "risers_first",
        expandedInstrumentId: holding.instrument.id,
      });
      expect(
        model.rows
          .filter((row) => row.isExpanded)
          .map((row) => row.instrument.id),
      ).toEqual([holding.instrument.id]);
    },
  );

  it("does not expand a holding that lost its verdict, or one no longer shown", () => {
    for (const rows of [[{ ...holding, evidence: null }, other], [other], []]) {
      const model = buildOpportunitiesViewModel({
        ...input,
        response: response(rows),
        expandedInstrumentId: holding.instrument.id,
      });
      expect(model.rows.every((row) => !row.isExpanded)).toBe(true);
      expect(model.expandedInstrumentId).toBeNull();
    }
  });
});

describe("sortOpportunityRows", () => {
  const rows = [
    opportunityRow("NONE", ["no_price_source"]),
    opportunityRow("UP", "4.20"),
    opportunityRow("DOWN", "-8.41"),
    opportunityRow("AAA", ["start_close_too_old"]),
    opportunityRow("FLAT", "0.00"),
  ];

  it("puts the biggest fallers first, unavailable rows last by symbol", () => {
    expect(symbols(sortOpportunityRows(rows, "fallers_first"))).toEqual([
      "DOWN",
      "FLAT",
      "UP",
      "AAA",
      "NONE",
    ]);
  });

  it("puts the biggest risers first, unavailable rows still last by symbol", () => {
    expect(symbols(sortOpportunityRows(rows, "risers_first"))).toEqual([
      "UP",
      "FLAT",
      "DOWN",
      "AAA",
      "NONE",
    ]);
  });

  it("breaks ties by symbol, then exchange", () => {
    const tied = [
      opportunityRow("BBB", "-1.00"),
      opportunityRow("AAA", "-1.00", { exchange: "NYSE" }),
      opportunityRow("AAA", "-1.00", { exchange: "NASDAQ" }),
    ];

    for (const order of ["fallers_first", "risers_first"] as const) {
      expect(
        sortOpportunityRows(tied, order).map(
          (row) => `${row.instrument.symbol}/${row.instrument.exchange}`,
        ),
      ).toEqual(["AAA/NASDAQ", "AAA/NYSE", "BBB/STO"]);
    }
  });

  it("does not reorder its input", () => {
    const input = [opportunityRow("B", "1.00"), opportunityRow("A", "-1.00")];
    sortOpportunityRows(input, "fallers_first");
    expect(symbols(input)).toEqual(["B", "A"]);
  });
});

describe("buildOpportunitiesViewModel", () => {
  it.each(["70.0", "53.7840", "168.716301"])(
    "formats a period low like the Latest price column for %s",
    (value) => {
      const row = opportunityRow("A", "-8.00");
      const evidence = opportunityEvidence();
      row.evidence = evidence;
      const priceRow = opportunityRow("B", "-8.00");
      if (!row.latest_close || !priceRow.latest_close)
        throw new Error("Missing fixture latest close");
      row.latest_close.close = "200";
      priceRow.latest_close.close = value;
      evidence.checks.stopped_falling = {
        state: "yes",
        reasons: [],
        latest_close: "200",
        low_close: value,
        low_date: "2026-10-12",
        low_age_trading_days: 3,
      };
      const model = buildOpportunitiesViewModel({
        response: response([row, priceRow]),
        requestedWindow: "7d",
        order: "fallers_first",
        isError: false,
        errorMessage: null,
      });
      const rendered = model.rows[0];
      const low = rendered.checks.find(
        (check) => check.key === "stopped_falling",
      );
      const lowPrice = low?.parts.find((part) => part.figure)?.text;
      expect(lowPrice).toBeTruthy();
      expect(model.rows[1].latestPrice?.label).toBe(`SEK ${lowPrice}`);
      expect(low?.parts.map((part) => part.text).join("")).toBe(
        `yes: up from the period low of ${lowPrice} on 12 Oct`,
      );
    },
  );

  it("names the column from the response window when it matches the request", () => {
    for (const [window, label, subtitle] of [
      ["7d", "1-week price change", "Closes from 8 Oct to 15 Oct"],
      ["14d", "2-week price change", "Closes from 1 Oct to 15 Oct"],
      ["30d", "30-day price change", "Closes from 15 Sep to 15 Oct"],
    ] as const) {
      const model = buildOpportunitiesViewModel({
        response: response([opportunityRow("A", "1.00")], window),
        requestedWindow: window,
        order: "fallers_first",
        isError: false,
        errorMessage: null,
      });

      expect(model.status).toBe("available");
      expect(model.changeColumnLabel).toBe(label);
      expect(model.periodSubtitle).toBe(subtitle);
      expect(model.isUpdating).toBe(false);
    }
  });

  it("stops naming a period while the rows belong to another window", () => {
    const model = buildOpportunitiesViewModel({
      response: response([opportunityRow("A", "1.00")], "7d"),
      requestedWindow: "30d",
      order: "fallers_first",
      isError: false,
      errorMessage: null,
    });

    expect(model.status).toBe("available");
    expect(model.rows).toHaveLength(1);
    expect(model.changeColumnLabel).toBe("Price change");
    expect(model.isUpdating).toBe(true);
    expect(model.periodSubtitle).toBeNull();
  });

  it("reports an error when the requested window fails while another window's rows are shown", () => {
    const model = buildOpportunitiesViewModel({
      response: response([opportunityRow("A", "1.00")], "7d"),
      requestedWindow: "30d",
      order: "fallers_first",
      isError: true,
      errorMessage: "Server unavailable",
    });

    expect(model).toMatchObject({
      status: "error",
      message: "Server unavailable",
      rows: [],
      periodSubtitle: null,
    });
  });

  it("labels an available change with sign, tone and the closes used", () => {
    const model = buildOpportunitiesViewModel({
      response: response([
        opportunityRow("DOWN", "-8.41"),
        opportunityRow("UP", "1234.50"),
        opportunityRow("FLAT", "0.00"),
      ]),
      requestedWindow: "7d",
      order: "fallers_first",
      isError: false,
      errorMessage: null,
    });

    const [down, flat, up] = model.rows;
    expect(down).toMatchObject({
      changeAvailable: true,
      changeLabel: "-8.41%",
      changeTone: "down",
      changeTooltip: "From 7 Oct close 412.51 to 15 Oct close 377.8",
    });
    expect(flat).toMatchObject({ changeLabel: "0.00%", changeTone: "flat" });
    expect(up).toMatchObject({ changeLabel: "+1,234.50%", changeTone: "up" });
    expect(down.latestPrice).toEqual({
      label: "SEK 377.8",
      freshnessKind: "fresh",
      freshnessLabel: "Fresh",
    });
  });

  it("renders unavailable reasons as plain language with the start date", () => {
    expect(priceChangeReasonLabel("no_price_source", "2026-10-08")).toBe(
      "No price source",
    );
    expect(priceChangeReasonLabel("missing_latest_close", "2026-10-08")).toBe(
      "No price yet",
    );
    expect(
      priceChangeReasonLabel("no_close_since_period_start", "2026-10-08"),
    ).toBe("No price since 8 Oct");
    expect(priceChangeReasonLabel("missing_start_close", "2026-10-08")).toBe(
      "No price before 8 Oct",
    );
    expect(priceChangeReasonLabel("start_close_too_old", "2026-10-08")).toBe(
      "No price near 8 Oct",
    );
    expect(
      priceChangeReasonLabel("start_close_source_mismatch", "2026-10-08"),
    ).toBe("Prices from different sources");
    expect(
      priceChangeReasonLabel("start_close_currency_mismatch", "2026-10-08"),
    ).toBe("Prices in different currencies");
    expect(priceChangeReasonLabel("zero_start_close", "2026-10-08")).toBe(
      "Start price is zero",
    );
    expect(priceChangeReasonLabel("split_in_period", "2026-10-08")).toBe(
      "Share split in this period",
    );

    const model = buildOpportunitiesViewModel({
      response: response([opportunityRow("GAP", ["start_close_too_old"])]),
      requestedWindow: "7d",
      order: "fallers_first",
      isError: false,
      errorMessage: null,
    });
    expect(model.rows[0]).toMatchObject({
      changeAvailable: false,
      changeLabel: "No price near 8 Oct",
    });
  });

  it("keeps the warning stale signal on the latest price when the change is unavailable", () => {
    const model = buildOpportunitiesViewModel({
      response: response([
        opportunityRow("OLD", ["no_close_since_period_start"], {
          freshness: "warning_stale_10_days",
        }),
        opportunityRow("MINOR", "-1.00", { freshness: "minor_stale_1_days" }),
        opportunityRow("NONE", ["no_price_source"], { latest: false }),
      ]),
      requestedWindow: "7d",
      order: "fallers_first",
      isError: false,
      errorMessage: null,
    });

    const byName = new Map(
      model.rows.map((row) => [row.instrument.symbol, row]),
    );
    expect(byName.get("OLD")?.latestPrice).toEqual({
      label: "SEK 377.8",
      freshnessKind: "warning_stale",
      freshnessLabel: "Stale 10 days",
    });
    expect(byName.get("MINOR")?.latestPrice?.freshnessKind).toBe("minor_stale");
    expect(byName.get("NONE")?.latestPrice).toBeNull();
  });

  it("reports an empty ledger as empty", () => {
    const model = buildOpportunitiesViewModel({
      response: response([]),
      requestedWindow: "7d",
      order: "fallers_first",
      isError: false,
      errorMessage: null,
    });

    expect(model.status).toBe("empty");
    expect(model.message).toBe("No holdings yet.");
  });

  it("reports an error with its message, and loading before any response", () => {
    expect(
      buildOpportunitiesViewModel({
        requestedWindow: "7d",
        order: "fallers_first",
        isError: true,
        errorMessage: "Server unavailable",
      }),
    ).toMatchObject({ status: "error", message: "Server unavailable" });

    expect(
      buildOpportunitiesViewModel({
        requestedWindow: "7d",
        order: "fallers_first",
        isError: false,
        errorMessage: null,
      }),
    ).toMatchObject({ status: "loading", rows: [] });
  });
});

describe("opportunity context columns", () => {
  function contextRow(
    symbol: string,
    overrides: Partial<OpportunityRow>,
  ): OpportunityRow {
    return { ...opportunityRow(symbol, "-1.00"), ...overrides };
  }

  function rowsFor(rows: OpportunityRow[]) {
    const model = buildOpportunitiesViewModel({
      response: response(rows),
      requestedWindow: "7d",
      order: "fallers_first",
      isError: false,
      errorMessage: null,
    });
    return new Map(model.rows.map((row) => [row.instrument.symbol, row]));
  }

  it("takes the below-average marker from the backend flag, not the rounded percent", () => {
    const rows = rowsFor([
      contextRow("HAIR", {
        price_vs_average_percent: { status: "available", value: "0.00" },
        below_average: true,
      }),
      contextRow("EQUAL", {
        price_vs_average_percent: { status: "available", value: "0.00" },
        below_average: false,
      }),
      contextRow("NONE", {
        price_vs_average_percent: {
          status: "unavailable",
          reasons: ["price_currency_mismatch"],
        },
        below_average: null,
      }),
    ]);

    expect(rows.get("HAIR")).toMatchObject({
      belowAverage: true,
      vsAverage: { available: true, label: "0.00%", tone: "flat" },
    });
    expect(rows.get("EQUAL")?.belowAverage).toBe(false);
    expect(rows.get("NONE")?.belowAverage).toBe(false);
  });

  it("colours vs-average and gain by plain sign", () => {
    const rows = rowsFor([
      contextRow("BELOW", {
        price_vs_average_percent: { status: "available", value: "-5.12" },
        unrealized_gain_percent: { status: "available", value: "-6.03" },
      }),
      contextRow("ABOVE", {
        price_vs_average_percent: { status: "available", value: "10.00" },
        unrealized_gain_percent: { status: "available", value: "79.95" },
      }),
      contextRow("TINY", {
        unrealized_gain_percent: { status: "available", value: "-0.00" },
      }),
    ]);

    expect(rows.get("BELOW")?.vsAverage).toMatchObject({
      label: "-5.12%",
      tone: "down",
    });
    expect(rows.get("BELOW")?.gain).toMatchObject({
      label: "-6.03%",
      tone: "down",
    });
    expect(rows.get("ABOVE")?.vsAverage).toMatchObject({
      label: "+10.00%",
      tone: "up",
    });
    expect(rows.get("ABOVE")?.gain).toMatchObject({
      label: "+79.95%",
      tone: "up",
    });
    expect(rows.get("TINY")?.gain).toMatchObject({
      label: "-0.00%",
      tone: "flat",
    });
  });

  it("explains unavailable vs-average and gain values in plain language", () => {
    const rows = rowsFor([
      contextRow("CURRENCY", {
        price_vs_average_percent: {
          status: "unavailable",
          reasons: ["price_currency_mismatch"],
        },
        unrealized_gain_percent: {
          status: "unavailable",
          reasons: ["missing_fx"],
        },
      }),
      contextRow("ZERO", {
        price_vs_average_percent: {
          status: "unavailable",
          reasons: ["zero_average_cost"],
        },
      }),
      contextRow("UNMAPPED", {
        price_change: { status: "unavailable", reasons: ["no_price_source"] },
        latest_close: null,
        price_vs_average_percent: {
          status: "unavailable",
          reasons: ["missing_latest_close"],
        },
        below_average: null,
        unrealized_gain_percent: {
          status: "unavailable",
          reasons: ["missing_price"],
        },
        unrealized_gain_freshness: null,
      }),
    ]);

    expect(rows.get("CURRENCY")?.vsAverage).toMatchObject({
      available: false,
      label: "Price in another currency",
    });
    expect(rows.get("CURRENCY")?.gain).toMatchObject({
      available: false,
      label: "Missing FX",
    });
    expect(rows.get("ZERO")?.vsAverage.label).toBe("Average price is zero");
    expect(rows.get("UNMAPPED")?.vsAverage.label).toBe("No price source");
    expect(rows.get("UNMAPPED")?.gain).toMatchObject({
      available: false,
      label: "No price source",
    });
  });

  it("signals the gain's own freshness separately from the latest price", () => {
    const rows = rowsFor([
      contextRow("STALEFX", {
        unrealized_gain_freshness: "warning_stale_8_days",
      }),
      contextRow("MINORFX", {
        unrealized_gain_freshness: "minor_stale_1_days",
      }),
      contextRow("FRESH", { unrealized_gain_freshness: "fresh" }),
      contextRow("NOPAIR", { unrealized_gain_freshness: null }),
    ]);

    expect(rows.get("STALEFX")?.gainFreshness).toEqual({
      kind: "warning_stale",
      label: "Stale 8 days",
    });
    expect(rows.get("STALEFX")?.latestPrice?.freshnessKind).toBe("fresh");
    expect(rows.get("MINORFX")?.gainFreshness?.kind).toBe("minor_stale");
    expect(rows.get("FRESH")?.gainFreshness?.kind).toBe("fresh");
    expect(rows.get("NOPAIR")?.gainFreshness).toBeNull();
  });

  it("draws the target bar only when a gap can be computed", () => {
    const unavailable = {
      status: "unavailable" as const,
      reasons: ["no_target"],
    };
    const rows = rowsFor([
      contextRow("ONTARGET", {}),
      contextRow("ABOVE", {
        conviction_target: {
          conviction: "High",
          status: "above",
          target_value_base: { status: "available", value: "900.00" },
          target_gap_base: { status: "available", value: "300.00" },
          target_gap_percent: { status: "available", value: "33.33" },
        },
      }),
      contextRow("NOTARGET", {
        conviction_target: {
          conviction: "Other",
          status: "no_target",
          target_value_base: unavailable,
          target_gap_base: unavailable,
          target_gap_percent: unavailable,
        },
      }),
      contextRow("EXCLUDED", {
        conviction_target: {
          conviction: "High",
          status: "excluded_unavailable",
          target_value_base: unavailable,
          target_gap_base: unavailable,
          target_gap_percent: unavailable,
        },
      }),
      contextRow("UNAVAILABLE", {
        conviction_target: {
          conviction: "High",
          status: "unavailable",
          target_value_base: unavailable,
          target_gap_base: unavailable,
          target_gap_percent: unavailable,
        },
      }),
    ]);

    expect(rows.get("ONTARGET")?.targetBar?.side).toBe("on_target");
    expect(rows.get("ABOVE")?.targetBar).toMatchObject({ side: "above" });
    expect(rows.get("ABOVE")?.targetBar?.tooltip).toContain(
      "Gap SEK 300.00 (33.33%)",
    );
    expect(rows.get("NOTARGET")?.targetBar).toBeNull();
    expect(rows.get("EXCLUDED")?.targetBar).toBeNull();
    expect(rows.get("UNAVAILABLE")?.targetBar).toBeNull();
  });
});

describe("best candidates first", () => {
  const codes: OpportunityVerdictCode[] = [
    "sentiment_dip_candidate",
    "possible_candidate_report_timing_unknown",
    "not_enough_data",
    "fell_for_a_reason",
    "normal_movement",
  ];
  function withVerdict(
    symbol: string,
    change: string,
    code: OpportunityVerdictCode,
  ): OpportunityRow {
    return {
      ...opportunityRow(symbol, change),
      evidence: opportunityEvidence(code),
    };
  }

  it("orders every tier before rows without verdicts, then unavailable rows", () => {
    const rows = [
      opportunityRow("UNAVAILABLE", ["no_price_source"]),
      opportunityRow("RISER", "1.00"),
      opportunityRow("FLAT", "0.00"),
      opportunityRow("BIGGER_RISER", "5.00"),
      ...codes
        .map((code, i) => withVerdict(code, `${-i - 1}.00`, code))
        .reverse(),
    ];
    expect(symbols(sortOpportunityRows(rows, "best_candidates_first"))).toEqual(
      [...codes, "FLAT", "RISER", "BIGGER_RISER", "UNAVAILABLE"],
    );
  });

  it.each([{ change: "-8.00" }, { change: ["no_price_source"] }] as const)(
    "treats a missing evidence property like null for change $change",
    ({ change }) => {
      const legacy = opportunityRow(
        "LEGACY",
        typeof change === "string" ? change : [...change],
      );
      Reflect.deleteProperty(legacy, "evidence");
      const model = buildOpportunitiesViewModel({
        response: response([
          legacy,
          withVerdict("NORMAL", "-1.00", "normal_movement"),
        ]),
        requestedWindow: "7d",
        order: "best_candidates_first",
        isError: false,
        errorMessage: null,
      });
      expect(model.rows.map((row) => row.instrument.symbol)).toEqual([
        "NORMAL",
        "LEGACY",
      ]);
      expect(model.rows[1].verdict).toBeNull();
      const noVerdicts = buildOpportunitiesViewModel({
        response: response([legacy, opportunityRow("RISER", "1.00")]),
        requestedWindow: "7d",
        order: "best_candidates_first",
        isError: false,
        errorMessage: null,
      });
      expect(noVerdicts.hasVerdicts).toBe(false);
      expect(noVerdicts.rows.every((row) => row.verdict === null)).toBe(true);
      expect(noVerdicts.rows.map((row) => row.instrument.symbol)).toEqual(
        typeof change === "string" ? ["LEGACY", "RISER"] : ["RISER", "LEGACY"],
      );
    },
  );

  it.each(["future_verdict", "toString", "__proto__"])(
    "shows unknown code %s neutrally after Normal movement and before absent verdicts",
    (code) => {
      const model = buildOpportunitiesViewModel({
        response: response([
          opportunityRow("NO_VERDICT", "-30.00"),
          withVerdict("UNKNOWN", "-20.00", code as OpportunityVerdictCode),
          withVerdict("NORMAL", "-1.00", "normal_movement"),
        ]),
        requestedWindow: "7d",
        order: "best_candidates_first",
        isError: false,
        errorMessage: null,
      });
      expect(model.rows.map((row) => row.instrument.symbol)).toEqual([
        "NORMAL",
        "UNKNOWN",
        "NO_VERDICT",
      ]);
      expect(model.rows[1].verdict).toEqual({
        label: "Unknown verdict",
        tone: "neutral",
        because: "",
        cautions: [],
      });
      expect(model.hasVerdicts).toBe(true);
    },
  );

  it.each(codes)(
    "orders displayed change inside %s, then symbol and exchange",
    (code) => {
      const exchangeTie = { ...withVerdict("AAA", "-8.00", code) };
      exchangeTie.instrument = { ...exchangeTie.instrument, exchange: "NYSE" };
      const otherExchange = { ...withVerdict("AAA", "-8.00", code) };
      otherExchange.instrument = {
        ...otherExchange.instrument,
        exchange: "NASDAQ",
      };
      const rows = [
        withVerdict("TINY", "-0.00", code),
        withVerdict("BBB", "-8.00", code),
        exchangeTie,
        withVerdict("BIGGEST", "-10.00", code),
        otherExchange,
      ];
      expect(
        sortOpportunityRows(rows, "best_candidates_first").map(
          (row) => `${row.instrument.symbol}/${row.instrument.exchange}`,
        ),
      ).toEqual([
        "BIGGEST/STO",
        "AAA/NASDAQ",
        "AAA/NYSE",
        "BBB/STO",
        "TINY/STO",
      ]);
      expect(symbols(rows)).toEqual(["TINY", "BBB", "AAA", "BIGGEST", "AAA"]);
    },
  );

  it("breaks unavailable ties by symbol then exchange", () => {
    const rows = [
      opportunityRow("BBB", ["no_price_source"]),
      opportunityRow("AAA", ["no_price_source"], { exchange: "NYSE" }),
      opportunityRow("AAA", ["no_price_source"], { exchange: "NASDAQ" }),
    ];
    expect(
      sortOpportunityRows(rows, "best_candidates_first").map(
        (row) => `${row.instrument.symbol}/${row.instrument.exchange}`,
      ),
    ).toEqual(["AAA/NASDAQ", "AAA/NYSE", "BBB/STO"]);
  });

  it("ignores verdict tiers in the two price-change orders", () => {
    const rows = [
      withVerdict("CANDIDATE", "-1.00", codes[0]),
      withVerdict("NORMAL", "-10.00", codes[4]),
    ];
    expect(symbols(sortOpportunityRows(rows, "fallers_first"))).toEqual([
      "NORMAL",
      "CANDIDATE",
    ]);
    expect(symbols(sortOpportunityRows(rows, "risers_first"))).toEqual([
      "CANDIDATE",
      "NORMAL",
    ]);
  });

  it("does not let cautions change ordering", () => {
    const cautioned = withVerdict("CAUTIONED", "-10.00", codes[0]);
    if (cautioned.evidence)
      cautioned.evidence.verdict.cautions = [
        "loss_making",
        "report_coming_soon",
        "no_target",
      ];
    expect(
      symbols(
        sortOpportunityRows(
          [withVerdict("CLEAR", "-1.00", codes[0]), cautioned],
          "best_candidates_first",
        ),
      ),
    ).toEqual(["CAUTIONED", "CLEAR"]);
  });

  it("exposes verdict text and note visibility only when evidence is supplied", () => {
    const model = buildOpportunitiesViewModel({
      response: response([
        opportunityRow("RISER", "1.00"),
        withVerdict("CANDIDATE", "-1.00", codes[0]),
      ]),
      requestedWindow: "7d",
      order: "best_candidates_first",
      isError: false,
      errorMessage: null,
    });
    expect(model.hasVerdicts).toBe(true);
    expect(model.rows[0].verdict?.label).toBe("Sentiment-dip candidate");
    expect(model.rows[1].verdict).toBeNull();
    const noVerdicts = buildOpportunitiesViewModel({
      response: response([opportunityRow("RISER", "1.00")]),
      requestedWindow: "7d",
      order: "best_candidates_first",
      isError: false,
      errorMessage: null,
    });
    expect(noVerdicts.hasVerdicts).toBe(false);
  });
});
