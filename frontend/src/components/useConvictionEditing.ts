import { type Dispatch, useEffect, useReducer } from "react";
import { revisionLedger } from "../api/dataVersion";
import { useHoldings, useUpdateInstrumentConvictions } from "../api/queries";
import {
  type ConvictionEditAction,
  type ConvictionEditState,
  convictionEditsReducer,
  convictionEditsToChanges,
  initialConvictionEditState,
} from "./holdingsConviction";

export interface ConvictionEditingSession {
  state: ConvictionEditState;
  dispatch: Dispatch<ConvictionEditAction>;
  save: () => Promise<void>;
  isSaving: boolean;
  error: string | null;
}

/**
 * Unsaved conviction changes and their save. The app shell owns this, so the
 * changes and a running save outlive a visit to another page.
 */
export function useConvictionEditing(): ConvictionEditingSession {
  const [state, dispatch] = useReducer(
    convictionEditsReducer,
    initialConvictionEditState,
  );
  const {
    mutateAsync,
    isPending: isSaving,
    isError: saveFailed,
    error,
    reset: forgetSave,
  } = useUpdateInstrumentConvictions();
  const changes = convictionEditsToChanges(state.edits);
  const nothingPending = changes.length === 0;

  // With the watchlist included the list holds every instrument, so it can
  // tell a changed or deleted one from one that is merely not shown.
  const { data: everything, isPlaceholderData } = useHoldings(true, {
    enabled: !nothingPending,
    // Nothing on screen shows that this list failed, so it recovers by itself.
    refetchInterval: (query) =>
      query.state.status === "error" ? 15_000 : false,
  });

  // `state.edits` is a trigger too: a change can be made on a page that still
  // shows older data than the full list.
  // biome-ignore lint/correctness/useExhaustiveDependencies: see above
  useEffect(() => {
    if (everything && !isPlaceholderData) {
      dispatch({
        type: "allHoldingsReceived",
        revision: everything.data_revision,
        holdings: everything.holdings,
      });
    }
  }, [everything, isPlaceholderData, state.edits]);

  // A save error belongs to the edits that failed; it goes when they do.
  useEffect(() => {
    if (saveFailed && nothingPending) {
      forgetSave();
    }
  }, [saveFailed, nothingPending, forgetSave]);

  const save = async () => {
    const [anyEdit] = Object.values(state.edits);
    if (!anyEdit) {
      return;
    }
    let revision: string | null;
    try {
      revision = await mutateAsync({
        changes,
        ledger_id: revisionLedger(anyEdit.revision),
      });
    } catch {
      // The edits stay staged for a retry, and the error shows beside them.
      return;
    }
    dispatch({ type: "saved", changes, revision });
  };

  return { state, dispatch, save, isSaving, error: error?.message ?? null };
}
