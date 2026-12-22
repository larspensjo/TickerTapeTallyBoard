import { RefreshCw } from "lucide-react";
import {
  type ChangeEvent,
  useEffect,
  useId,
  useReducer,
  useRef,
  useState,
} from "react";
import { useNavigate } from "react-router-dom";
import { ApiError } from "../api/client";
import {
  useCommitImport,
  useIgnoreSecurity,
  usePreviewImport,
  useRefreshPrices,
  useRollbackImport,
  useUnignoreSecurity,
} from "../api/queries";
import type {
  ConvictionClosePosition,
  ImportAssetGroup,
  ImportCounts,
  ImportPreview,
  ImportPreviewMode,
  ImportResult,
  ImportRowNote,
  ImportSource,
} from "../api/types";
import { ImportIgnoredSecurities } from "./ImportIgnoredSecurities";
import { ImportRefreshPreview } from "./ImportRefreshPreview";
import {
  activeConvictionClosePositions,
  allSelectableSelected,
  type ConvictionChoice,
  canChooseAppend,
  canMarkIgnored,
  changeConfirmation,
  commitBlockedReason,
  commitReasonDisplay,
  convictionCommitParams,
  excludeForRequest,
  ignoredLine,
  isAssetSelected,
  previewMatchesSelection,
  previewScope,
  previewWarnings,
  refreshResultSummary,
  selectedFromPreview,
  shouldRepreview,
  showUndo,
} from "./importPreviewViewModel";
import { backfillOutcome } from "./priceRefreshViewModel";
import { RefreshProgressText } from "./RefreshProgress";
import { formatGroupedNumber } from "./valuationDisplay";

export type Phase =
  | "idle"
  | "previewing"
  | "previewReady"
  | "committing"
  | "committed"
  | "error";

interface PendingIgnoreChange {
  requestId: number;
  kind: "ignore" | "unignore";
  key: string;
}

export interface State {
  phase: Phase;
  source: ImportSource;
  fileName: string | null;
  preview: ImportPreview | null;
  result: ImportResult | null;
  confirmingDuplicate: boolean;
  confirmingAppend: boolean;
  mode: ImportPreviewMode;
  previewStatus: "current" | "stale" | "failed";
  removalConfirmed: boolean;
  error: string | null;
  pending: PendingIgnoreChange | null;
  selected: Record<string, boolean>;
  /** Keep/clear choice per closing-convicted asset key. */
  convictionChoices: Record<string, ConvictionChoice>;
}

export type Action =
  | { type: "sourceSelected"; source: ImportSource }
  | { type: "fileSelected"; fileName: string }
  | { type: "previewReady"; preview: ImportPreview; fileName: string }
  | { type: "previewRefreshed"; preview: ImportPreview }
  | { type: "previewRefreshFailed"; message: string }
  | { type: "retryPreview" }
  | { type: "toggleRemovalConfirmation" }
  | { type: "confirmDuplicate" }
  | { type: "cancelDuplicate" }
  | { type: "confirmAppend" }
  | { type: "cancelAppend" }
  | { type: "toggleAsset"; assetKey: string }
  | { type: "setAllAssets"; selected: boolean }
  | { type: "ignoreRequested"; requestId: number; assetKey: string }
  | { type: "unignoreRequested"; requestId: number; isin: string }
  | { type: "ignoreSaved"; requestId: number }
  | { type: "unignoreSaved"; requestId: number }
  | { type: "ignoreFailed"; requestId: number; message: string }
  | { type: "setConvictionChoice"; assetKey: string; choice: ConvictionChoice }
  | { type: "commitStarted" }
  | { type: "committed"; result: ImportResult }
  | { type: "failed"; message: string; code?: string }
  | { type: "reset" };

export const INITIAL_STATE: State = {
  phase: "idle",
  source: "avanza",
  fileName: null,
  preview: null,
  result: null,
  confirmingDuplicate: false,
  confirmingAppend: false,
  mode: "append",
  previewStatus: "current",
  removalConfirmed: false,
  error: null,
  pending: null,
  selected: {},
  convictionChoices: {},
};

function stalePreview(state: State): State {
  return {
    ...state,
    previewStatus: "stale",
    removalConfirmed: false,
    error: null,
  };
}

function changeSelection(state: State, selected: State["selected"]): State {
  return {
    ...(state.source === "avanza" ? stalePreview(state) : state),
    selected,
  };
}

export function importReducer(state: State, action: Action): State {
  switch (action.type) {
    case "sourceSelected":
      if (state.pending) {
        return state;
      }
      return { ...INITIAL_STATE, source: action.source };
    case "fileSelected":
      if (state.pending) {
        return state;
      }
      return {
        ...INITIAL_STATE,
        source: state.source,
        phase: "previewing",
        fileName: action.fileName,
      };
    case "previewReady":
      return {
        ...state,
        phase: "previewReady",
        fileName: action.fileName,
        preview: action.preview,
        mode: action.preview.mode,
        previewStatus: "current",
        result: null,
        confirmingDuplicate: false,
        confirmingAppend: false,
        removalConfirmed: false,
        error: null,
        selected: selectedFromPreview(action.preview, state.source),
        convictionChoices: {},
      };
    case "previewRefreshed": {
      if (!state.preview) {
        return state;
      }
      const closingAssetKeys = new Set(
        action.preview.conviction_close_positions.map(
          (position) => position.asset_key,
        ),
      );
      return {
        ...state,
        phase: "previewReady",
        preview: action.preview,
        previewStatus: "current",
        removalConfirmed: false,
        error: null,
        convictionChoices: Object.fromEntries(
          Object.entries(state.convictionChoices).filter(([assetKey]) =>
            closingAssetKeys.has(assetKey),
          ),
        ),
      };
    }
    case "previewRefreshFailed":
      return state.preview
        ? { ...state, previewStatus: "failed", error: action.message }
        : state;
    case "retryPreview":
      return stalePreview(state);
    case "toggleRemovalConfirmation":
      return { ...state, removalConfirmed: !state.removalConfirmed };
    case "confirmDuplicate":
      return {
        ...state,
        confirmingDuplicate: true,
        confirmingAppend: false,
        error: null,
      };
    case "cancelDuplicate":
      return { ...state, confirmingDuplicate: false, error: null };
    case "confirmAppend":
      return {
        ...stalePreview(state),
        mode: "append",
        confirmingAppend: true,
        confirmingDuplicate: false,
      };
    case "cancelAppend":
      return {
        ...stalePreview(state),
        mode: "refresh",
        confirmingAppend: false,
      };
    case "toggleAsset": {
      if (!state.preview || state.pending) {
        return state;
      }

      const asset = state.preview.assets.find(
        (candidate) => candidate.asset_key === action.assetKey,
      );

      if (!asset || asset.skipped_reason) {
        return state;
      }

      return changeSelection(state, {
        ...state.selected,
        [action.assetKey]: !isAssetSelected(asset, state.selected),
      });
    }
    case "setAllAssets": {
      if (!state.preview || state.pending) {
        return state;
      }

      const selected = { ...state.selected };
      for (const asset of state.preview.assets) {
        if (asset.skipped_reason) {
          continue;
        }
        selected[asset.asset_key] = action.selected;
      }

      return changeSelection(state, selected);
    }
    case "ignoreRequested":
    case "unignoreRequested": {
      if (state.pending) {
        return state;
      }
      const { requestId } = action;
      const pending: PendingIgnoreChange =
        action.type === "ignoreRequested"
          ? { requestId, kind: "ignore", key: action.assetKey }
          : { requestId, kind: "unignore", key: action.isin };
      return { ...state, pending, error: null };
    }
    case "ignoreSaved": {
      if (state.pending?.requestId !== action.requestId) {
        return state;
      }
      const { key } = state.pending;
      const selected = { ...state.selected, [key]: false };
      const isin = key.toUpperCase();
      for (const assetKey of Object.keys(selected)) {
        if (assetKey.toUpperCase() === isin) {
          selected[assetKey] = false;
        }
      }
      return { ...stalePreview(state), pending: null, selected };
    }
    case "unignoreSaved": {
      if (state.pending?.requestId !== action.requestId) {
        return state;
      }
      const isin = state.pending.key;
      const entry = state.preview?.ignored.find(
        (candidate) => candidate.isin === isin,
      );
      const selected = { ...state.selected };
      if (entry) {
        for (const assetKey of entry.asset_keys) {
          selected[assetKey] = entry.default_selected;
        }
      }
      return { ...stalePreview(state), pending: null, selected };
    }
    case "ignoreFailed":
      if (state.pending?.requestId !== action.requestId) {
        return state;
      }
      return { ...state, pending: null, error: action.message };
    case "setConvictionChoice":
      return {
        ...state,
        convictionChoices: {
          ...state.convictionChoices,
          [action.assetKey]: action.choice,
        },
      };
    case "commitStarted":
      return { ...state, phase: "committing", error: null };
    case "committed":
      return {
        ...state,
        phase: "committed",
        preview: null,
        result: action.result,
        confirmingDuplicate: false,
        confirmingAppend: false,
        removalConfirmed: false,
        error: null,
        selected: {},
        convictionChoices: {},
      };
    case "failed": {
      const refreshChangesRefused =
        action.code === "refresh_changes_changed" ||
        action.code === "refresh_changes_unconfirmed";
      return {
        ...(refreshChangesRefused ? stalePreview(state) : state),
        phase: "error",
        error: action.message,
        confirmingDuplicate: false,
      };
    }
    case "reset":
      return INITIAL_STATE;
  }

  return state;
}

function formatError(error: unknown, fallback: string): string {
  if (error instanceof ApiError) {
    return `${error.code}: ${error.message}`;
  }

  if (error instanceof Error) {
    return error.message;
  }

  return fallback;
}

function noteKey(note: ImportRowNote, index: number) {
  return `${note.code}-${note.row ?? "none"}-${index}`;
}

function sourceLabel(source: ImportSource) {
  return source === "avanza" ? "Avanza" : "Sharesight";
}

export function ImportView({
  priceRefreshRunning,
}: {
  priceRefreshRunning: boolean;
}) {
  const navigate = useNavigate();
  const assetNameIdPrefix = useId();
  const reasonId = useId();
  const refusalId = useId();
  const [state, dispatch] = useReducer(importReducer, INITIAL_STATE);
  const [fileBytes, setFileBytes] = useState<ArrayBuffer | null>(null);
  const [showAlreadyImported, setShowAlreadyImported] = useState(false);
  const nextIgnoreRequestId = useRef(0);
  const previewImport = usePreviewImport();
  const commitImport = useCommitImport();
  const rollbackImport = useRollbackImport();
  const ignoreMutation = useIgnoreSecurity();
  const unignoreMutation = useUnignoreSecurity();

  const { mutateAsync: requestPreview, isPending: previewLoading } =
    previewImport;
  const { mode, preview, selected, source } = state;
  const repreview = shouldRepreview(state);
  const blockedReason = commitBlockedReason(state, previewLoading);
  const activeClosePositions = activeConvictionClosePositions(
    preview,
    selected,
  );

  useEffect(() => {
    if (!repreview || !fileBytes || !preview) {
      return;
    }

    let active = true;
    const timeout = window.setTimeout(async () => {
      try {
        const updated = await requestPreview({
          source,
          file: fileBytes.slice(0),
          exclude: excludeForRequest(preview, selected),
          mode,
        });
        if (!active) {
          return;
        }
        if (
          updated.mode !== mode ||
          !previewMatchesSelection(updated, selected)
        ) {
          dispatch({
            type: "previewRefreshFailed",
            message:
              "Avanza returned a preview for a different mode or selection.",
          });
          return;
        }
        dispatch({ type: "previewRefreshed", preview: updated });
      } catch (error) {
        if (active) {
          dispatch({
            type: "previewRefreshFailed",
            message: formatError(error, "Preview failed."),
          });
        }
      }
    }, 250);

    return () => {
      active = false;
      window.clearTimeout(timeout);
    };
  }, [fileBytes, mode, preview, repreview, requestPreview, selected, source]);

  async function onFileChange(event: ChangeEvent<HTMLInputElement>) {
    const file = event.target.files?.[0];
    event.target.value = "";

    if (!file || fileControlsDisabled) {
      return;
    }

    dispatch({ type: "fileSelected", fileName: file.name });

    try {
      const bytes = await file.arrayBuffer();
      setFileBytes(bytes);
      const initialPreview = await requestPreview({
        source,
        file: bytes.slice(0),
      });
      dispatch({
        type: "previewReady",
        preview: initialPreview,
        fileName: file.name,
      });
    } catch (error) {
      dispatch({
        type: "failed",
        message: formatError(error, "Preview failed."),
      });
    }
  }

  function onSourceChange(nextSource: ImportSource) {
    if (!fileControlsDisabled && source !== nextSource) {
      dispatch({ type: "sourceSelected", source: nextSource });
      setFileBytes(null);
    }
  }

  async function onIgnoreSecurity(asset: ImportAssetGroup) {
    if (ignoreControlsDisabled || !canMarkIgnored(asset)) {
      return;
    }
    nextIgnoreRequestId.current += 1;
    const requestId = nextIgnoreRequestId.current;
    const assetKey = asset.asset_key;
    dispatch({ type: "ignoreRequested", requestId, assetKey });
    try {
      await ignoreMutation.mutateAsync({ isin: assetKey, name: asset.name });
      dispatch({ type: "ignoreSaved", requestId });
    } catch (error) {
      dispatch({
        type: "ignoreFailed",
        requestId,
        message: formatError(error, "Could not ignore this security."),
      });
    }
  }

  async function onUnignoreSecurity(isin: string) {
    if (ignoreControlsDisabled) {
      return;
    }
    nextIgnoreRequestId.current += 1;
    const requestId = nextIgnoreRequestId.current;
    dispatch({ type: "unignoreRequested", requestId, isin });
    try {
      await unignoreMutation.mutateAsync(isin);
      dispatch({ type: "unignoreSaved", requestId });
    } catch (error) {
      dispatch({
        type: "ignoreFailed",
        requestId,
        message: formatError(error, "Could not un-ignore this security."),
      });
    }
  }

  async function onCommit(allowDuplicate: boolean) {
    if (
      !fileBytes ||
      !preview ||
      blockedReason ||
      state.phase === "committing"
    ) {
      return;
    }

    dispatch({ type: "commitStarted" });

    const { keep: convictionKeep, toOther: convictionToOther } =
      convictionCommitParams(activeClosePositions, state.convictionChoices);

    try {
      const result = await commitImport.mutateAsync({
        source,
        file: fileBytes.slice(0),
        allowDuplicate,
        preview,
        selected,
        convictionKeep,
        convictionToOther,
        ...(mode === "refresh"
          ? {
              mode: "replace" as const,
              replaceBatchId: preview.replace_candidate_batch_id ?? undefined,
              confirmChanges: changeConfirmation(
                preview,
                state.removalConfirmed,
              ),
            }
          : source === "avanza"
            ? { mode: "append" as const }
            : {}),
      });
      dispatch({ type: "committed", result });
    } catch (error) {
      dispatch({
        type: "failed",
        message: formatError(error, "Commit failed."),
        code: error instanceof ApiError ? error.code : undefined,
      });
    }
  }

  async function onRollback(batchId: number) {
    try {
      await rollbackImport.mutateAsync(batchId);
      dispatch({ type: "reset" });
      setFileBytes(null);
    } catch (error) {
      dispatch({
        type: "failed",
        message: formatError(error, "Undo failed."),
      });
    }
  }

  const isRefreshMode = mode === "refresh";
  const isDuplicate = preview?.duplicate_of_batch_id != null && !isRefreshMode;
  const hasSelectableAssets =
    preview?.assets.some((asset) => !asset.skipped_reason) ?? false;
  const allAssetsSelected =
    preview !== null && allSelectableSelected(preview, selected);
  const isBusy =
    state.phase === "previewing" ||
    state.phase === "committing" ||
    commitImport.isPending ||
    rollbackImport.isPending;
  const scope = preview ? previewScope(preview) : null;
  const warnings = preview ? previewWarnings(preview) : [];
  const previewIsCurrent = !repreview && state.previewStatus === "current";
  const ignoreControlsDisabled =
    isBusy || state.pending !== null || !previewIsCurrent;
  const fileControlsDisabled = isBusy || state.pending !== null || repreview;
  const ignored = source === "avanza" && preview ? ignoredLine(preview) : null;
  const refresh = isRefreshMode && previewIsCurrent ? preview?.refresh : null;
  const refusal = refresh?.refusal?.message;
  const { visibleReason, describedById, title } = commitReasonDisplay(
    blockedReason,
    { previewLoading, repreview, refusal, reasonId, refusalId },
  );
  const resultSummary = refreshResultSummary(state);
  const commitDisabled = blockedReason !== null || isBusy;

  return (
    <>
      <section className="panel">
        <div className="panel-header">
          <div>
            <p className="eyebrow">{sourceLabel(state.source)}</p>
            <h1>Import All Trades CSV</h1>
          </div>

          <fieldset className="segmented-control" aria-label="Import source">
            <legend className="sr-only">Import source</legend>
            <button
              className={state.source === "sharesight" ? "active" : undefined}
              type="button"
              aria-pressed={state.source === "sharesight"}
              disabled={fileControlsDisabled}
              onClick={() => {
                onSourceChange("sharesight");
              }}
            >
              Sharesight
            </button>
            <button
              className={state.source === "avanza" ? "active" : undefined}
              type="button"
              aria-pressed={state.source === "avanza"}
              disabled={fileControlsDisabled}
              onClick={() => {
                onSourceChange("avanza");
              }}
            >
              Avanza
            </button>
          </fieldset>
        </div>

        <div className="transaction-form">
          <div className="form-row">
            <label className="form-field grow">
              <span>CSV file</span>
              <input
                type="file"
                accept=".csv,text/csv"
                onChange={(event) => {
                  void onFileChange(event);
                }}
                disabled={fileControlsDisabled}
              />
            </label>
            <div className="form-field">
              <span>Selected</span>
              <div className="status-chip">
                {state.fileName ?? "No file selected"}
              </div>
            </div>
          </div>

          {state.phase === "previewing" ? (
            <div className="board-state muted">
              <div className="skeleton-bar" />
              <div className="skeleton-bar" />
              <div className="skeleton-bar" />
            </div>
          ) : null}

          {preview && state.phase !== "previewing" ? (
            <>
              <section className="board-state muted import-summary">
                <p className="total-value">
                  {formatGroupedNumber(preview.counts.rows)} trades
                </p>
                <ImportCountsMetrics counts={preview.counts} />
                {preview.metadata ? (
                  <span className="status-chip">{preview.metadata.title}</span>
                ) : null}
                {scope?.coveredPeriod ? (
                  <span className="status-chip">
                    Covers <span className="number">{scope.coveredPeriod}</span>
                  </span>
                ) : null}
                {scope?.accounts ? (
                  <span className="status-chip">Account {scope.accounts}</span>
                ) : null}
                {isRefreshMode ? (
                  <span className="status-chip">
                    Will refresh Avanza batch{" "}
                    {preview.replace_candidate_batch_id}
                  </span>
                ) : null}
                {isDuplicate ? (
                  <span className="status-chip warning">
                    Already imported as batch {preview.duplicate_of_batch_id}
                  </span>
                ) : null}
                {isRefreshMode && preview.replace_candidate_warning ? (
                  <span className="status-chip warning">
                    {preview.replace_candidate_warning}
                  </span>
                ) : null}
              </section>

              {preview.assets.length > 0 ? (
                <>
                  <p className="eyebrow">Assets</p>
                  {isRefreshMode ? (
                    <p className="form-note muted">
                      Unchecked assets are left as they are
                    </p>
                  ) : null}
                  <div className="table-wrap asset-table">
                    <table>
                      <thead>
                        <tr>
                          <th className="checkbox-head" aria-label="Import">
                            <span>Import</span>
                            <input
                              type="checkbox"
                              className="asset-check"
                              checked={allAssetsSelected}
                              disabled={
                                !hasSelectableAssets || ignoreControlsDisabled
                              }
                              aria-label="Select all assets"
                              onChange={() => {
                                dispatch({
                                  type: "setAllAssets",
                                  selected: !allAssetsSelected,
                                });
                              }}
                            />
                          </th>
                          <th>Asset</th>
                          {source === "avanza" ? <th>Portfolio</th> : null}
                          <th>Currency</th>
                          <th>Buys</th>
                          <th>Sells</th>
                          <th>Splits</th>
                          <th>Dividends</th>
                        </tr>
                      </thead>
                      <tbody>
                        {preview.assets.map((asset) => {
                          const checked = isAssetSelected(
                            asset,
                            state.selected,
                          );
                          const locked = asset.skipped_reason != null;
                          const assetNameId = `${assetNameIdPrefix}-${encodeURIComponent(asset.asset_key)}`;

                          return (
                            <tr key={asset.asset_key}>
                              <td className="checkbox-cell">
                                <input
                                  type="checkbox"
                                  className="asset-check"
                                  checked={checked}
                                  disabled={locked || ignoreControlsDisabled}
                                  aria-label={`Include ${asset.name}`}
                                  onChange={() => {
                                    dispatch({
                                      type: "toggleAsset",
                                      assetKey: asset.asset_key,
                                    });
                                  }}
                                />
                              </td>
                              <td>
                                <div className="asset-name-cell">
                                  <strong id={assetNameId}>{asset.name}</strong>
                                  <div className="asset-meta-line">
                                    <span>{asset.asset_key}</span>
                                    <div className="asset-badges">
                                      {asset.is_new_instrument ? (
                                        <span className="asset-badge">
                                          New instrument
                                        </span>
                                      ) : null}
                                      {asset.skipped_reason ? (
                                        <span className="asset-badge warning">
                                          {asset.skipped_reason}
                                        </span>
                                      ) : null}
                                      {asset.errors.length > 0 ? (
                                        <span className="asset-badge warning">
                                          {formatGroupedNumber(
                                            asset.errors.length,
                                          )}{" "}
                                          error
                                          {asset.errors.length === 1 ? "" : "s"}
                                        </span>
                                      ) : null}
                                    </div>
                                  </div>
                                </div>
                              </td>
                              {source === "avanza" ? (
                                <td>
                                  {canMarkIgnored(asset) ? (
                                    <button
                                      type="button"
                                      className="button secondary compact"
                                      aria-describedby={assetNameId}
                                      title="Leave this security unticked in every Avanza import. Only imports are affected; nothing in the ledger changes."
                                      disabled={ignoreControlsDisabled}
                                      onClick={() =>
                                        void onIgnoreSecurity(asset)
                                      }
                                    >
                                      Not part of this portfolio
                                    </button>
                                  ) : null}
                                </td>
                              ) : null}
                              <td>{asset.currency}</td>
                              <td className="number">
                                {formatGroupedNumber(asset.buys)}
                              </td>
                              <td className="number">
                                {formatGroupedNumber(asset.sells)}
                              </td>
                              <td className="number">
                                {formatGroupedNumber(asset.splits)}
                              </td>
                              <td className="number">
                                {formatGroupedNumber(asset.dividends)}
                              </td>
                            </tr>
                          );
                        })}
                      </tbody>
                    </table>
                  </div>
                </>
              ) : null}

              {ignored && ignored.count > 0 ? (
                <ImportIgnoredSecurities
                  line={ignored}
                  disabled={ignoreControlsDisabled}
                  onUnignore={(isin) => void onUnignoreSecurity(isin)}
                />
              ) : null}

              {preview.already_imported_assets.length > 0 ? (
                <>
                  <button
                    type="button"
                    className="button secondary"
                    onClick={() => setShowAlreadyImported((v) => !v)}
                  >
                    {showAlreadyImported ? "Hide" : "Show"} already imported (
                    {preview.already_imported_assets.length} asset
                    {preview.already_imported_assets.length === 1 ? "" : "s"})
                  </button>
                  {showAlreadyImported ? (
                    <div className="table-wrap asset-table">
                      <table>
                        <thead>
                          <tr>
                            <th className="checkbox-head">
                              <span className="sr-only">Select</span>
                            </th>
                            <th>Asset</th>
                            <th>Currency</th>
                            <th>Buys</th>
                            <th>Sells</th>
                            <th>Splits</th>
                            <th>Dividends</th>
                          </tr>
                        </thead>
                        <tbody>
                          {preview.already_imported_assets.map((asset) => (
                            <tr key={asset.asset_key}>
                              <td className="checkbox-cell">
                                <input
                                  type="checkbox"
                                  className="asset-check"
                                  checked={false}
                                  disabled
                                  aria-label={`Include ${asset.name}`}
                                  onChange={() => undefined}
                                />
                              </td>
                              <td>
                                <div className="asset-name-cell">
                                  <strong>{asset.name}</strong>
                                  <div className="asset-meta-line">
                                    <span>{asset.asset_key}</span>
                                  </div>
                                </div>
                              </td>
                              <td>{asset.currency}</td>
                              <td className="number">
                                {formatGroupedNumber(
                                  asset.already_imported_buys,
                                )}
                              </td>
                              <td className="number">
                                {formatGroupedNumber(
                                  asset.already_imported_sells,
                                )}
                              </td>
                              <td className="number">
                                {formatGroupedNumber(
                                  asset.already_imported_splits,
                                )}
                              </td>
                              <td className="number">
                                {formatGroupedNumber(
                                  asset.already_imported_dividends,
                                )}
                              </td>
                            </tr>
                          ))}
                        </tbody>
                      </table>
                    </div>
                  ) : null}
                </>
              ) : null}

              {preview.errors.length > 0 ? (
                <ImportNoteSection title="Errors" notes={preview.errors} />
              ) : null}

              {warnings.length > 0 ? (
                <ImportNoteSection title="Warnings" notes={warnings} />
              ) : null}

              {preview.new_instruments.length > 0 ? (
                <>
                  <p className="eyebrow">New instruments</p>
                  <div className="table-wrap">
                    <table>
                      <thead>
                        <tr>
                          <th>Exchange</th>
                          <th>Symbol</th>
                          <th>ISIN</th>
                          <th>Name</th>
                          <th>Currency</th>
                        </tr>
                      </thead>
                      <tbody>
                        {preview.new_instruments.map((instrument) => (
                          <tr
                            key={`${instrument.exchange}-${instrument.symbol}`}
                          >
                            <td>{instrument.exchange}</td>
                            <td>{instrument.symbol}</td>
                            <td>{instrument.isin ?? "-"}</td>
                            <td>{instrument.name}</td>
                            <td>{instrument.currency}</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                </>
              ) : null}

              {repreview ? <p role="status">Updating preview…</p> : null}
              {refusal ? (
                <p className="import-change-warning" id={refusalId}>
                  {refusal}
                </p>
              ) : null}
              {refresh && !refusal ? (
                <ImportRefreshPreview
                  refresh={refresh}
                  removalConfirmed={state.removalConfirmed}
                  disabled={ignoreControlsDisabled}
                  onToggleRemoval={() =>
                    dispatch({ type: "toggleRemovalConfirmation" })
                  }
                />
              ) : null}

              {state.error ? <p className="form-error">{state.error}</p> : null}

              {isDuplicate && state.confirmingDuplicate ? (
                <p className="form-error">
                  This file was already imported as batch{" "}
                  {preview.duplicate_of_batch_id}. Importing again will create a
                  second batch. Click "Import anyway" to confirm.
                </p>
              ) : null}

              {state.confirmingAppend ? (
                <p className="form-hint">
                  This will create a separate Avanza batch.
                </p>
              ) : null}

              {previewIsCurrent && activeClosePositions.length > 0 ? (
                <ConvictionCloseSection
                  positions={activeClosePositions}
                  choices={state.convictionChoices}
                  disabled={ignoreControlsDisabled}
                  onChoose={(assetKey, choice) =>
                    dispatch({ type: "setConvictionChoice", assetKey, choice })
                  }
                />
              ) : null}

              <div className="form-actions import-actions">
                {visibleReason !== null ? (
                  <p className="form-hint" id={reasonId}>
                    {visibleReason}
                  </p>
                ) : null}
                <button
                  type="button"
                  className="button secondary"
                  onClick={() => {
                    dispatch({ type: "reset" });
                    setFileBytes(null);
                  }}
                  disabled={isBusy || state.pending !== null}
                >
                  Cancel
                </button>
                {state.previewStatus === "failed" ? (
                  <button
                    type="button"
                    className="button secondary"
                    disabled={isBusy}
                    onClick={() => dispatch({ type: "retryPreview" })}
                  >
                    Retry preview
                  </button>
                ) : null}
                {state.confirmingAppend ? (
                  <>
                    <button
                      type="button"
                      className="button secondary"
                      disabled={isBusy || state.pending !== null}
                      onClick={() => dispatch({ type: "cancelAppend" })}
                    >
                      Back
                    </button>
                    <button
                      type="button"
                      className="button outline danger"
                      disabled={commitDisabled}
                      title={title}
                      aria-describedby={describedById}
                      onClick={() => void onCommit(isDuplicate)}
                    >
                      Confirm append
                    </button>
                  </>
                ) : isRefreshMode ? (
                  <>
                    {canChooseAppend(state) ? (
                      <button
                        type="button"
                        className="button secondary"
                        disabled={isBusy || state.pending !== null}
                        onClick={() => dispatch({ type: "confirmAppend" })}
                      >
                        Append as new batch…
                      </button>
                    ) : null}
                    <button
                      type="button"
                      className="button primary"
                      disabled={commitDisabled}
                      title={title}
                      aria-describedby={describedById}
                      onClick={() => void onCommit(false)}
                    >
                      Update Avanza import
                    </button>
                  </>
                ) : isDuplicate && !state.confirmingDuplicate ? (
                  <button
                    type="button"
                    className="button outline danger"
                    disabled={commitDisabled}
                    title={title}
                    aria-describedby={describedById}
                    onClick={() => dispatch({ type: "confirmDuplicate" })}
                  >
                    Import anyway...
                  </button>
                ) : (
                  <button
                    type="button"
                    className="button primary"
                    disabled={commitDisabled}
                    title={title}
                    aria-describedby={describedById}
                    onClick={() => void onCommit(isDuplicate)}
                  >
                    {isDuplicate ? "Import anyway" : "Commit import"}
                  </button>
                )}
              </div>
            </>
          ) : null}

          {state.phase === "error" && !preview ? (
            <>
              <p className="form-error">{state.error}</p>
              <div className="form-actions">
                <button
                  type="button"
                  className="button secondary"
                  onClick={() => {
                    dispatch({ type: "reset" });
                    setFileBytes(null);
                  }}
                >
                  Choose another CSV
                </button>
              </div>
            </>
          ) : null}

          {state.phase === "committed" && state.result ? (
            <>
              <div className="board-state">
                <p className="total-value">
                  Imported batch {formatGroupedNumber(state.result.batch_id)}
                </p>
                <ImportCountsMetrics counts={state.result.counts} showRows />
                {resultSummary ? (
                  <p className="form-hint">{resultSummary}</p>
                ) : null}
                <div className="form-actions">
                  <button
                    type="button"
                    className="button primary"
                    onClick={() => navigate("/transactions")}
                    disabled={rollbackImport.isPending}
                  >
                    View transactions
                  </button>
                  <button
                    type="button"
                    className="button secondary"
                    onClick={() => {
                      dispatch({ type: "reset" });
                      setFileBytes(null);
                    }}
                    disabled={rollbackImport.isPending}
                  >
                    Import another file
                  </button>
                  {showUndo(state.result) ? (
                    <button
                      type="button"
                      className="button outline danger"
                      onClick={() => {
                        void onRollback(state.result?.batch_id ?? 0);
                      }}
                      disabled={rollbackImport.isPending}
                    >
                      Undo this import
                    </button>
                  ) : null}
                </div>
              </div>
              {state.result.warnings.length > 0 ? (
                <ImportNoteSection
                  title="Warnings"
                  notes={state.result.warnings}
                />
              ) : null}
            </>
          ) : null}
        </div>
      </section>

      <BackfillPanel priceRefreshRunning={priceRefreshRunning} />
    </>
  );
}

function BackfillPanel({
  priceRefreshRunning,
}: {
  priceRefreshRunning: boolean;
}) {
  const refreshPrices = useRefreshPrices();
  const isBackfilling = refreshPrices.isPending;
  const outcome = refreshPrices.data
    ? backfillOutcome(refreshPrices.data)
    : null;

  return (
    <section className="panel">
      <div className="panel-header">
        <div>
          <p className="eyebrow">Maintenance</p>
          <h2>Price history</h2>
        </div>
      </div>
      <div className="transaction-form">
        <p className="muted">
          Fetches daily prices and FX from your earliest transaction up to
          today. Normally only needed once, after setting up your portfolio.
        </p>
        <div className="form-actions">
          <RefreshProgressText />
          <button
            type="button"
            className="button secondary"
            disabled={priceRefreshRunning || isBackfilling}
            onClick={() => {
              refreshPrices.mutate({ mode: "backfill" });
            }}
          >
            <RefreshCw
              aria-hidden="true"
              className={isBackfilling ? "spin" : undefined}
              size={16}
            />
            <span>Backfill full price history</span>
          </button>
        </div>
        {refreshPrices.isError ? (
          <p className="form-error">
            {refreshPrices.error instanceof ApiError
              ? refreshPrices.error.message
              : "Backfill failed. Please try again."}
          </p>
        ) : null}
        {priceRefreshRunning && !isBackfilling ? (
          <p className="muted">
            A price refresh is running. Backfill is available when it finishes.
          </p>
        ) : null}
        {outcome ? (
          <p
            className={
              outcome.tone === "warning" ? "backfill-warning" : "muted"
            }
          >
            {outcome.message}
          </p>
        ) : null}
      </div>
    </section>
  );
}

function ConvictionCloseSection({
  positions,
  choices,
  disabled,
  onChoose,
}: {
  positions: ConvictionClosePosition[];
  choices: Record<string, ConvictionChoice>;
  disabled: boolean;
  onChoose: (assetKey: string, choice: ConvictionChoice) => void;
}) {
  return (
    <section className="conviction-close" aria-label="Conviction decisions">
      <h3>Closing positions with a conviction</h3>
      <p className="asset-subtle">
        This import closes {positions.length} position
        {positions.length === 1 ? "" : "s"} that still carry a conviction.
        Choose whether to keep each conviction for future planning or clear it
        to Other.
      </p>
      <ul className="conviction-close-list">
        {positions.map((position) => (
          <li className="conviction-close-item" key={position.asset_key}>
            <div className="conviction-close-label">
              <strong>{position.symbol}</strong>
              <span className="status-chip">{position.conviction}</span>
            </div>
            <div className="conviction-close-choices">
              <label>
                <input
                  type="radio"
                  name={`conviction-${position.asset_key}`}
                  checked={choices[position.asset_key] === "keep"}
                  disabled={disabled}
                  onChange={() => onChoose(position.asset_key, "keep")}
                />
                Keep conviction
              </label>
              <label>
                <input
                  type="radio"
                  name={`conviction-${position.asset_key}`}
                  checked={choices[position.asset_key] === "other"}
                  disabled={disabled}
                  onChange={() => onChoose(position.asset_key, "other")}
                />
                Change to Other
              </label>
            </div>
          </li>
        ))}
      </ul>
    </section>
  );
}

function ImportCountsMetrics({
  counts,
  showRows = false,
}: {
  counts: ImportCounts;
  showRows?: boolean;
}) {
  return (
    <div className="summary-metrics">
      {showRows ? (
        <span>
          Rows{" "}
          <strong className="number">{formatGroupedNumber(counts.rows)}</strong>
        </span>
      ) : null}
      <span>
        Buys{" "}
        <strong className="number">{formatGroupedNumber(counts.buys)}</strong>
      </span>
      <span>
        Sells{" "}
        <strong className="number">{formatGroupedNumber(counts.sells)}</strong>
      </span>
      <span>
        Splits{" "}
        <strong className="number">{formatGroupedNumber(counts.splits)}</strong>
      </span>
      <span>
        Dividends{" "}
        <strong className="number">
          {formatGroupedNumber(counts.dividends)}
        </strong>
      </span>
      <span>
        New instruments{" "}
        <strong className="number">
          {formatGroupedNumber(counts.new_instruments)}
        </strong>
      </span>
      <span>
        Skipped{" "}
        <strong className="number">
          {formatGroupedNumber(counts.skipped)}
        </strong>
      </span>
      <span>
        Warnings{" "}
        <strong className="number">
          {formatGroupedNumber(counts.warnings)}
        </strong>
      </span>
      <span>
        Errors{" "}
        <strong className="number">{formatGroupedNumber(counts.errors)}</strong>
      </span>
    </div>
  );
}

function ImportNoteSection({
  title,
  notes,
}: {
  title: string;
  notes: ImportRowNote[];
}) {
  return (
    <>
      <p className="eyebrow">{title}</p>
      <div className="table-wrap">
        <table>
          <thead>
            <tr>
              <th>Row</th>
              <th>Code</th>
              <th>Message</th>
            </tr>
          </thead>
          <tbody>
            {notes.map((note, index) => (
              <tr key={noteKey(note, index)}>
                <td>
                  {note.row == null ? "-" : formatGroupedNumber(note.row)}
                </td>
                <td>{note.code}</td>
                <td>{note.message}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </>
  );
}
