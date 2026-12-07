import { WarningCircleIcon } from "@phosphor-icons/react";
import { useSuspenseQuery } from "@tanstack/react-query";

import type { Route } from "./+types/console";
import { ConsoleInput } from "~/components/console/console-input";
import { ConsoleLog } from "~/components/console/console-log";
import { PageDescription, PageHeader, PageTitle } from "~/components/page";
import { RouteError } from "~/components/route-error";
import { Alert, AlertDescription, AlertTitle } from "~/components/ui/alert";
import { sentence } from "~/lib/api";
import { instancesQuery, load, logQuery, queryClient } from "~/lib/queries";

export function clientLoader({ params }: Route.ClientLoaderArgs) {
  return load(queryClient.query(logQuery(params.name)), queryClient.query(instancesQuery));
}

// Lines flow only while this page is open: each fetch of the log keeps the
// instance's agent sending them, every second as on the old page.
export default function Console({ params }: Route.ComponentProps) {
  const log = useSuspenseQuery({ ...logQuery(params.name), refetchInterval: 1_000 });
  const { data: instances } = useSuspenseQuery(instancesQuery);
  const machine = instances.find((instance) => instance.name === params.name)?.machine;
  return (
    <>
      <title>{`Console of ${params.name}: Chunkfleet`}</title>
      <PageHeader>
        <PageTitle>Console of {params.name}</PageTitle>
        <PageDescription>
          The output of {params.name}
          {machine && ` on ${machine}`}, from its log file. New lines arrive while this page is open.
        </PageDescription>
      </PageHeader>
      {log.error && (
        <Alert variant="destructive">
          <WarningCircleIcon />
          <AlertTitle>No new lines</AlertTitle>
          <AlertDescription>{sentence(log.error)} The page keeps asking.</AlertDescription>
        </Alert>
      )}
      <ConsoleLog log={log.data} />
      <ConsoleInput instance={params.name} />
    </>
  );
}

export function ErrorBoundary({ error }: Route.ErrorBoundaryProps) {
  return <RouteError error={error} />;
}
