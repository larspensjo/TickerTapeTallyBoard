# Plan: P/E and P/S without Yahoo's withdrawn figures

P/E and P/S show "—" for every company. Yahoo still answers the app's request with HTTP 200,
but the series for total revenue, diluted EPS, diluted average shares and market value are
now empty. P/E and P/S need a market value at most 30 days old to verify that one listing
unit is one reported share, so both ratios went blank as the stored one aged out.

This plan restores both ratios from what Yahoo still sends, without weakening the rule that
an unverifiable ratio is not shown. It is ephemeral. Durable documents and code name the
behaviour, never this plan or its phases. Commit headlines follow
`Plan.FiguresWithoutMarketValue Phase N: <what changed>`.

## Goal and done

After one refresh on the first day the new version runs:

- An ordinary company with one listing unit per reported share, positive equity and a
  report currency the ECB publishes shows P/E (if profitable) and P/S again, marked "~",
  with the reason on hover.
- A listing that stands for a different number of shares (TSMC-style) still shows "—" with
  the ratio on hover. A company the app cannot verify shows "—" with a reason.
- Profit margin, sales growth, the company card and the Opportunities checks keep working
  on quarters reported after the withdrawal.
- When Yahoo leaves out figures the app needs, the refresh log, the company-figures outcome
  and the stock page say so.
- If Yahoo's old series return, they take over again without a code change.

## Evidence

Measured 2026-12-25 with the app's own request form and user agent, public symbols only.

| Question | Result |
|---|---|
| Which series are empty? | Total revenue, basic and diluted EPS, basic and diluted average shares, market value, enterprise value. Same on every symbol tried: 13 with a wide request, KO and JNJ with the app's exact request. Average shares were asked for only on KO, PEP, JNJ and SAP. |
| Which remain, with five quarters? | Operating revenue, net income (all three measures), ordinary shares, common equity, and Yahoo's own quarter-end P/E, P/S and P/B. |
| Is operating revenue total revenue? | Compared with cost of revenue + gross profit, per quarter: equal for 18 of 20 companies, SAP 0.01% and META at most 1.7% apart. A bank (JPM) has no comparison. |
| Ordinary shares against diluted | Implied by Yahoo's P/E for 16 companies: diluted is −0.1% to +8.5% of ordinary, median about 1%. The largest are PLTR 8.5% and NOKIA 5.4%. |
| Can the share unit be verified? | Yes, see below. |

**The unit check.** Yahoo's P/B at a quarter end is the price that day over the equity known
that day, which is the *previous* quarter's. So:

`units = P/B(q) × common equity(q−1) ÷ (close at q × ordinary shares(q) × FX)`

| Listings | Units found |
|---|---|
| 20 one-to-one listings, 76 quarters | 0.970–1.025 for 75; Salesforce 1.134 in one |
| TSMC (1:5) | 0.194–0.201 |
| ASE (1:2), Shell (1:2) | 0.481–0.501, 0.488–0.511 |
| Alibaba (1:8) | 0.122–0.130 |
| Toyota (1:10) | 0.095–0.108 |
| Berkshire B (reported in A shares) | 1,435–1,514 |

Yahoo's P/S was also tried on the latest quarters and rejected: 0.879–1.132 for one-to-one listings,
because fast growth moves it.

Limits: Yahoo documents none of this. The previous-quarter reading is inferred from the
fit. Whether Yahoo fills P/B on the day a new quarter first appears is unknown. The
withdrawal may be temporary. The 30-day explanation comes from the code and is confirmed on real
data only in phase 5. The KO and JNJ answers were read but not saved; phase 1 records one.

## Approved, and proposed here

Already settled (decision log 2026-11-04, 2026-11-08, 2026-11-09): free sources only; the app
computes every ratio; a provider's ratio is never displayed; uncertain figures are marked or
withheld; no app-bar notice for company-figure problems; at most one fetch per instrument and
day.

Proposed, needing approval through the decision-log entry at the end:

1. Quarter-end P/B with equity may verify the share unit when no recent market value exists.
   The P/B is evidence only and is never displayed. A check covers only the share count it used.
2. Ordinary shares may stand in for diluted average shares, always marked approximate.
3. Operating revenue may stand in for total revenue, always marked approximate.

## Design

**D1 — Stored inputs.** Request four more series: operating revenue (quarter and annual),
common equity and P/B. Keep requesting the withdrawn ones. Each gets its own metric; none is
stored under an existing name.

- Equity and P/B are stored as `EVIDENCE`, so they never create a quarter or a period
  observation, and they are excluded from report-currency discovery. Yahoo labels both `3M`,
  while the parser expects `TTM` for all evidence and would reject the whole answer. The
  expected provider period therefore becomes its own column in the series table.
- One small migration adds the request-set version of D5 to the source link. Metric codes
  are free text and need none.
- An older build cannot open the upgraded ledger. Going back needs a backup from before the
  upgrade; the final report says so.

**D2 — One measure per calculation.** A trailing sum or a year-over-year comparison never
mixes measures.

- Revenue: total revenue if the window is as complete with it as with operating revenue,
  otherwise operating revenue for the whole window.
- Shares and EPS: the *diluted* measure (reported EPS, or net income ÷ diluted shares as
  today) under the same rule, otherwise the *ordinary* measure (net income ÷ ordinary
  shares) for the whole window. P/E and P/S use the same share measure.
- Annual-minus-three-quarters uses the matching annual series only. EPS is still never
  filled by subtraction. Plain net income still never replaces the common-stockholder
  measure, because it includes minority interests.
- A company-card bar covers one quarter and chooses for itself.
- Sales growth and the Opportunities earnings comparison each choose one measure for their
  *pair* of quarters, separately from the trailing window. No common measure means unknown.

New reasons: `sales_from_operating_revenue`, `share_count_undiluted`. Both make a figure
approximate. The Opportunities business check treats every unfamiliar reason as grounds for
"unknown", so both are added to its list of approximations that leave a result usable. The
split exclusion that covers diluted shares also covers ordinary shares.

**D3 — EPS cross-check.** Unchanged. It keeps comparing EPS with net income ÷ diluted
shares, including quarters where the app derived EPS that way. The ordinary measure never
enters it. With no pair the state is the existing "not cross-checked", which does not hide a
ratio by itself.

**D4 — Share unit, verified per share measure.** Yahoo counts some receipts' diluted shares
per receipt and their ordinary shares per underlying share (TSMC: 5.19 against 25.9 billion).
A check of one measure therefore never approves the other. Each ratio and each card bar needs
verification of the measure it uses:

| Measure | Verified by |
|---|---|
| Diluted | a market value at most 30 days old: today's rule and 0.80–1.25 band, unchanged |
| Ordinary | the same market-value rule computed with ordinary shares, otherwise the P/B check |
| Diluted, without a recent market value | ordinary verified as above, *and* the same quarter's stored diluted ÷ ordinary count within 0.80–1.25 |

The P/B check uses the latest stored quarter only. It requires: that quarter at most 200 days
old; the previous quarter 80–100 days earlier; positive equity and P/B; a stored close and
rate at most five weekdays before the quarter end; no split after that quarter end. Accepted
band 0.95–1.05. Outside it, the existing clean-ratio rule reports a unit mismatch, stated as
approximate; anything else is unverified. A market value older than 30 days is never used.
Every missing input fails closed.

**D5 — Fetching.**

- *After the upgrade.* The source link stores which request set its last answered attempt
  used. An older one makes the instrument due once, still at most one attempt per day. Any
  answer, including an empty one, records the current set, so nothing repeats daily. Rate
  limits and outages keep today's retry rule.
- *Historical rates.* The normal refresh covers 37 days, too short for the last quarter end.
  In the same run, after figures, a currency that lacks a rate within five weekdays of a
  needed quarter end gets one request for the ten days up to that date, at most once per
  currency, date and day. Only ECB-published currencies are requested. This extends the settled rule
  that newly needed report-currency rates are completed in the same run.
- *Incomplete answers.* An answer is incomplete when, for its latest quarter, no usable
  alternative exists for one of: revenue (total or operating); common-stockholder net income;
  a share count (diluted or ordinary); unit evidence (a market value, or P/B together with the
  previous quarter's equity if that quarter is in the answer). Figures that are present but
  unusable, such as negative equity, are not "incomplete".
- The item stays fetched and carries `figures_incomplete` with the missing groups. The
  outcome is partial and stays so when report-date and rate results are merged in. The log
  warns once per instrument and fetch. It is not a failed attempt and adds no retry.
- The withdrawn series alone do not make an answer incomplete, or every refresh would warn.

**D6 — Display.** No layout change. "~" and hover texts use the existing patterns. The stock
page's source block states an incomplete answer. The hover text for an unverified unit says
which evidence is missing.

**D7 — Offline replay.** Its company-pair statistic keeps counting reported EPS only, and is
renamed to say so. It makes no claim about substitute figures.

**Clarified after the implementation review.** Substitutes are used only when the market
value is older than 30 days, or the old series lacks the latest quarter or more than one of
the last four; this is what keeps acceptance 1. Diluted shares are approved through ordinary
ones only if no quarter in the calculation contradicts it, and ordinary counts must stay
within 0.80–1.25 of the verified one. Diluted EPS that returns without its share count gives
way to the verified ordinary calculation. An attempt is recorded before it is sent.

**Corrected after the check on real figures.** The P/B belongs with the *previous* quarter's
ordinary shares, as it does with that quarter's equity:

`units = P/B(q) × common equity(q−1) ÷ (close at q × ordinary shares(q−1) × FX)`

In the first ledger copy this gave 1.000 for all 52 comparable same-currency quarters, against
0.853–1.009 with the latest count, which left three of 21 companies blank. A later copy with five
more companies fetched had 66 quarters at 0.995–1.001. Equity and shares must carry the same date. The latest count must exist and lie within
0.80–1.25 of the checked one, and so must every quarter approved through diluted shares, because
both counts can change unit together. The accepted band stays 0.95–1.05. Unit evidence in D5
therefore also needs the latest and the previous quarter's ordinary shares. The table above used the latest count, so its
spread, including Salesforce's 1.134, reflects changes in share count rather than another unit.

## Phases

Each phase: failing tests first, then code, then backend tests, clippy and fmt. Phases are
local commits. One independent review covers the combined change before it is reported
finished or pushed. No phase ships alone.

**Phase 1 — Fetch and store.** D1 and D5. Recorded public responses become fixtures: a
one-to-one US company, a cross-currency European one, a 1:8 and a 1:10 receipt in published
currencies (Alibaba, Toyota), a bank, and the exact-request answer of one symbol after the
withdrawal beside its existing fixture from before.
*Shows, through the real parser and refresh:* new inputs stored beside the old ones, nothing
overwritten; an incomplete answer reported as such after all merging; no second request on
the same day, nor on the next day after an answer without any new series; missing quarter-end
rates fetched once from an empty rate history.

**Phase 2 — Ratios and comparisons from the remaining figures.** D2, D3 and the Opportunities
pair and reasons.
*Shows:* approximate sales, EPS, margin and growth on withdrawal fixtures; results on
pre-withdrawal fixtures equal to today's; and on both substitute-only and half-old, half-new
fixtures, Opportunities still reaches intact, weakening *and* loss-making, with a genuine
earnings decline detected.

**Phase 3 — Share unit.** D4, including the quarter-end close and rate for Holdings and
Opportunities, not only for the stock page.
*Shows:* P/E and P/S return for the one-to-one fixtures; the 1:8 and 1:10 receipts and a
constructed 1:5 case report a mismatch; a receipt verified by market value on diluted shares
stays blank when its window uses ordinary shares, and the reverse; bad equity, split, old
quarter, missing close and missing rate each stay blank with their reason.

**Phase 4 — Texts, demo, documents.** D6 and D7. The demo gains one company on the new
evidence path without changing totals or existing states. Update the high-level design, the
spike's parameter table and, once approved, the decision log. Frontend tests,
`npm run check`, build and browser tests. Desktop and phone screenshots.

**Phase 5 — Check on real figures.** Only with the owner's yes. On a ledger copy, counts only:

- why P/E and P/S are blank today, which confirms or corrects the diagnosis;
- how many companies regain them, and the reason counts for the rest;
- for companies with a stored market value, the old rule at that value's date against the new
  check on the nearest quarter. Later revisions overwrite stored figures, so this is a
  *reconstruction*, not history. Companies without a comparable pair are counted separately.
  Any "mismatch before, one-to-one now" stops the release until explained.

Result 2026-12-25, final version, copy deleted: all 21 companies were blank because every market
value was over 30 days old. After one fetch each, 16 are verified, 15 show P/S and 11 P/E (five
make a loss). No company went from "mismatch before" to "one-to-one now"; 16 were one-to-one in
both and two had no market value. No Opportunities result changed.

Then the owner refreshes the real app and compares a few ratios with a public site.

## Acceptance

1. All pre-withdrawal fixtures give unchanged results on Holdings, the company card and
   Opportunities.
2. No calculation mixes measures, tested with a half-old, half-new window.
3. A change of measure alone never turns an Opportunities verdict to weakening or unknown.
4. No path shows a ratio when the share measure *it uses* is a mismatch, unverified or
   outside the band.
5. No provider ratio reaches an API response or the page.
6. No repeated company-figure request on the same day, and no daily loop on later days.
7. If the old series return, figures go back to exact with no action.

Planted faults must be caught for 2, 3, 4 and 6.

## Risks

| Risk | Handling |
|---|---|
| Yahoo withdraws more | Incomplete answers become visible (D5); figures blank with a reason, never wrong. |
| P/B meaning changes | The narrow band fails closed. |
| Equity is restated, or many shares are bought back or issued in a quarter | The ratio can go blank until the next quarter, as Salesforce would have for one quarter. |
| Negative equity | Those companies stay blank until a market value returns. Accepted for now. |
| Receipts that used to work through diluted shares | Blank until a market value returns. Converting by the clean ratio is not attempted, because the ratio is only approximate. |
| P/E reads low for heavy diluters | At most 8.5% in the sample; marked "~" and explained. |

Not included: a new or paid source, currencies the ECB does not publish (so TSMC stays blank
for that reason too), quarterly estimates, any change to report dates.

## Decision log

Approved 2026-12-25 and recorded as "Company ratios may use substitute figures".
