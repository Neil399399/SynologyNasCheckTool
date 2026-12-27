import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { Overview } from "@/types/backup";

const OVERVIEW_KEY = ["overview"];

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  const response = await fetch(path, {
    ...init,
    cache: "no-store",
    signal: AbortSignal.timeout(15_000),
  });

  if (!response.ok) throw new Error(`HTTP ${response.status}`);
  const body = await response.json();

  if (body.code !== 200) throw new Error(body.msg);

  return body.data;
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
