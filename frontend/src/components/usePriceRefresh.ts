import { useIsMutating } from "@tanstack/react-query";
import { useReducer } from "react";
import { selectRefreshing } from "../api/dataVersion";
import {
  PRICE_REFRESH_MUTATION_KEY,
  useDataVersion,
  useRefreshPrices,
} from "../api/queries";
import {
  initialPriceRefreshFeedback,
  priceRefreshFeedbackReducer,
} from "./priceRefreshFeedback";
import {
  type PriceRefreshStatus,
  priceRefreshStatus,
} from "./priceRefreshViewModel";

export interface PriceRefreshController {
  status: PriceRefreshStatus;
  refresh: () => void;
}

export function usePriceRefresh(): PriceRefreshController {
  const [feedback, dispatch] = useReducer(
    priceRefreshFeedbackReducer,
    initialPriceRefreshFeedback,
  );
  const requestCount = useIsMutating({
    mutationKey: PRICE_REFRESH_MUTATION_KEY,
  });
  const requestInFlight = requestCount > 0;
  const heartbeat = useDataVersion(selectRefreshing, { requestInFlight });
  const refreshPrices = useRefreshPrices();
  const status = priceRefreshStatus({
    serverRefreshing: heartbeat.data === true,
    requestInFlight,
    feedback,
  });

  function refresh() {
    if (status.running) return;

    refreshPrices.mutate(
      { mode: "latest" },
      {
        onSuccess: (result) => dispatch({ type: "requestSucceeded", result }),
        onError: (error) =>
          dispatch({ type: "requestFailed", message: error.message }),
      },
    );
  }

  return { status, refresh };
}
