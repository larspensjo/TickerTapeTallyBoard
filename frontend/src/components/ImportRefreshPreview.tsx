import { useId } from "react";
import type { ImportRefreshPreview as RefreshPreview } from "../api/types";
import { refreshSummary } from "./importPreviewViewModel";

export function ImportRefreshPreview({
  refresh,
  removalConfirmed,
  disabled,
  onToggleRemoval,
}: {
  refresh: RefreshPreview;
  removalConfirmed: boolean;
  disabled: boolean;
  onToggleRemoval: () => void;
}) {
  const sectionId = useId();
  const { redated, removalGroups, removalCount, absentKindNotices, fills } =
    refreshSummary(refresh);

  return (
    <>
      {redated.length > 0 ? (
        <section
          className="import-change-warning"
          aria-labelledby={`${sectionId}-redated`}
        >
          <h3 id={`${sectionId}-redated`}>Re-dated by Avanza</h3>
          <ul className="conviction-close-list">
            {redated.map((row) => (
              <li key={row.key}>
                <strong>{row.name}</strong> ·{" "}
                <span className="number">{row.trade}</span> ·{" "}
                <span className="number">{row.dates}</span>
                {row.updated ? " · Updated by Avanza" : null}
              </li>
            ))}
          </ul>
        </section>
      ) : null}

      {removalGroups.length > 0 ? (
        <section
          className="import-change-warning"
          aria-labelledby={`${sectionId}-removals`}
        >
          <h3 id={`${sectionId}-removals`}>Will be removed</h3>
          <ul className="conviction-close-list">
            {removalGroups.map(([key, group]) => (
              <li key={key}>
                <strong>{group.name}</strong>
                <ul>
                  {group.rows.map((row) => (
                    <li key={row.key}>
                      <span className="number">
                        {row.date} · {row.trade}
                      </span>
                      {row.labels.length > 0
                        ? ` · ${row.labels.join(", ")}`
                        : null}
                    </li>
                  ))}
                </ul>
              </li>
            ))}
          </ul>
          {refresh.requires_removal_tick ? (
            <label className="import-removal-confirmation">
              <input
                type="checkbox"
                className="asset-check"
                checked={removalConfirmed}
                onChange={onToggleRemoval}
                disabled={disabled}
              />
              <span>
                Remove <strong className="number">{removalCount}</strong>{" "}
                {refresh.removal_count === 1 ? "row" : "rows"} Avanza no longer
                lists
              </span>
            </label>
          ) : null}
        </section>
      ) : null}

      {absentKindNotices.map((notice) => (
        <p className="form-hint" key={notice.kind}>
          <strong className="number">{notice.count}</strong>{" "}
          {notice.description}
        </p>
      ))}

      {fills.length > 0 ? (
        <section aria-labelledby={`${sectionId}-settlement`}>
          <h3 id={`${sectionId}-settlement`}>
            Settlement details will be added
          </h3>
          <p className="form-hint">
            Avanza supplied exchange rates for these trades.
          </p>
          <ul className="conviction-close-list">
            {fills.map((row) => (
              <li key={row.key}>
                <strong>{row.name}</strong> ·{" "}
                <span className="number">
                  {row.date} · {row.trade}
                </span>{" "}
                · FX <span className="number">{row.rate}</span>
                {row.value !== null ? (
                  <>
                    {" "}
                    · Value{" "}
                    <span className="number">
                      {row.value} {row.currency}
                    </span>
                  </>
                ) : null}
                {row.brokerage !== null ? (
                  <>
                    {" "}
                    · Brokerage{" "}
                    <span className="number">
                      {row.brokerage} {row.brokerageCurrency}
                    </span>
                  </>
                ) : null}
              </li>
            ))}
          </ul>
        </section>
      ) : null}
    </>
  );
}
