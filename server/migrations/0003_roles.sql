ALTER TABLE accounts ADD COLUMN role TEXT NOT NULL DEFAULT 'admin'
    CHECK (role IN ('admin', 'maintainer'));
-- The account from before there were roles stays in charge; new ones must name a role.
ALTER TABLE accounts ALTER COLUMN role DROP DEFAULT;
