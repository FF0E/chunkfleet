import { PackageIcon } from "@phosphor-icons/react";
import { useSuspenseQuery } from "@tanstack/react-query";
import { Link } from "react-router";

import { ImportModule, UploadModule } from "~/components/modules/add-module";
import { ModuleTable } from "~/components/modules/module-table";
import { Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from "~/components/ui/empty";
import { instancesQuery, load, modulesQuery, nodesQuery, queryClient } from "~/lib/queries";

export function clientLoader() {
  return load(queryClient.query(modulesQuery), queryClient.query(nodesQuery), queryClient.query(instancesQuery));
}

export default function Modules() {
  const modules = useSuspenseQuery({ ...modulesQuery, refetchInterval: 10_000 }).data;
  const { running } = useSuspenseQuery({ ...instancesQuery, refetchInterval: 2_000 }).data;
  const nodes = useSuspenseQuery(nodesQuery).data;
  // The buttons that add modules stand in one place whether there are modules or not: the dialog that shows
  // what an import did must not go away when the first module appears on the page behind it.
  // Velocity first, then the menu's order, then by name.
  const runnable = modules
    .filter((m) => !m.layer)
    .sort(
      (a, b) =>
        Number(b.platform === "velocity") - Number(a.platform === "velocity") ||
        (a.order ?? 0) - (b.order ?? 0) ||
        a.name.localeCompare(b.name),
    );
  const layers = modules.filter((m) => m.layer);
  const add = (
    <div className="flex flex-wrap gap-2">
      <UploadModule />
      <ImportModule />
    </div>
  );
  return (
    <>
      <title>Modules</title>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h1 className="font-heading text-lg font-semibold">Modules</h1>
        {add}
      </div>
      {modules.length === 0 ? (
        <Empty className="border">
          <EmptyHeader>
            <EmptyMedia variant="icon">
              <PackageIcon />
            </EmptyMedia>
            <EmptyTitle>No modules yet</EmptyTitle>
            <EmptyDescription>
              A module is something to run: Velocity, which lets players into the network, a lobby, a survival world. It
              comes as a zip. The README of chunkfleet-modules has a link for each module of a first network, and Import
              from addresses takes them all at once.
            </EmptyDescription>
          </EmptyHeader>
        </Empty>
      ) : (
        <ModuleTable modules={runnable} nodes={nodes} running={running} />
      )}
      {layers.length > 0 && (
        <section className="flex flex-col gap-2">
          <h2 className="font-heading text-base font-semibold">Shared layers</h2>
          <p className="text-sm text-muted-foreground">
            A shared layer runs no server. Its files, such as a plugin that several servers need, are copied into every
            module that names it, before that module's own files.
          </p>
          <ul className="flex flex-col gap-1 text-sm">
            {layers.map((l) => (
              <li key={l.name}>
                <Link to={`/modules/${l.name}`} className="font-medium underline-offset-4 hover:underline">
                  {l.name}
                </Link>
              </li>
            ))}
          </ul>
        </section>
      )}
    </>
  );
}
