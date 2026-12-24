import { useQuery } from "@tanstack/react-query";
import { Link } from "react-router";

import {
  DataTable,
  DataTableBody,
  DataTableCell,
  DataTableHead,
  DataTableHeader,
  DataTableRow,
} from "~/components/data-table";
import { PlayerControls } from "~/components/instances/controls";
import { instancesQuery } from "~/lib/queries";
import type { InstanceDetail } from "~/lib/types";

// PlayersTable shows who is on a server. On Velocity's page that is everyone online, with where they are.
export function PlayersTable({ instance }: { instance: InstanceDetail }) {
  const running = useQuery(instancesQuery).data?.running ?? [];
  const everyone = instance.platform === "velocity";
  if (instance.players.length === 0) {
    return (
      <p className="text-sm text-muted-foreground">{everyone ? "Nobody is online." : "Nobody is on this server."}</p>
    );
  }
  return (
    <DataTable>
      <DataTableHeader>
        <DataTableRow>
          <DataTableHead>Player</DataTableHead>
          {everyone && <DataTableHead>Server</DataTableHead>}
          <DataTableHead>
            <span className="sr-only">Controls</span>
          </DataTableHead>
        </DataTableRow>
      </DataTableHeader>
      <DataTableBody>
        {instance.players.map((p) => (
          <DataTableRow key={p.id}>
            <DataTableCell label="Player" className="font-medium">
              {p.name}
            </DataTableCell>
            {everyone && (
              <DataTableCell label="Server">
                {p.instance ? (
                  <Link to={`/instances/${p.instance}`} className="underline-offset-4 hover:underline">
                    {running.find((i) => i.id === p.instance)?.module ?? "Unknown"}
                  </Link>
                ) : (
                  "Connecting"
                )}
              </DataTableCell>
            )}
            <DataTableCell className="text-right">
              <PlayerControls instance={instance} player={p} />
            </DataTableCell>
          </DataTableRow>
        ))}
      </DataTableBody>
    </DataTable>
  );
}
