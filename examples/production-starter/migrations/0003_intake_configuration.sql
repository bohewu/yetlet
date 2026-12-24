CREATE TABLE intake_policy (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    scope TEXT NOT NULL CHECK (length(scope) = 32 AND scope NOT GLOB '*[^0-9a-f]*'),
    revision INTEGER NOT NULL CHECK (revision >= 1),
    accepting INTEGER NOT NULL CHECK (accepting IN (0, 1)),
    max_active INTEGER CHECK (max_active BETWEEN 1 AND 100000)
) STRICT;

CREATE TABLE intake_audit (
    revision INTEGER PRIMARY KEY CHECK (revision >= 2),
    actor TEXT NOT NULL CHECK (actor = 'local_operator'),
    action TEXT NOT NULL CHECK (action = 'change_intake_policy'),
    target TEXT NOT NULL CHECK (target = 'issue_intake'),
    outcome TEXT NOT NULL CHECK (outcome = 'committed'),
    correlation TEXT NOT NULL UNIQUE,
    before_accepting INTEGER NOT NULL CHECK (before_accepting IN (0, 1)),
    before_max_active INTEGER CHECK (before_max_active BETWEEN 1 AND 100000),
    after_accepting INTEGER NOT NULL CHECK (after_accepting IN (0, 1)),
    after_max_active INTEGER CHECK (after_max_active BETWEEN 1 AND 100000),
    occurred_at INTEGER NOT NULL DEFAULT (unixepoch())
) STRICT;

INSERT INTO intake_policy(singleton, scope, revision, accepting, max_active)
VALUES (1, lower(hex(randomblob(16))), 1, 1, NULL);
