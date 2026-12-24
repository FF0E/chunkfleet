import { Link } from "react-router";

import {
  DataTable,
  DataTableBody,
  DataTableCell,
  DataTableHead,
  DataTableHeader,
  DataTableRow,
} from "~/components/data-table";
import { ServerBadge } from "~/components/instances/state";
import { Badge } from "~/components/ui/badge";
import { size } from "~/lib/format";
import type { Module, NodeInfo, RunningInstance } from "~/lib/types";

function State({ module, server }: { module: Module; server?: RunningInstance }) {
  return (
    <span className="flex flex-wrap gap-1">
      <ServerBadge server={server} switchedOn={module.switched_on} />
      {server?.stale && module.switched_on && <Badge variant="outline">Restart due</Badge>}
      {module.missing.length > 0 && <Badge variant="destructive">Needs settings</Badge>}
    </span>
  );
}

// ModuleTable is the inventory: every module that runs a server, with what it runs on and how its server
// does. Each opens on its own page, with its settings and versions.
export function ModuleTable({
  modules,
  nodes,
  running,
}: {
  modules: Module[];
  nodes: NodeInfo[];
  running: RunningInstance[];
}) {
  return (
    <DataTable>
      <DataTableHeader>
        <DataTableRow>
          <DataTableHead>Module</DataTableHead>
          <DataTableHead>Runs on</DataTableHead>
          <DataTableHead>Node</DataTableHead>
          <DataTableHead>State</DataTableHead>
          <DataTableHead>Players</DataTableHead>
          <DataTableHead>Memory limit</DataTableHead>
        </DataTableRow>
      </DataTableHeader>
      <DataTableBody>
        {modules.map((m) => {
          const server = running.find((i) => i.id === m.instance);
          return (
            <DataTableRow key={m.name}>
              <DataTableCell label="Module">
                <span className="flex flex-wrap items-center gap-x-2 gap-y-1">
                  <Link to={`/modules/${m.name}`} className="font-medium underline-offset-4 hover:underline">
                    {m.label ?? m.name}
                  </Link>
                  {m.label && (
                    <code translate="no" className="text-muted-foreground">
                      {m.name}
                    </code>
                  )}
                  {m.lobby && <Badge variant="outline">Lobby</Badge>}
                </span>
              </DataTableCell>
              <DataTableCell label="Runs on">{m.platform && `${m.platform} ${m.version ?? ""}`}</DataTableCell>
              <DataTableCell label="Node">{nodes.find((n) => n.id === m.node)?.name ?? "Not chosen"}</DataTableCell>
              <DataTableCell label="State">
                <State module={m} server={server} />
              </DataTableCell>
              <DataTableCell label="Players">
                {server?.players ?? 0} of {m.slots}
              </DataTableCell>
              <DataTableCell label="Memory limit">{size(m.memory_mb)}</DataTableCell>
            </DataTableRow>
          );
        })}
      </DataTableBody>
    </DataTable>
  );
}
