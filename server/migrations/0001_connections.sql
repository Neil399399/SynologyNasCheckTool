-- Passwords are encrypted with data/secret.key, which is not in the database.
CREATE TABLE nas_connections (
    id       BIGINT PRIMARY KEY,
    company  TEXT  NOT NULL,
    location TEXT  NOT NULL,
    address  JSONB NOT NULL,
    account  TEXT  NOT NULL,
    password TEXT  NOT NULL
);
