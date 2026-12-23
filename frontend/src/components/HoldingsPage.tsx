import { Plus } from "lucide-react";
import { useEffect, useMemo, useReducer, useRef, useState } from "react";
import { useHoldings, useUpdateInstrumentConvictions } from "../api/queries";
import {
  AddInstrumentDialog,
  type AddInstrumentSubmission,
  createInitialAddInstrumentState,
  revealAddInstrumentIntent,
} from "./AddInstrumentDialog";
import { AsyncBoundary } from "./AsyncBoundary";
import { HoldingsTable } from "./HoldingsTable";
import {
  convictionEditsReducer,
  initialConvictionEditState,
  keptConvictionEditsNote,
  pendingConvictionChanges,
  withSavedConvictions,
} from "./holdingsConviction";
import { LedgerEntryInvitation } from "./LedgerEntryInvitation";
import { useAppMode } from "./useAppMode";

export interface HoldingsPageState {
  includeWatchlist: boolean;
}

export type HoldingsPageAction = {
  type: "includeWatchlistChanged";
  includeWatchlist: boolean;
};

export const initialHoldingsPageState: HoldingsPageState = {
  includeWatchlist: false,
};

export function holdingsPageReducer(
  state: HoldingsPageState,
  action: HoldingsPageAction,
): HoldingsPageState {
  switch (action.type) {
    case "includeWatchlistChanged":
      if (state.includeWatchlist === action.includeWatchlist) {
        return state;
      }
      return { ...state, includeWatchlist: action.includeWatchlist };
  }

  return state;
}

export function HoldingsPage() {
  const [filter, setFilter] = useState("");
  const [addInstrumentOpen, setAddInstrumentOpen] = useState(false);
  const [addInstrumentNotice, setAddInstrumentNotice] = useState<string | null>(
    null,
  );
  const [highlightRequest, setHighlightRequest] = useState<{
    instrumentId: number;
    token: number;
  } | null>(null);
  const nextHighlightToken = useRef(0);
  const [state, dispatch] = useReducer(
    holdingsPageReducer,
    initialHoldingsPageState,
  );
  const holdingsQuery = useHoldings(state.includeWatchlist);
  const { canMutate } = useAppMode();
  const applyConvictions = useUpdateInstrumentConvictions();
  // The edits live here, not in the table, because a failed refresh or an
  // empty list takes the table off the page.
  const [editState, dispatchEdits] = useReducer(
    convictionEditsReducer,
    initialConvictionEditState,
  );
  const received = holdingsQuery.data;
  const holdings = useMemo(
    () => withSavedConvictions(received?.holdings ?? [], editState.justSaved),
    [received, editState.justSaved],
  );
  const pendingChanges = pendingConvictionChanges(editState.edits, holdings);
  const nothingPending = pendingChanges.length === 0;
  const {
    isError: saveFailed,
    isPending: isSaving,
    reset: forgetSave,
  } = applyConvictions;
  const hiddenWatchlistPoolCount =
    holdingsQuery.data?.hidden_watchlist_pool_count ?? 0;

  useEffect(() => {
    if (!addInstrumentNotice) {
      return;
    }

    const timer = setTimeout(() => setAddInstrumentNotice(null), 6000);
    return () => clearTimeout(timer);
  }, [addInstrumentNotice]);

  useEffect(() => {
    if (received) {
      dispatchEdits({
        type: "holdingsReceived",
        revision: received.data_revision,
        holdings: received.holdings,
      });
    }
  }, [received]);

  // A save error belongs to the edits that failed; it goes when they do.
  useEffect(() => {
    if (saveFailed && nothingPending) {
      forgetSave();
    }
  }, [saveFailed, nothingPending, forgetSave]);

  const saveConvictions = async () => {
    try {
      await applyConvictions.mutateAsync(pendingChanges);
    } catch {
      // The edits stay staged for a retry, and the error shows beside them.
      return;
    }
    dispatchEdits({
      type: "saved",
      changes: pendingChanges,
      shownRevision: received?.data_revision ?? null,
    });
  };

  const handleInstrumentCreated = (result: AddInstrumentSubmission) => {
    const revealIntent = revealAddInstrumentIntent({
      ...createInitialAddInstrumentState(),
      result,
    });

    if (revealIntent) {
      dispatch({
        type: "includeWatchlistChanged",
        includeWatchlist: revealIntent.includeWatchlist,
      });
      nextHighlightToken.current += 1;
      setHighlightRequest({
        instrumentId: revealIntent.instrumentId,
        token: nextHighlightToken.current,
      });
    }
    setAddInstrumentNotice(
      result.messages.length > 0 ? result.messages.join(" ") : null,
    );
    setAddInstrumentOpen(false);
  };

  return (
    <section className="board-grid single">
      <article className="panel ledger-panel">
        <div className="panel-header">
          <div>
            <p className="eyebrow">Portfolio</p>
            <h1>Holdings</h1>
          </div>
          {canMutate ? (
            <button
              type="button"
              className="button secondary"
              onClick={() => setAddInstrumentOpen(true)}
            >
              <Plus aria-hidden="true" size={16} />
              <span>Add instrument</span>
            </button>
          ) : null}
        </div>
        {addInstrumentNotice ? (
          <div className="holdings-banner" role="status">
            <span className="status-chip compact">Instrument added</span>
            <p>{addInstrumentNotice}</p>
          </div>
        ) : null}
        <AsyncBoundary
          isPending={holdingsQuery.isPending}
          isError={holdingsQuery.isError}
          isEmpty={
            holdings.length === 0 &&
            hiddenWatchlistPoolCount === 0 &&
            nothingPending
          }
          errorMessage={[
            "Could not load data.",
            keptConvictionEditsNote(pendingChanges.length),
          ]
            .filter(Boolean)
            .join(" ")}
          onRetry={() => void holdingsQuery.refetch()}
          emptyMessage={
            <p className="ledger-empty-state">
              No holdings yet.{" "}
              <LedgerEntryInvitation
                variant="elsewhere"
                canMutate={canMutate}
              />
            </p>
          }
        >
          <HoldingsTable
            holdings={holdings}
            filter={filter}
            onFilterChange={setFilter}
            includeWatchlist={state.includeWatchlist}
            onIncludeWatchlistChange={(includeWatchlist) =>
              dispatch({ type: "includeWatchlistChanged", includeWatchlist })
            }
            hiddenWatchlistPoolCount={hiddenWatchlistPoolCount}
            highlightRequest={highlightRequest}
            convictionEditing={
              canMutate
                ? {
                    edits: editState.edits,
                    pendingChanges,
                    dispatch: dispatchEdits,
                    onSave: () => void saveConvictions(),
                    isSaving,
                    error: applyConvictions.error
                      ? `Could not save conviction changes: ${applyConvictions.error.message}`
                      : null,
                  }
                : null
            }
          />
        </AsyncBoundary>
        {addInstrumentOpen && canMutate ? (
          <AddInstrumentDialog
            onClose={() => setAddInstrumentOpen(false)}
            onCreated={handleInstrumentCreated}
          />
        ) : null}
      </article>
    </section>
  );
}
