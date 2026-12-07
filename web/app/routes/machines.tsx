import { DesktopTowerIcon } from "@phosphor-icons/react";
import { useSuspenseQuery } from "@tanstack/react-query";

import type { Route } from "./+types/machines";
import {
  DataTable,
  DataTableBody,
  DataTableCell,
  DataTableHead,
  DataTableHeader,
  DataTableRow,
} from "~/components/data-table";
import { AddMachine } from "~/components/machines/add-machine";
import { RemoveMachine } from "~/components/machines/remove-machine";
import { PageDescription, PageHeader, PageTitle } from "~/components/page";
import { RouteError } from "~/components/route-error";
import { Badge } from "~/components/ui/badge";
import { Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from "~/components/ui/empty";
import { TableRow } from "~/components/ui/table";
import { clock, loadAverage, mb } from "~/lib/format";
import { load, machinesQuery, queryClient } from "~/lib/queries";

export function clientLoader() {
  return load(queryClient.query(machinesQuery));
}

export default function Machines() {
  const { data: machines } = useSuspenseQuery(machinesQuery);
  return (
    <>
      <title>Machines: Chunkfleet</title>
      <PageHeader>
        <PageTitle>Machines</PageTitle>
        <PageDescription>
          Each machine with what its agent last reported, and the address where Velocity dials its servers.
        </PageDescription>
      </PageHeader>
      {machines.length === 0 ? (
        <Empty className="border">
          <EmptyHeader>
            <EmptyMedia variant="icon">
              <DesktopTowerIcon />
            </EmptyMedia>
            <EmptyTitle>No machines yet</EmptyTitle>
            <EmptyDescription>Add one below, then start its agent with the token the panel shows.</EmptyDescription>
          </EmptyHeader>
        </Empty>
      ) : (
        <DataTable>
          <DataTableHeader>
            <TableRow>
              <DataTableHead>Machine</DataTableHead>
              <DataTableHead>State</DataTableHead>
              <DataTableHead>System</DataTableHead>
              <DataTableHead>CPUs</DataTableHead>
              <DataTableHead>Memory</DataTableHead>
              <DataTableHead>Load</DataTableHead>
              <DataTableHead>Disk free</DataTableHead>
              <DataTableHead>Addresses</DataTableHead>
              <DataTableHead>Ports</DataTableHead>
              <DataTableHead>
                <span className="sr-only">Actions</span>
              </DataTableHead>
            </TableRow>
          </DataTableHeader>
          <DataTableBody>
            {machines.map((machine) => {
              const { facts, metrics } = machine;
              return (
                <DataTableRow key={machine.name}>
                  <DataTableCell className="font-medium @max-3xl:text-sm">{machine.name}</DataTableCell>
                  <DataTableCell label="State">
                    <Badge variant={machine.online ? "default" : "destructive"}>{machine.online ? "online" : "offline"}</Badge>
                    {machine.last_seen && (
                      <div className="mt-1 text-muted-foreground">
                        last heard <time dateTime={machine.last_seen}>{clock(machine.last_seen)}</time>
                      </div>
                    )}
                  </DataTableCell>
                  <DataTableCell label="System">
                    {facts.hostname && (
                      <>
                        {facts.hostname}
                        <div className="text-muted-foreground">
                          {facts.os} {facts.arch}, agent {facts.version}, {facts.mode} mode
                        </div>
                      </>
                    )}
                  </DataTableCell>
                  <DataTableCell label="CPUs" className="tabular-nums">{facts.cpus}</DataTableCell>
                  <DataTableCell label="Memory" className="tabular-nums">
                    {metrics && `${mb(metrics.memory_free)} free`}
                    {facts.memory ? <div className="text-muted-foreground">of {mb(facts.memory)}</div> : null}
                  </DataTableCell>
                  <DataTableCell label="Load" className="tabular-nums">{metrics && loadAverage(metrics.load)}</DataTableCell>
                  <DataTableCell label="Disk free" className="tabular-nums">{metrics && mb(metrics.disk_free)}</DataTableCell>
                  <DataTableCell label="Addresses">
                    {machine.address && (
                      <div>
                        <span className="font-medium">{machine.address}</span>{" "}
                        <span className="text-muted-foreground">for Velocity</span>
                      </div>
                    )}
                    {facts.addresses?.map((address) => (
                      <div key={address}>{address}</div>
                    ))}
                  </DataTableCell>
                  <DataTableCell label="Ports" className="tabular-nums">
                    {machine.port_min} to {machine.port_max}
                  </DataTableCell>
                  <DataTableCell>
                    <RemoveMachine name={machine.name} />
                  </DataTableCell>
                </DataTableRow>
              );
            })}
          </DataTableBody>
        </DataTable>
      )}
      <AddMachine />
    </>
  );
}

export function ErrorBoundary({ error }: Route.ErrorBoundaryProps) {
  return <RouteError error={error} />;
}
