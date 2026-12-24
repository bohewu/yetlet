CREATE TABLE checkout_limits (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    store_identity TEXT NOT NULL CHECK (length(store_identity) = 32 AND store_identity NOT GLOB '*[^0-9a-f]*'),
    generation INTEGER NOT NULL CHECK (generation > 0),
    unit_limit INTEGER CHECK (unit_limit BETWEEN 1 AND 1000),
    value_limit_cents INTEGER CHECK (value_limit_cents BETWEEN 1 AND 10000000)
) STRICT;

CREATE TABLE checkout_limit_history (
    generation INTEGER PRIMARY KEY CHECK (generation > 1),
    actor TEXT NOT NULL CHECK (actor = 'local_operator'),
    action TEXT NOT NULL CHECK (action = 'set_checkout_limits'),
    target TEXT NOT NULL CHECK (target = 'checkout_limits'),
    outcome TEXT NOT NULL CHECK (outcome = 'committed'),
    correlation TEXT NOT NULL UNIQUE,
    old_units INTEGER CHECK (old_units BETWEEN 1 AND 1000),
    new_units INTEGER CHECK (new_units BETWEEN 1 AND 1000),
    old_value INTEGER CHECK (old_value BETWEEN 1 AND 10000000),
    new_value INTEGER CHECK (new_value BETWEEN 1 AND 10000000),
    recorded_at INTEGER NOT NULL DEFAULT (unixepoch())
) STRICT;

INSERT INTO checkout_limits(id, store_identity, generation, unit_limit, value_limit_cents)
VALUES (1, lower(hex(randomblob(16))), 1, NULL, NULL);
