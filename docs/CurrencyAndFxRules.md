# Currency And FX Rules

Date: 2026-06-13

## Scope

These rules define v1 currency handling for the single SEK-based portfolio.
They are accounting and valuation rules for the application, not tax-reporting
rules.

The portfolio is held in a Swedish ISK account. v1 therefore does not model
capital-gains tax or dividend tax. Cost basis is retained for portfolio
analytics, reconciliation, and later performance explanations, not for Swedish
tax calculation.

## Canonical Currency Model

- Base currency is SEK.
- Transaction prices and market prices remain in their native instrument
  currency.
- FX rates are stored as quote-currency-to-SEK rates, for example `USD -> SEK`
  means SEK per 1 USD.
- The app converts to SEK at read/valuation time. It does not persist only a
  pre-converted SEK value.
- A transaction stored without `fx_rate_to_base` is read at rate 1 if its
  currency is SEK, regardless of letter case. The fallback applies only at read
  time and only to SEK. Sub-unit currencies such as GBp retain their stored FX
  state.
- Historical FX must be available from the earliest trade date needed for
  valuation, not only for the latest date.

### Import currency rule

Avanza and Sharesight imports require all buys and sells for a security to use
its trading currency. Dividends may use another main currency, but dividends on SEK
securities must be in SEK. Imports refuse dividends in sub-unit currencies such
as GBp. A refresh also checks file rows that match rows already in the ledger.
Deselect a security with a currency conflict to continue the refresh.

## Provider Rules

- Equity EOD/history providers: Yahoo Finance chart endpoint and Nasdaq Nordic,
  per the market-data decision.
- Nasdaq Nordic price-row currency comes from the mapping because its price-history
  payload carries no currency; a `NASDAQ_NORDIC` mapping without a recorded
  currency is never fetched.
- Closes quoted in a sub-unit currency such as GBp, GBX, ZAc or ILA are refused
  with `price_in_subunit_currency`. The price mapping stays enabled and records
  the sub-unit code in its currency field. A later accepted main-unit close
  replaces that code with the accepted currency. With no stored close, Holdings
  and price status report the same reason.
- If the instrument itself uses a sub-unit currency, its closes are refused and
  its valuation is unavailable even without a price mapping. A refused main-unit
  quote leaves the mapping currency intact. FX refresh skips the code with
  `fx_subunit_currency` and makes no request for its main currency on the
  instrument's behalf.
- FX provider: Frankfurter v2 pinned to `providers=ECB` when supported for the
  needed date and pair.
- Frankfurter returns rates in the app's canonical shape when requested as
  `base=<currency>&quotes=SEK`.
- Missing FX or price data is represented as missing data with a reason. It is
  never stored as zero.
- Latest-mode refreshes also collect active company-report currencies for their
  targets and complete newly discovered report currencies in the same run. A
  report currency is added only when it belongs to the verified ECB reference-currency
  constant:
  AUD BRL CAD CHF CNY CZK DKK EUR GBP HKD HUF IDR ILS INR ISK JPY KRW MXN MYR NOK
  NZD PHP PLN RON SEK SGD THB TRY USD ZAR. Unsupported currencies such as TWD are
  never requested for company figures and remain an explicit `fx_unavailable`.
  Report-currency completion outcomes belong to the fundamentals summary and do
  not change the price/FX run status.

## Company Figures At The Price Date

P/E converts the reported TTM diluted EPS into the listing currency. P/S converts
TTM revenue in the same way before dividing by the latest diluted average share
count. The entire TTM sum uses one conversion resolved at the effective close's
date, rather than quarter-specific exchange rates:

```text
rate(report -> listing) = fx(report -> SEK) / fx(listing -> SEK)
```

Each component is the stored rate on or before that price date, carried forward
when necessary; SEK is exactly 1. When report and listing currencies match,
P/E and P/S need no conversion or ECB support. The fundamentals response names
the conversion rate, price date, and both component rate dates only when a
conversion is needed and at least one of P/E or P/S remains available (complete
or approximate). Holdings supplies its already loaded close and listing FX
explicitly; a cached listing FX newer than the price
date cannot be used for this conversion. Missing FX, including any required
currency outside the ECB set, makes the dependent price ratios unavailable with
`fx_unavailable`. Unit-free profit margin and sales growth remain usable.

### Quarter Valuation At The Quarter-End Close

The stock page values each historical quarter using the effective close on or
before its period end. Report currency converts to listing currency via SEK at
that close's date. Each component rate must be within five weekdays of the
quarter end. Carry-forward stops at that limit with `quarter_fx_too_old`, and the
same ECB currency rule applies. The latest quarter's "now" entry uses the
headline close date and its FX rules.

## Sharesight Import Rules

Sharesight's `Exchange Rate` in the All Trades CSV is interpreted as instrument
currency per SEK. Import therefore stores:

```text
fx_rate_to_base = 1 / sharesight_exchange_rate
```

where `fx_rate_to_base` is SEK per 1 unit of the instrument currency.

Sharesight `Value` is a source/reconciliation field, not a primary ledger input.
For a buy row, `Value` is the SEK cash debit from the account and includes the
SEK brokerage. The ledger still derives its own components from native price,
native currency, trade-date FX, and SEK fee fields.

The imported ledger entry keeps at least these separate monetary components:

- Native unit price and instrument currency.
- Quantity with an explicit transaction type.
- Trade-date `fx_rate_to_base`.
- Brokerage amount and brokerage currency.
- Source `Value` as an audit field.

Brokerage in the current export is SEK. It is stored as a SEK-denominated fee
and must not be converted through the trade FX rate.

## Worked Buy Example

A private Sharesight buy row was checked locally against this arithmetic shape.
The exact row values are omitted from versioned documentation because the export
contains private portfolio data.

```text
type: Buy
instrument_currency: USD or EUR
brokerage_currency: SEK
source_exchange_rate: instrument currency per SEK

native_gross = quantity * native_unit_price
fx_rate_to_base = 1 / source_exchange_rate
converted_gross_sek = native_gross * fx_rate_to_base
cash_debit_sek = converted_gross_sek + brokerage_sek
```

For the checked buy interpretation, Sharesight `Value` corresponds to
`cash_debit_sek`, subject to residual differences from the rounded exchange
rate exported in the CSV.

Synthetic arithmetic vector for Phase 1 unit tests:

```text
quantity = 10
native_unit_price = 12.50 USD
source_exchange_rate = 0.100000 USD per SEK
brokerage = 9.60 SEK

native_gross = 10 * 12.50 = 125.00 USD
fx_rate_to_base = 1 / 0.100000 = 10.000000 SEK per USD
converted_gross_sek = 125.00 * 10.000000 = 1250.00 SEK
cash_debit_sek = 1250.00 + 9.60 = 1259.60 SEK
source_value = 1259.60 SEK
```

## Display And Decimal Rules

- Persist parsed money, prices, quantities, and FX as exact decimals.
- Do not round before persistence except when normalizing provider precision that
  is already limited by the source.
- Display SEK totals and fees to 2 decimal places.
- Display share prices and FX with enough precision to explain calculations;
  UI formatting can be adjusted per surface, but must not feed back into stored
  values.

## Cost Basis

Buy cost basis in SEK is derived from native gross value converted at trade-date
FX plus SEK brokerage. Sell handling should reduce position/cost basis according
to the chosen portfolio accounting method in Phase 1, using the stored native
trade, FX, and fee fields rather than Sharesight's all-zero
`Cost base per share (SEK)` column.

Because this portfolio is an ISK account, cost basis is not a tax engine input in
v1. It is used for analytics and reconciliation only.

## Explicit Non-Goals For v1

- No cash balance ledger.
- No deposits or withdrawals.
- No tax calculation.
- No currency-gain attribution UI, although the schema preserves the native/FX
  split required to add it later.
