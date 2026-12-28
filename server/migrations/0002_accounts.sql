CREATE TABLE accounts (
    id       BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name     TEXT NOT NULL,
    -- Argon2 hash
    password TEXT NOT NULL
);
CREATE UNIQUE INDEX accounts_name ON accounts (lower(name));

CREATE TABLE sessions (
    -- SHA-256 of the cookie, so a copy of this table cannot be used to log in
    token      BYTEA PRIMARY KEY,
    account_id BIGINT NOT NULL REFERENCES accounts ON DELETE CASCADE,
    expires_at TIMESTAMPTZ NOT NULL
);
