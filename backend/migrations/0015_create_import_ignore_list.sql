-- Securities the user has marked "not part of this portfolio" in the Avanza import
-- preview. Import-scope data: it seeds the preview's default selection and never
-- changes a ledger row. Holds the ISIN, the name shown when it was marked, and the
-- day it was marked; no amounts, trade dates or account.
CREATE TABLE import_ignore_list (
    isin       TEXT PRIMARY KEY NOT NULL CHECK (length(isin) = 12),
    name       TEXT NOT NULL,
    ignored_on TEXT NOT NULL
);
