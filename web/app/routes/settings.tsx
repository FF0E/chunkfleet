import { useSuspenseQuery } from "@tanstack/react-query";

import { ConnectionsCard } from "~/components/settings/connections-card";
import { MachinesCard } from "~/components/settings/machines-card";
import { SecretCard } from "~/components/settings/secret-card";
import { ValuesCard } from "~/components/settings/values-card";
import { modulesQuery, load, nodesQuery, queryClient, settingsQuery } from "~/lib/queries";

export function clientLoader() {
  return load(queryClient.query(settingsQuery), queryClient.query(modulesQuery), queryClient.query(nodesQuery));
}

// What holds for the whole network: how its parts reach each other, the secret between Velocity and the
// servers, and the values every module can use. What belongs to one node or one module is on its own page.
export default function Settings() {
  const settings = useSuspenseQuery(settingsQuery).data;
  const modules = useSuspenseQuery(modulesQuery).data;
  const nodes = useSuspenseQuery(nodesQuery).data;
  return (
    <>
      <title>Settings</title>
      <h1 className="font-heading text-lg font-semibold">Settings</h1>
      <ConnectionsCard settings={settings} nodes={nodes} modules={modules} />
      <div className="grid items-start gap-4 lg:grid-cols-2">
        <MachinesCard key={settings.machines_url} settings={settings} />
        <SecretCard set={settings.forwarding_secret_set} />
        <div className="lg:col-span-2">
          <ValuesCard values={settings.values} />
        </div>
      </div>
    </>
  );
}
