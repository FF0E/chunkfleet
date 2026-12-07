import { HardDrivesIcon } from "@phosphor-icons/react";
import { useSuspenseQuery } from "@tanstack/react-query";
import { Link } from "react-router";

import type { Route } from "./+types/instances";
import {
  DataTable,
  DataTableBody,
  DataTableCell,
  DataTableHead,
  DataTableHeader,
  DataTableRow,
} from "~/components/data-table";
import { InstanceActions } from "~/components/instances/instance-actions";
import { InstanceProblems } from "~/components/instances/instance-problems";
import { InstanceState } from "~/components/instances/instance-state";
import { PageDescription, PageHeader, PageTitle } from "~/components/page";
import { RouteError } from "~/components/route-error";
import { Button } from "~/components/ui/button";
import { Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from "~/components/ui/empty";
import { TableRow } from "~/components/ui/table";
import { mb, percent } from "~/lib/format";
import { instancesQuery, load, machinesQuery, queryClient } from "~/lib/queries";

export function clientLoader() {
  return load(queryClient.query(instancesQuery), queryClient.query(machinesQuery));
}

export default function Instances() {
  const { data: instances, dataUpdatedAt } = useSuspenseQuery({ ...instancesQuery, refetchInterval: 2_000 });
  return (
    <>
      <title>Instances: Chunkfleet</title>
      <PageHeader>
        <PageTitle>Instances</PageTitle>
        <PageDescription>
          Every instance with what its agent reports, updated every 2&nbsp;s. A name opens the instance's console, and CPU
          is a share of one core. Players, readiness, the phase and problems come from a server's base, which reports
          every 10&nbsp;s; a base silent for 30&nbsp;s shows as not responding.
        </PageDescription>
      </PageHeader>
      {instances.length === 0 ? (
        <Empty className="border">
          <EmptyHeader>
            <EmptyMedia variant="icon">
              <HardDrivesIcon />
            </EmptyMedia>
            <EmptyTitle>No instances yet</EmptyTitle>
            <EmptyDescription>Creating a component makes its instances.</EmptyDescription>
          </EmptyHeader>
          <EmptyContent>
            <Button variant="outline" size="sm" render={<Link to="/components" />} nativeButton={false}>
              Components
            </Button>
          </EmptyContent>
        </Empty>
      ) : (
        <DataTable>
          <DataTableHeader>
            <TableRow>
              <DataTableHead>Instance</DataTableHead>
              <DataTableHead>Machine</DataTableHead>
              <DataTableHead>Wanted</DataTableHead>
              <DataTableHead>State</DataTableHead>
              <DataTableHead>Players</DataTableHead>
              <DataTableHead>CPU</DataTableHead>
              <DataTableHead>Memory</DataTableHead>
              <DataTableHead>Problems</DataTableHead>
              <DataTableHead>
                <span className="sr-only">Actions</span>
              </DataTableHead>
            </TableRow>
          </DataTableHeader>
          <DataTableBody>
            {instances.map((instance) => (
              <DataTableRow key={instance.name}>
                <DataTableCell className="@max-3xl:text-sm">
                  <Link to={`/instances/${instance.name}/console`} className="font-medium underline-offset-4 hover:underline">
                    {instance.name}
                  </Link>
                  <div className="text-xs text-muted-foreground">
                    {instance.component}, port {instance.port}
                  </div>
                </DataTableCell>
                <DataTableCell label="Machine">{instance.machine}</DataTableCell>
                <DataTableCell label="Wanted">
                  {instance.desired}
                  {instance.move_to && <div className="text-muted-foreground">moving to {instance.move_to}</div>}
                </DataTableCell>
                <DataTableCell label="State">
                  <InstanceState instance={instance} />
                </DataTableCell>
                <DataTableCell label="Players" className="tabular-nums">{instance.base?.players}</DataTableCell>
                <DataTableCell label="CPU" className="tabular-nums">{instance.cpu ? percent(instance.cpu) : null}</DataTableCell>
                <DataTableCell label="Memory" className="tabular-nums">{instance.memory_used ? mb(instance.memory_used) : null}</DataTableCell>
                <DataTableCell label="Problems" className="max-w-md">
                  <InstanceProblems instance={instance} now={dataUpdatedAt} />
                </DataTableCell>
                <DataTableCell>
                  <InstanceActions instance={instance} />
                </DataTableCell>
              </DataTableRow>
            ))}
          </DataTableBody>
        </DataTable>
      )}
    </>
  );
}

export function ErrorBoundary({ error }: Route.ErrorBoundaryProps) {
  return <RouteError error={error} />;
}
