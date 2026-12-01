import type { CSSProperties } from "react";
import { CompanyFigureValue } from "./CompanyFigureValue";
import type { quarterChartView } from "./companyFiguresPanelViewModel";

export function QuarterBarChart({
  title,
  chart,
}: {
  title: string;
  chart: ReturnType<typeof quarterChartView>;
}) {
  return (
    <section className="quarter-chart" aria-label={title}>
      <h3>{title} per quarter (report currency)</h3>
      <div
        className="quarter-chart-grid"
        style={{ "--quarters": chart.slotCount } as CSSProperties}
      >
        {chart.bars.map((bar) => (
          <div className="quarter-slot" key={bar.periodEnd}>
            <div
              className="quarter-plot"
              role="img"
              aria-label={bar.label}
              title={[bar.label, bar.title].filter(Boolean).join("; ")}
            >
              <span
                className="quarter-axis"
                style={{ bottom: `${chart.axis}%` }}
              />
              <span
                className={`quarter-bar${bar.missing ? " missing" : ""}${bar.negative ? " negative" : ""}`}
                style={{ height: `${bar.height}%`, bottom: `${bar.bottom}%` }}
              />
            </div>
            <span className="quarter-value number" title={bar.text}>
              {bar.text}
            </span>
            <span className="quarter-date number" title={bar.periodEnd}>
              {bar.dateText}
            </span>
            <figure className="quarter-ratio" aria-label={bar.ratioLabel}>
              <CompanyFigureValue
                value={bar.ratio}
                label={chart.quarterRatioLabel}
                compactText={bar.ratio.compactText}
              />
            </figure>
          </div>
        ))}
        {chart.now ? (
          <div className="quarter-slot quarter-now">
            <figure className="quarter-ratio" aria-label={chart.now.label}>
              <figcaption className="quarter-now-label" aria-hidden="true">
                {chart.now.label}
              </figcaption>
              <CompanyFigureValue
                value={chart.now.ratio}
                label={chart.now.ratioLabel}
                compactText={chart.now.ratio.compactText}
              />
            </figure>
          </div>
        ) : null}
      </div>
      <p className="quarter-ratio-label">{chart.ratioLabel}</p>
    </section>
  );
}
