CREATE TABLE payments (
    kind TEXT NOT NULL,
    card TEXT,
    iban TEXT,
    CHECK ((kind = 'card' AND card IS NOT NULL AND iban IS NULL)
        OR (kind = 'iban' AND iban IS NOT NULL AND card IS NULL))
);
