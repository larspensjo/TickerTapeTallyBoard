import { useIsMutating } from "@tanstack/react-query";
import { selectRefreshing, selectRefreshProgress } from "../api/dataVersion";
import { PRICE_REFRESH_MUTATION_KEY, useDataVersion } from "../api/queries";
import { refreshProgressLine } from "./priceRefreshViewModel";

export function useRefreshProgressLine() {
  const { data: progress } = useDataVersion(selectRefreshProgress);
  const { data: serverRefreshing } = useDataVersion(selectRefreshing);
  const requestCount = useIsMutating({
    mutationKey: PRICE_REFRESH_MUTATION_KEY,
  });
  return refreshProgressLine({
    serverRefreshing: serverRefreshing === true,
    requestInFlight: requestCount > 0,
    progress,
  });
}
