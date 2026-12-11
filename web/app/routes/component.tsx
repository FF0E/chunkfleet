import { ProhibitIcon, TrashIcon } from "@phosphor-icons/react";
import { useSuspenseQuery } from "@tanstack/react-query";
import { useState } from "react";
import { Link } from "react-router";

import type { Route } from "./+types/component";
import { CloseOrRemove } from "~/components/components/close-or-remove";
import { ComponentForm } from "~/components/components/component-form";
import { PageDescription, PageHeader, PageTitle } from "~/components/page";
import { RouteError } from "~/components/route-error";
import { Alert, AlertDescription, AlertTitle } from "~/components/ui/alert";
import { componentQuery, load, queryClient } from "~/lib/queries";

export function clientLoader({ params }: Route.ClientLoaderArgs) {
  return load(queryClient.query(componentQuery(params.name)));
}

export default function ComponentPage({ params }: Route.ComponentProps) {
  const { data: component } = useSuspenseQuery(componentQuery(params.name));
  // Each save shows the form afresh, with what the panel then holds.
  const [saves, setSaves] = useState(0);
  const count = component.instances === 1 ? "1 instance" : `${component.instances} instances`;
  return (
    <>
      <title>{`Component ${component.name}: Chunkfleet`}</title>
      <PageHeader>
        <PageTitle>Component {component.name}</PageTitle>
        <PageDescription>
          Made from the module {component.module},{" "}
          {component.on_demand ? "on demand: its instances come and go with the players" : `with ${count}`}
          {component.port ? ` on port ${component.port}` : ""}. The version, the memory and settings that apply at the
          next start reach its instances when they start next, and the <Link to="/instances">instances page</Link> marks
          those a restart would change. The module's other settings reach a running server's base at once.
        </PageDescription>
      </PageHeader>
      {component.removed ? (
        <Alert>
          <TrashIcon />
          <AlertTitle>On its way out</AlertTitle>
          <AlertDescription>
            Its servers stop, their players going to the lobby first, and the component goes once they are gone.
          </AlertDescription>
        </Alert>
      ) : (
        <>
          {component.closed && (
            <Alert>
              <ProhibitIcon />
              <AlertTitle>Closed</AlertTitle>
              <AlertDescription>
                The mode is out of the lobby's menu and takes no new players. Its servers stop as their rounds end.
              </AlertDescription>
            </Alert>
          )}
          <ComponentForm key={saves} component={component} onSaved={() => setSaves((n) => n + 1)} />
          <CloseOrRemove component={component} />
        </>
      )}
    </>
  );
}

export function ErrorBoundary({ error }: Route.ErrorBoundaryProps) {
  return <RouteError error={error} />;
}
