import { QueryClient, queryOptions } from "@tanstack/react-query";
import { redirect } from "react-router";

import { isUnauthorized, request } from "~/lib/api";
import type { InstanceDetail, Instances, Module, NodeInfo, Notice, OnlinePlayer, Session, Settings } from "~/lib/types";

// Data a page already holds comes from the cache for 5 s, so going back and forth between pages asks
// the core again only for data that may be old.
export const queryClient = new QueryClient({ defaultOptions: { queries: { staleTime: 5_000 } } });

export const sessionQuery = queryOptions({
  queryKey: ["session"],
  queryFn: () => request<Session>("GET", "/api/session"),
});

export const noticesQuery = queryOptions({
  queryKey: ["notices"],
  queryFn: () => request<Notice[]>("GET", "/api/notices"),
});

export const nodesQuery = queryOptions({
  queryKey: ["nodes"],
  queryFn: () => request<NodeInfo[]>("GET", "/api/nodes"),
});

export const modulesQuery = queryOptions({
  queryKey: ["modules"],
  queryFn: () => request<Module[]>("GET", "/api/game-modes"),
});

export const instancesQuery = queryOptions({
  queryKey: ["instances"],
  queryFn: () => request<Instances>("GET", "/api/instances"),
});

export function instanceQuery(id: string) {
  return queryOptions({
    queryKey: ["instances", id],
    queryFn: () => request<InstanceDetail>("GET", `/api/instances/${id}`),
  });
}

export const playersQuery = queryOptions({
  queryKey: ["players"],
  queryFn: () => request<OnlinePlayer[]>("GET", "/api/players"),
});

export const settingsQuery = queryOptions({
  queryKey: ["settings"],
  queryFn: () => request<Settings>("GET", "/api/settings"),
});

// load waits for the data a page needs, for the page's clientLoader. When the core answers 401, the
// app goes to its sign in page.
export async function load(...queries: Promise<unknown>[]) {
  try {
    await Promise.all(queries);
  } catch (error) {
    if (isUnauthorized(error)) throw redirect("/login");
    throw error;
  }
  return null;
}

// What a change on one page also changes on the others, so a write invalidates them together.
export const everything = [["nodes"], ["modules"], ["instances"], ["players"], ["settings"], ["notices"]] as const;

export function invalidateAll() {
  return Promise.all(everything.map((queryKey) => queryClient.invalidateQueries({ queryKey: [...queryKey] })));
}
