import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import i18n from "@/app/i18n";
import { ConnectionInput, Overview } from "@/types/backup";
import {
  Account,
  AccountInput,
  Credentials,
  PasswordInput,
  Session,
} from "@/types/session";

const OVERVIEW_KEY = ["overview"];

export const SESSION_KEY = ["session"];

const ACCOUNTS_KEY = ["accounts"];

/** An answer of the server; `message` is a key under `errors` in the translations. */
class ApiError extends Error {
  constructor(
    message: string,
    readonly data?: unknown,
  ) {
    super(message);
  }
}

export function errorKey(error: Error): string {
  if (!(error instanceof ApiError)) return "no_answer";

  return i18n.exists(`errors.${error.message}`) ? error.message : "other";
}

/** Refused rows of a batch: row index to key under `errors`. */
export function rowErrors(error: Error): Record<number, string> {
  if (!(error instanceof ApiError) || error.message !== "rows_invalid")
    return {};
  const rows = error.data as { row: number; error: string }[];

  return Object.fromEntries(rows.map(({ row, error }) => [row, error]));
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  const response = await fetch(path, {
    ...init,
    cache: "no-store",
    signal: AbortSignal.timeout(15_000),
  });

  const body = await response.json().catch(() => null);

  if (body?.code !== 200) {
    throw new ApiError(body?.msg ?? `HTTP ${response.status}`, body?.data);
  }

  return body.data;
}

const post = (body: unknown, method = "POST"): RequestInit => ({
  method,
  headers: { "Content-Type": "application/json" },
  body: JSON.stringify(body),
});

export function useSession() {
  return useQuery({
    queryKey: SESSION_KEY,
    queryFn: () => request<Session>("/api/v1/session"),
    // Until the server answers, so the page recovers without a reload.
    refetchInterval: ({ state }) => (state.data ? false : 5_000),
  });
}

/** Logs in; with `setup` it first creates the account. */
export function useLogin(setup: boolean) {
  const client = useQueryClient();

  return useMutation({
    mutationFn: async (input: Credentials) => {
      if (setup) await request<null>("/api/v1/account", post(input));
      await request<null>("/api/v1/session", post(input));
    },
    onSettled: () => client.invalidateQueries({ queryKey: SESSION_KEY }),
  });
}

export function useLogout() {
  const client = useQueryClient();

  return useMutation({
    mutationFn: () => request<null>("/api/v1/session", { method: "DELETE" }),
    onSuccess: async () => {
      await client.invalidateQueries({ queryKey: SESSION_KEY });
      client.removeQueries({ queryKey: OVERVIEW_KEY });
      client.removeQueries({ queryKey: ACCOUNTS_KEY });
    },
  });
}

export function useAccounts() {
  return useQuery({
    queryKey: ACCOUNTS_KEY,
    queryFn: () => request<Account[]>("/api/v1/accounts"),
  });
}

/** Changes of the own account also change the session. */
function useAccountChange<T>(mutationFn: (value: T) => Promise<null>) {
  const client = useQueryClient();

  return useMutation({
    mutationFn,
    onSuccess: () =>
      Promise.all([
        client.invalidateQueries({ queryKey: ACCOUNTS_KEY }),
        client.invalidateQueries({ queryKey: SESSION_KEY }),
      ]),
  });
}

export const useSaveAccount = () =>
  useAccountChange(({ id, input }: { id?: number; input: AccountInput }) =>
    id === undefined
      ? request<null>("/api/v1/accounts", post(input))
      : request<null>(`/api/v1/accounts/${id}`, post(input, "PUT")),
  );

export const useDeleteAccount = () =>
  useAccountChange((id: number) =>
    request<null>(`/api/v1/accounts/${id}`, { method: "DELETE" }),
  );

export function useChangePassword() {
  return useMutation({
    mutationFn: (input: PasswordInput) =>
      request<null>("/api/v1/password", post(input, "PUT")),
  });
}

/**
 * Polls the server. When it stops answering, the last tasks are kept but
 * marked stale: an old green light must not survive a lost connection.
 */
export function useOverview() {
  const query = useQuery({
    queryKey: OVERVIEW_KEY,
    queryFn: () => request<Overview>("/api/v1/backups"),
    refetchInterval: ({ state }) =>
      state.data?.nas.some((nas) => nas.collecting) ? 3_000 : 30_000,
    refetchOnWindowFocus: "always",
  });
  const data =
    query.isError && query.data
      ? {
          ...query.data,
          tasks: query.data.tasks.map((task) => ({
            ...task,
            health: "stale" as const,
          })),
          nas: query.data.nas.map((nas) => ({
            ...nas,
            hardware: { ...nas.hardware, stale: true },
          })),
        }
      : query.data;

  return { data, isLoading: query.isLoading, isError: query.isError };
}

export function useRefresh() {
  const client = useQueryClient();

  return useMutation({
    mutationFn: () => request<null>("/api/v1/refresh", { method: "POST" }),
    onSettled: () => client.invalidateQueries({ queryKey: OVERVIEW_KEY }),
  });
}

export function useSaveConnection() {
  const client = useQueryClient();

  return useMutation({
    mutationFn: ({ id, input }: { id?: number; input: ConnectionInput }) =>
      request<null>(
        id === undefined ? "/api/v1/connections" : `/api/v1/connections/${id}`,
        {
          method: id === undefined ? "POST" : "PUT",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify(input),
        },
      ),
    onSuccess: () => client.invalidateQueries({ queryKey: OVERVIEW_KEY }),
  });
}

export function useDeleteConnection() {
  const client = useQueryClient();

  return useMutation({
    mutationFn: (id: number) =>
      request<null>(`/api/v1/connections/${id}`, { method: "DELETE" }),
    onSuccess: () => client.invalidateQueries({ queryKey: OVERVIEW_KEY }),
  });
}

/** Adds all of them or, if any is refused, none. */
export function useAddConnections() {
  const client = useQueryClient();

  return useMutation({
    mutationFn: (inputs: ConnectionInput[]) =>
      request<null>("/api/v1/connections/batch", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(inputs),
      }),
    onSuccess: () => client.invalidateQueries({ queryKey: OVERVIEW_KEY }),
  });
}
