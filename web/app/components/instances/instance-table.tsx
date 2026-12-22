import { Fragment } from "react";
import { Link } from "react-router";

import { DataTable, DataTableBody, DataTableCell, DataTableHead, DataTableHeader, DataTableRow } from "~/components/data-table";
import { LastEnd, StateBadge } from "~/components/instances/state";
import { ago, fromUnix, mb, percent, short } from "~/lib/format";
import type { RunningInstance } from "~/lib/types";

// InstanceTable shows the running servers in groups, one table for all, so the columns line up. Each
// server opens on its own page, with its players and controls.
export function InstanceTable({ groups, now }: { groups: [string, RunningInstance[]][]; now: number }) {
  return (
    <DataTable>
      <DataTableHeader>
        <DataTableRow>
          <DataTableHead>Server</DataTableHead>
          <DataTableHead>Node</DataTableHead>
          <DataTableHead>State</DataTableHead>
          <DataTableHead>Players</DataTableHead>
          <DataTableHead>Memory</DataTableHead>
          <DataTableHead>CPU</DataTableHead>
          <DataTableHead>Up since</DataTableHead>
          <DataTableHead>Last end</DataTableHead>
        </DataTableRow>
      </DataTableHeader>
      <DataTableBody>
        {groups.map(([group, rows]) => (
          <Fragment key={group}>
            <DataTableRow className="hover:bg-transparent">
              <DataTableCell colSpan={8} className="pt-4 font-heading font-semibold">
                {group}
              </DataTableCell>
            </DataTableRow>
            {rows.map((i) => (
              <DataTableRow key={i.id}>
                <DataTableCell label="Server">
                  <Link to={`/instances/${i.id}`} className="font-medium underline-offset-4 hover:underline">
                    {i.game_mode ?? "Unknown"}
                  </Link>{" "}
                  <code className="text-muted-foreground">{short(i.id)}</code>
                </DataTableCell>
                <DataTableCell label="Node">{i.node_name}</DataTableCell>
                <DataTableCell label="State">
                  <StateBadge instance={i} />
                </DataTableCell>
                <DataTableCell label="Players">{i.players !== null && `${i.players} of ${i.slots ?? "?"}`}</DataTableCell>
                <DataTableCell label="Memory">{i.memory_mb !== null ? mb(i.memory_mb) : ""}</DataTableCell>
                <DataTableCell label="CPU">{i.cpu !== null ? percent(i.cpu) : ""}</DataTableCell>
                <DataTableCell label="Up since">{i.since ? ago(fromUnix(i.since), now) : ""}</DataTableCell>
                <DataTableCell label="Last end">
                  <LastEnd instance={i} now={now} />
                </DataTableCell>
              </DataTableRow>
            ))}
          </Fragment>
        ))}
      </DataTableBody>
    </DataTable>
  );
}
