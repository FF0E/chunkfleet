import { CubeIcon } from "@phosphor-icons/react";
import { useSuspenseQuery } from "@tanstack/react-query";
import { Link } from "react-router";

import type { Route } from "./+types/components";
import { CreateComponent } from "~/components/components/create-component";
import {
  DataTable,
  DataTableBody,
  DataTableCell,
  DataTableHead,
  DataTableHeader,
  DataTableRow,
} from "~/components/data-table";
import { PageDescription, PageHeader, PageTitle } from "~/components/page";
import { RouteError } from "~/components/route-error";
import { Badge } from "~/components/ui/badge";
import { Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from "~/components/ui/empty";
import { TableRow } from "~/components/ui/table";
import { mb } from "~/lib/format";
import { modulesQuery, componentsQuery, load, queryClient } from "~/lib/queries";

export function clientLoader() {
  return load(queryClient.query(componentsQuery), queryClient.query(modulesQuery));
}

export default function Components() {
  const { data: components } = useSuspenseQuery(componentsQuery);
  const { data: modules } = useSuspenseQuery(modulesQuery);
  // A component whose module is fresh runs on demand, so its count is the most at once.
  const onDemand = (c: { module: string; version: string }) =>
    modules.some((bp) => bp.name === c.module && bp.version === c.version && !bp.kept);
  return (
    <>
      <title>Components: Chunkfleet</title>
      <PageHeader>
        <PageTitle>Components</PageTitle>
        <PageDescription>
          What should run: each component is made from a module version, with its memory, its instances and its
          settings. A name opens its page.
        </PageDescription>
      </PageHeader>
      {components.length === 0 ? (
        <Empty className="border">
          <EmptyHeader>
            <EmptyMedia variant="icon">
              <CubeIcon />
            </EmptyMedia>
            <EmptyTitle>No components yet</EmptyTitle>
            <EmptyDescription>Create one below from a module.</EmptyDescription>
          </EmptyHeader>
        </Empty>
      ) : (
        <DataTable>
          <DataTableHeader>
            <TableRow>
              <DataTableHead>Component</DataTableHead>
              <DataTableHead>Module</DataTableHead>
              <DataTableHead>Memory</DataTableHead>
              <DataTableHead>Instances</DataTableHead>
              <DataTableHead>Port</DataTableHead>
            </TableRow>
          </DataTableHeader>
          <DataTableBody>
            {components.map((component) => (
              <DataTableRow key={component.name}>
                <DataTableCell className="@max-3xl:text-sm">
                  <span className="flex items-center gap-2">
                    <Link to={`/components/${component.name}`} className="font-medium underline-offset-4 hover:underline">
                      {component.name}
                    </Link>
                    {component.removed ? (
                      <Badge variant="destructive">removing</Badge>
                    ) : (
                      component.closed && <Badge variant="secondary">closed</Badge>
                    )}
                  </span>
                </DataTableCell>
                <DataTableCell label="Module">
                  {component.module} {component.version}
                </DataTableCell>
                <DataTableCell label="Memory" className="tabular-nums">{mb(component.memory)}</DataTableCell>
                <DataTableCell label="Instances">
                  {onDemand(component) ? `on demand, at most ${component.instances}, ${component.ready} ready` : component.instances}
                </DataTableCell>
                <DataTableCell label="Port" className="tabular-nums">
                  {component.port || <span className="text-muted-foreground">from its machine's range, or its bind setting</span>}
                </DataTableCell>
              </DataTableRow>
            ))}
          </DataTableBody>
        </DataTable>
      )}
      <CreateComponent />
    </>
  );
}

export function ErrorBoundary({ error }: Route.ErrorBoundaryProps) {
  return <RouteError error={error} />;
}
