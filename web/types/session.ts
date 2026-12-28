export interface Session {
  /** False without a database: there are no accounts then. */
  login: boolean;
  account?: string | null;
  /** There is no account yet. */
  setup?: boolean;
  /** The first account can only be created on the server's own computer. */
  can_setup?: boolean;
}

export interface Credentials {
  name: string;
  password: string;
}
