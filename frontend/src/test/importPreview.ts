import type {
  ImportAssetGroup,
  ImportCounts,
  ImportIgnoredSecurity,
  ImportPreview,
  ImportRefreshPreview,
  ImportResult,
} from "../api/types";

const counts: ImportCounts = {
  rows: 1,
  buys: 1,
  sells: 0,
  splits: 0,
  dividends: 0,
  new_instruments: 0,
  skipped: 0,
  warnings: 0,
  errors: 0,
};

export function importAsset(
  assetKey: string,
  overrides: Partial<ImportAssetGroup> = {},
): ImportAssetGroup {
  return {
    asset_key: assetKey,
    name: assetKey,
    currency: "SEK",
    buys: 1,
    sells: 0,
    splits: 0,
    dividends: 0,
    already_imported_buys: 0,
    already_imported_sells: 0,
    already_imported_splits: 0,
    already_imported_dividends: 0,
    default_selected: true,
    skipped_reason: null,
    warnings: [],
    errors: [],
    is_new_instrument: false,
    can_ignore: false,
    will_remove: 0,
    redated: 0,
    filled: 0,
    kept_out_of_period: 0,
    has_proposed_change: true,
    ...overrides,
  };
}

export function ignoredSecurity(
  isin: string,
  overrides: Partial<ImportIgnoredSecurity> = {},
): ImportIgnoredSecurity {
  return {
    isin,
    name: "Example Fund",
    ignored_on: "2026-10-10",
    asset_keys: [isin],
    rows_after_ignored: 0,
    has_ledger_rows: false,
    default_selected: true,
    skipped_reason: null,
    ...overrides,
  };
}

export function importPreview(
  overrides: Partial<ImportPreview> = {},
): ImportPreview {
  return {
    mode: "append",
    covered_period: null,
    accounts: [],
    refresh: null,
    excluded: [],
    metadata: null,
    counts,
    assets: [],
    already_imported_assets: [],
    ignored: [],
    new_instruments: [],
    warnings: [],
    errors: [],
    duplicate_of_batch_id: null,
    replace_candidate_batch_id: null,
    replace_candidate_warning: null,
    conviction_close_positions: [],
    ...overrides,
  };
}

export function refreshPreview(
  refresh: Partial<ImportRefreshPreview> = {},
  preview: Partial<ImportPreview> = {},
): ImportPreview {
  return importPreview({
    mode: "refresh",
    assets: [importAsset("sto:example", { name: "Example AB" })],
    covered_period: { from: "2026-01-01", to: "2026-12-01" },
    accounts: ["Example account"],
    replace_candidate_batch_id: 7,
    refresh: {
      refusal: null,
      redated: [],
      removals: [],
      fills: [],
      removal_count: 0,
      requires_removal_tick: false,
      change_token: null,
      kept_out_of_period: 0,
      kept_untouched_instruments: 0,
      kept_absent_kinds: [],
      ...refresh,
    },
    ...preview,
  });
}

export function importResult(rollbackAvailable: boolean): ImportResult {
  return {
    batch_id: 7,
    rollback_available: rollbackAvailable,
    removed: 0,
    redated: 0,
    filled: 0,
    counts,
    warnings: [],
  };
}
