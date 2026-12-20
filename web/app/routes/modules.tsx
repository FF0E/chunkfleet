import { PackageIcon } from "@phosphor-icons/react";
import { useSuspenseQuery } from "@tanstack/react-query";

import type { Route } from "./+types/modules";
import { ImportModule } from "~/components/modules/import-module";
import { UploadModule } from "~/components/modules/upload-module";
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
import { modulesQuery, load, queryClient } from "~/lib/queries";

export function clientLoader() {
  return load(queryClient.query(modulesQuery));
}

export default function Modules() {
  const { data: modules } = useSuspenseQuery(modulesQuery);
  return (
    <>
      <title>Modules: Chunkfleet</title>
      <PageHeader>
        <PageTitle>Modules</PageTitle>
        <PageDescription>The module versions the panel holds, from which components are made.</PageDescription>
      </PageHeader>
      {modules.length === 0 ? (
        <Empty className="border">
          <EmptyHeader>
            <EmptyMedia variant="icon">
              <PackageIcon />
            </EmptyMedia>
            <EmptyTitle>No modules yet</EmptyTitle>
            <EmptyDescription>Upload one below, or import one from its link.</EmptyDescription>
          </EmptyHeader>
        </Empty>
      ) : (
        <DataTable>
          <DataTableHeader>
            <TableRow>
              <DataTableHead>Module</DataTableHead>
              <DataTableHead>Version</DataTableHead>
              <DataTableHead>Platform</DataTableHead>
              <DataTableHead>Role</DataTableHead>
              <DataTableHead>Instances</DataTableHead>
            </TableRow>
          </DataTableHeader>
          <DataTableBody>
            {modules.map((m) => (
              <DataTableRow key={`${m.name}@${m.version}`}>
                <DataTableCell className="font-medium @max-3xl:text-sm">{m.name}</DataTableCell>
                <DataTableCell label="Version">{m.version}</DataTableCell>
                <DataTableCell label="Platform">{m.platform}</DataTableCell>
                <DataTableCell label="Role">{m.role}</DataTableCell>
                <DataTableCell label="Instances">{m.kept ? "keep their files" : "start fresh each time"}</DataTableCell>
              </DataTableRow>
            ))}
          </DataTableBody>
        </DataTable>
      )}
      <UploadModule />
      <ImportModule />
    </>
  );
}

export function ErrorBoundary({ error }: Route.ErrorBoundaryProps) {
  return <RouteError error={error} />;
}
