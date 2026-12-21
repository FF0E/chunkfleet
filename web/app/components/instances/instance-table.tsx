import { Fragment } from "react";

import { InstanceActions } from "~/components/instances/instance-actions";
import { DataTable, DataTableBody, DataTableCell, DataTableHead, DataTableHeader, DataTableRow } from "~/components/data-table";
import { Badge } from "~/components/ui/badge";
import { ago, fromUnix, mb, percent, short } from "~/lib/format";
import type { RunningInstance } from "~/lib/types";

// What a server's state means in a few words. A server on a silent node keeps its last state: silence
// is not a stop.
function State({ i }: { i: RunningInstance }) {
  if (i.silent) return <Badge variant="destructive">Node silent</Badge>;
  switch (i.state) {
    case "running":
      return <Badge variant="secondary">Running</Badge>;
    case "starting":
      return <Badge variant="outline">Starting</Badge>;
    case "preparing":
      return <Badge variant="outline">Preparing</Badge>;
    case "stopping":
      return <Badge variant="outline">Stopping</Badge>;
    case "failed":
      return <Badge variant="destructive">Failed</Badge>;
    case "ended":
      return <Badge variant="outline">Ended</Badge>;
    default:
      return <Badge variant="outline">Off</Badge>;
  }
}

function LastExit({ i, now }: { i: RunningInstance; now: number }) {
  if (i.error) return <span className="text-destructive">{i.error}</span>;
  if (!i.last_exit) return null;
  const when = ago(fromUnix(i.last_exit.at), now);
  if (i.last_exit.kind === "out_of_memory") return <span className="text-destructive">Killed for using too much memory, {when}</span>;
  if (i.last_exit.kind === "crash")
    return (
      <span className="text-destructive">
        Crashed {when}: {i.last_exit.detail}
      </span>
    );
  return <span className="text-muted-foreground">Stopped {when}</span>;
}

// InstanceTable shows the running servers in groups, one table for all, so the columns line up.
export function InstanceTable({ groups, now, velocityModes }: { groups: [string, RunningInstance[]][]; now: number; velocityModes: Set<string> }) {
  return (
    <DataTable>
      <DataTableHeader>
        <DataTableRow>
          <DataTableHead>Server</DataTableHead>
          <DataTableHead>Node</DataTableHead>
          <DataTableHead>State</DataTableHead>
          <DataTableHead>Players</DataTableHead>
          <DataTableHead>Port</DataTableHead>
          <DataTableHead>Memory</DataTableHead>
          <DataTableHead>CPU</DataTableHead>
          <DataTableHead>Up since</DataTableHead>
          <DataTableHead>Last end</DataTableHead>
          <DataTableHead>
            <span className="sr-only">Actions</span>
          </DataTableHead>
        </DataTableRow>
      </DataTableHeader>
      <DataTableBody>
        {groups.map(([group, rows]) => (
          <Fragment key={group}>
            <DataTableRow className="hover:bg-transparent">
              <DataTableCell colSpan={10} className="pt-4 font-heading font-semibold">
                {group}
              </DataTableCell>
            </DataTableRow>
            {rows.map((i) => (
              <DataTableRow key={i.id}>
                <DataTableCell label="Server">
                  <span className="font-medium">{i.game_mode ?? "Unknown"}</span> <code className="text-muted-foreground">{short(i.id)}</code>
                </DataTableCell>
                <DataTableCell label="Node">{i.node_name}</DataTableCell>
                <DataTableCell label="State">
                  <State i={i} />
                </DataTableCell>
                <DataTableCell label="Players">{i.players ?? ""}</DataTableCell>
                <DataTableCell label="Port">{i.port ?? ""}</DataTableCell>
                <DataTableCell label="Memory">{i.memory_mb !== null ? mb(i.memory_mb) : ""}</DataTableCell>
                <DataTableCell label="CPU">{i.cpu !== null ? percent(i.cpu) : ""}</DataTableCell>
                <DataTableCell label="Up since">{i.since ? ago(fromUnix(i.since), now) : ""}</DataTableCell>
                <DataTableCell label="Last end">
                  <LastExit i={i} now={now} />
                </DataTableCell>
                <DataTableCell className="text-right">
                  <InstanceActions instance={i} velocity={i.game_mode !== null && velocityModes.has(i.game_mode)} />
                </DataTableCell>
              </DataTableRow>
            ))}
          </Fragment>
        ))}
      </DataTableBody>
    </DataTable>
  );
}
