import { CubeIcon } from "@phosphor-icons/react";
import { useSuspenseQuery } from "@tanstack/react-query";
import { Link } from "react-router";

import { HistoryTable } from "~/components/instances/history-table";
import { InstanceTable } from "~/components/instances/instance-table";
import { Button } from "~/components/ui/button";
import { Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from "~/components/ui/empty";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "~/components/ui/tabs";
import { gameModesQuery, instancesQuery, load, queryClient } from "~/lib/queries";
import type { RunningInstance } from "~/lib/types";

export function clientLoader() {
  return load(queryClient.query(instancesQuery), queryClient.query(gameModesQuery));
}

function groups(rows: RunningInstance[], key: (i: RunningInstance) => string) {
  const map = new Map<string, RunningInstance[]>();
  for (const i of [...rows].sort((a, b) => (a.game_mode ?? "").localeCompare(b.game_mode ?? ""))) {
    const k = key(i);
    map.set(k, [...(map.get(k) ?? []), i]);
  }
  return [...map.entries()].sort(([a], [b]) => a.localeCompare(b));
}

export default function Instances() {
  const instances = useSuspenseQuery({ ...instancesQuery, refetchInterval: 2_000 });
  const modes = useSuspenseQuery(gameModesQuery).data;
  const now = instances.dataUpdatedAt;
  const { running, history } = instances.data;
  const velocity = new Set(modes.filter((m) => m.platform === "velocity").map((m) => m.name));
  const grouped = (key: (i: RunningInstance) => string) => <InstanceTable groups={groups(running, key)} now={now} velocityModes={velocity} />;
  return (
    <>
      <title>Instances</title>
      <h1 className="font-heading text-lg font-semibold">Instances</h1>
      {running.length === 0 ? (
        <Empty className="border">
          <EmptyHeader>
            <EmptyMedia variant="icon">
              <CubeIcon />
            </EmptyMedia>
            <EmptyTitle>No servers run</EmptyTitle>
            <EmptyDescription>Upload a game mode, choose its node and switch it on. Its server appears here within seconds.</EmptyDescription>
          </EmptyHeader>
          <EmptyContent>
            <Button render={<Link to="/game-modes" />}>Go to the game modes</Button>
          </EmptyContent>
        </Empty>
      ) : (
        <Tabs defaultValue="mode">
          <TabsList>
            <TabsTrigger value="mode">By game mode</TabsTrigger>
            <TabsTrigger value="node">By node</TabsTrigger>
          </TabsList>
          <TabsContent value="mode" className="flex flex-col gap-6 pt-2">
            {grouped((i) => i.game_mode ?? "Unknown")}
          </TabsContent>
          <TabsContent value="node" className="flex flex-col gap-6 pt-2">
            {grouped((i) => i.node_name ?? "Unknown node")}
          </TabsContent>
        </Tabs>
      )}
      {history.length > 0 && (
        <section className="flex flex-col gap-2">
          <h2 className="font-heading text-base font-semibold">History</h2>
          <HistoryTable rows={history} />
        </section>
      )}
    </>
  );
}
