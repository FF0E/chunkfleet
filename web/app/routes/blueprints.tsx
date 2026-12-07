import { PackageIcon } from "@phosphor-icons/react";
import { useSuspenseQuery } from "@tanstack/react-query";

import type { Route } from "./+types/blueprints";
import { UploadBlueprint } from "~/components/blueprints/upload-blueprint";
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
import { Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from "~/components/ui/empty";
import { TableRow } from "~/components/ui/table";
import { blueprintsQuery, load, queryClient } from "~/lib/queries";

export function clientLoader() {
  return load(queryClient.query(blueprintsQuery));
}

export default function Blueprints() {
  const { data: blueprints } = useSuspenseQuery(blueprintsQuery);
  return (
    <>
      <title>Blueprints: Chunkfleet</title>
      <PageHeader>
        <PageTitle>Blueprints</PageTitle>
        <PageDescription>The blueprint versions the panel holds, from which components are made.</PageDescription>
      </PageHeader>
      {blueprints.length === 0 ? (
        <Empty className="border">
          <EmptyHeader>
            <EmptyMedia variant="icon">
              <PackageIcon />
            </EmptyMedia>
            <EmptyTitle>No blueprints yet</EmptyTitle>
            <EmptyDescription>Upload one below.</EmptyDescription>
          </EmptyHeader>
        </Empty>
      ) : (
        <DataTable>
          <DataTableHeader>
            <TableRow>
              <DataTableHead>Blueprint</DataTableHead>
              <DataTableHead>Version</DataTableHead>
              <DataTableHead>Platform</DataTableHead>
              <DataTableHead>Role</DataTableHead>
              <DataTableHead>Instances</DataTableHead>
            </TableRow>
          </DataTableHeader>
          <DataTableBody>
            {blueprints.map((bp) => (
              <DataTableRow key={`${bp.name}@${bp.version}`}>
                <DataTableCell className="font-medium @max-3xl:text-sm">{bp.name}</DataTableCell>
                <DataTableCell label="Version">{bp.version}</DataTableCell>
                <DataTableCell label="Platform">{bp.platform}</DataTableCell>
                <DataTableCell label="Role">{bp.role}</DataTableCell>
                <DataTableCell label="Instances">{bp.kept ? "keep their files" : "start fresh each time"}</DataTableCell>
              </DataTableRow>
            ))}
          </DataTableBody>
        </DataTable>
      )}
      <UploadBlueprint />
    </>
  );
}

export function ErrorBoundary({ error }: Route.ErrorBoundaryProps) {
  return <RouteError error={error} />;
}
