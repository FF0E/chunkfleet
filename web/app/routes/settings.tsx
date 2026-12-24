import { useSuspenseQuery } from "@tanstack/react-query";

import { AddressesCard } from "~/components/settings/addresses-card";
import { SecretCard } from "~/components/settings/secret-card";
import { ValuesCard } from "~/components/settings/values-card";
import { modulesQuery, load, queryClient, settingsQuery } from "~/lib/queries";

export function clientLoader() {
  return load(queryClient.query(settingsQuery), queryClient.query(modulesQuery));
}

export default function Settings() {
  const settings = useSuspenseQuery(settingsQuery).data;
  const modules = useSuspenseQuery(modulesQuery).data;
  return (
    <>
      <title>Settings</title>
      <h1 className="font-heading text-lg font-semibold">Settings</h1>
      <div className="grid items-start gap-4 lg:grid-cols-2">
        <AddressesCard
          key={`${settings.panel_url}${settings.machines_url}${settings.lobby}`}
          settings={settings}
          modules={modules}
        />
        <SecretCard set={settings.forwarding_secret_set} />
        <div className="lg:col-span-2">
          <ValuesCard values={settings.values} />
        </div>
      </div>
    </>
  );
}
