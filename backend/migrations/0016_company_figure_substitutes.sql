-- Which request set the last answered company-figures attempt used. An older
-- set makes the instrument due once after an upgrade adds series.
ALTER TABLE instrument_fundamentals_sources ADD COLUMN answered_request_set INTEGER NOT NULL DEFAULT 0;

-- Rebuildable bookkeeping: one request per currency, quarter end and local day.
CREATE TABLE quarter_rate_attempts (
    currency TEXT NOT NULL,
    quarter_end TEXT NOT NULL,
    attempted_on TEXT NOT NULL,
    PRIMARY KEY (currency, quarter_end, attempted_on)
);
