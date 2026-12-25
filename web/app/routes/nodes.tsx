import { HardDrivesIcon } from "@phosphor-icons/react";
import { useSuspenseQuery } from "@tanstack/react-query";

import { AddNode } from "~/components/nodes/add-node";
import { NodeCard } from "~/components/nodes/node-card";
import { Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from "~/components/ui/empty";
import { load, nodesQuery, queryClient } from "~/lib/queries";

export function clientLoader() {
  return load(queryClient.query(nodesQuery));
}

// The button that adds a node stands in one place whether there are nodes or not. The dialog it opens shows
// the install command, and must not go away when the new node appears on the page behind it.
export default function Nodes() {
  const nodes = useSuspenseQuery({ ...nodesQuery, refetchInterval: 5_000 }).data;
  return (
    <>
      <title>Nodes</title>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h1 className="font-heading text-lg font-semibold">Nodes</h1>
        <AddNode />
      </div>
      {nodes.length === 0 ? (
        <Empty className="border">
          <EmptyHeader>
            <EmptyMedia variant="icon">
              <HardDrivesIcon />
            </EmptyMedia>
            <EmptyTitle>No nodes yet</EmptyTitle>
            <EmptyDescription>
              A node is a machine that runs game servers. A small program on it, the agent, calls the core and starts
              and stops the servers as this panel says. The machine the core runs on can be a node too. Add node gives
              you the one command to run on the machine.
            </EmptyDescription>
          </EmptyHeader>
        </Empty>
      ) : (
        <div className="grid items-start gap-4 lg:grid-cols-2">
          {nodes.map((node) => (
            <NodeCard key={node.id} node={node} />
          ))}
        </div>
      )}
    </>
  );
}
