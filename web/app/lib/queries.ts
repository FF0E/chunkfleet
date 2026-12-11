import { QueryClient, queryOptions } from "@tanstack/react-query";
import { redirect } from "react-router";

import { isUnauthorized, request } from "~/lib/api";
import { plain } from "~/lib/format";
import type { Module, Component, ComponentDetail, Instance, LogAnswer, Machine, Notice } from "~/lib/types";

// Data a page already holds comes from the cache for 5 s, so going back and
// forth between pages asks the panel again only for data that may be old.
export const queryClient = new QueryClient({ defaultOptions: { queries: { staleTime: 5_000 } } });

export const noticesQuery = queryOptions({
  queryKey: ["notices"],
  queryFn: () => request<Notice[]>("GET", "/v1/notices"),
});

export const instancesQuery = queryOptions({
  queryKey: ["instances"],
  queryFn: () => request<Instance[]>("GET", "/v1/instances"),
});

export const machinesQuery = queryOptions({
  queryKey: ["machines"],
  queryFn: () => request<Machine[]>("GET", "/v1/machines"),
});

export const modulesQuery = queryOptions({
  queryKey: ["modules"],
  queryFn: () => request<Module[]>("GET", "/v1/modules"),
});

// While a component is on its way out, the list asks again every 2 s, so it
// drops the component once its servers are gone.
export const componentsQuery = queryOptions({
  queryKey: ["components"],
  queryFn: () => request<Component[]>("GET", "/v1/components"),
  refetchInterval: (query) => (query.state.data?.some((c) => c.removed) ? 2_000 : false),
});

// A component's key starts with the list's, so invalidating the list
// invalidates every component too.
export function componentQuery(name: string) {
  return queryOptions({
    queryKey: ["components", name],
    queryFn: () => request<ComponentDetail>("GET", `/v1/components/${encodeURIComponent(name)}`),
  });
}

export const settingsQuery = queryOptions({
  queryKey: ["settings"],
  queryFn: () => request<Record<string, string>>("GET", "/v1/settings"),
});

// The console shows at most as many lines as the panel keeps.
const maxLines = 500;

export type ConsoleLog = { lines: string[]; next: number };

// logQuery holds the console lines an instance's page shows. Each fetch asks
// for the lines after the last one it has, and adds them, unless the panel
// says to replace them, as after a new watch of the agent.
export function logQuery(instance: string) {
  return queryOptions({
    queryKey: ["log", instance],
    queryFn: async ({ client, queryKey }): Promise<ConsoleLog> => {
      const shown = client.getQueryData<ConsoleLog>(queryKey);
      const path = `/v1/instances/${encodeURIComponent(instance)}/log?after=${shown?.next ?? 0}`;
      const answer = await request<LogAnswer>("GET", path);
      const added = answer.lines.map(plain);
      const lines = answer.reset || !shown ? added : [...shown.lines, ...added];
      return { lines: lines.slice(-maxLines), next: answer.next };
    },
  });
}

// load waits for the data a page needs, for the page's clientLoader. When the
// panel answers 401, the app goes to its login page.
export async function load(...queries: Promise<unknown>[]) {
  try {
    await Promise.all(queries);
  } catch (error) {
    if (isUnauthorized(error)) throw redirect("/login");
    throw error;
  }
  return null;
}
