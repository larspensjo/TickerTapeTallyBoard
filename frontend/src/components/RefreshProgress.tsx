import { RefreshCw } from "lucide-react";
import { useRefreshProgressLine } from "./useRefreshProgressLine";

/** The Prices tile's content while a refresh runs. It subscribes to progress
 * itself, so a new count does not re-render the rest of the summary. */
export function RefreshProgressTile() {
  const line = useRefreshProgressLine();
  const text = line?.text ?? "Refreshing…";

  return (
    <>
      <span className="metric-tile-header">
        <span className="metric-tile-label">Prices</span>
        {line?.stepText ? (
          <span className="refresh-progress-step" aria-hidden="true">
            {line.stepText}
          </span>
        ) : null}
      </span>
      <span className="metric-tile-value freshness-value">
        <span
          className="status-chip warning refresh-progress-chip"
          role="progressbar"
          aria-label="Refresh progress"
          aria-valuetext={text}
          title={text}
        >
          <RefreshCw aria-hidden="true" className="spin" size={12} />
          <span className="refresh-progress-work" aria-hidden="true">
            {line?.workText ?? text}
          </span>
        </span>
      </span>
    </>
  );
}

/** One line of progress, for pages without the Prices tile. */
export function RefreshProgressText() {
  const line = useRefreshProgressLine();
  if (!line) return null;

  return (
    <span
      className="refresh-progress-text"
      role="progressbar"
      aria-label="Refresh progress"
      aria-valuetext={line.text}
    >
      <span aria-hidden="true">{line.text}</span>
    </span>
  );
}
