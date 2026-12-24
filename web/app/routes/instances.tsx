import { useSuspenseQuery } from "@tanstack/react-query";

import { GettingStarted } from "~/components/instances/getting-started";
import { History } from "~/components/instances/history";
import { InstanceTable } from "~/components/instances/instance-table";
import { instancesQuery, load, modulesQuery, nodesQuery, queryClient, settingsQuery } from "~/lib/queries";

export function clientLoader() {
  return load(
    queryClient.query(instancesQuery),
    queryClient.query(nodesQuery),
    queryClient.query(modulesQuery),
    queryClient.query(settingsQuery),
  );
}

// The panel opens here: the servers that run and how each does, then what happened to them lately.
// While nothing runs, the steps that lead to a network stand in their place.
export default function Instances() {
  const instances = useSuspenseQuery({ ...instancesQuery, refetchInterval: 2_000 });
  const { running, history } = instances.data;
  return (
    <>
      <title>Instances</title>
      <h1 className="font-heading text-lg font-semibold">Instances</h1>
      {running.length === 0 ? <GettingStarted /> : <InstanceTable rows={running} now={instances.dataUpdatedAt} />}
      <History rows={history} />
    </>
  );
}
