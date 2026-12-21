import { HardDrivesIcon } from "@phosphor-icons/react";
import { useSuspenseQuery } from "@tanstack/react-query";

import { AddNode } from "~/components/nodes/add-node";
import { NodeCard } from "~/components/nodes/node-card";
import { Button } from "~/components/ui/button";
import { Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from "~/components/ui/empty";
import { gameModesQuery, load, nodesQuery, queryClient } from "~/lib/queries";

export function clientLoader() {
  return load(queryClient.query(nodesQuery), queryClient.query(gameModesQuery));
}

export default function Nodes() {
  const nodes = useSuspenseQuery({ ...nodesQuery, refetchInterval: 5_000 }).data;
  const modes = useSuspenseQuery(gameModesQuery).data;
  return (
    <>
      <title>Nodes</title>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h1 className="font-heading text-lg font-semibold">Nodes</h1>
        {nodes.length > 0 && <AddNode />}
      </div>
      {nodes.length === 0 ? (
        <Empty className="border">
          <EmptyHeader>
            <EmptyMedia variant="icon">
              <HardDrivesIcon />
            </EmptyMedia>
            <EmptyTitle>No nodes yet</EmptyTitle>
            <EmptyDescription>A node is a machine that runs servers. One machine can be the core and a node at once.</EmptyDescription>
          </EmptyHeader>
          <EmptyContent>
            <AddNode trigger={<Button>Add the first node</Button>} />
          </EmptyContent>
        </Empty>
      ) : (
        <div className="grid items-start gap-4 lg:grid-cols-2">
          {nodes.map((node) => (
            <NodeCard key={node.id} node={node} modes={modes} />
          ))}
        </div>
      )}
    </>
  );
}
