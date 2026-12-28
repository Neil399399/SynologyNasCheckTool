export const ROLES = ["admin", "maintainer"] as const;

/** Mirrors `server/src/auth.rs`. */
export type Role = (typeof ROLES)[number];

export interface Account {
  id: number;
  name: string;
  role: Role;
}

export interface Session {
  /** False without a database: there are no accounts then. */
  login: boolean;
  account?: Account | null;
  /** There is no account yet. */
  setup?: boolean;
  /** The first account can only be created on the server's own computer. */
  can_setup?: boolean;
}

export interface Credentials {
  name: string;
  password: string;
}

/** Sent to add or change an account. */
export interface AccountInput {
  name: string;
  /** Empty keeps the current one. */
  password: string;
  role: Role;
}

export interface PasswordInput {
  current: string;
  password: string;
}
