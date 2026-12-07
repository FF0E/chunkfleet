import { useSuspenseQuery } from "@tanstack/react-query";
import { useState } from "react";

import type { Route } from "./+types/settings";
import { PageDescription, PageHeader, PageTitle } from "~/components/page";
import { RouteError } from "~/components/route-error";
import { SettingsForm } from "~/components/settings/settings-form";
import { load, queryClient, settingsQuery } from "~/lib/queries";

export function clientLoader() {
  return load(queryClient.query(settingsQuery));
}

export default function Settings() {
  const { data: settings } = useSuspenseQuery(settingsQuery);
  // Each save shows the form afresh, with what the panel then holds.
  const [saves, setSaves] = useState(0);
  return (
    <>
      <title>Network settings: Chunkfleet</title>
      <PageHeader>
        <PageTitle>Network settings</PageTitle>
        <PageDescription>
          The few values the whole network shares. Every server gets them, and a component's own value wins over them. A
          change reaches each server at its next start. The forwarding secret is a setting of the proxy's component.
        </PageDescription>
      </PageHeader>
      <SettingsForm key={saves} settings={settings} onSaved={() => setSaves((n) => n + 1)} />
    </>
  );
}

export function ErrorBoundary({ error }: Route.ErrorBoundaryProps) {
  return <RouteError error={error} />;
}
