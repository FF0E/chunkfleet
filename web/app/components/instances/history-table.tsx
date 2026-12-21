import { DataTable, DataTableBody, DataTableCell, DataTableHead, DataTableHeader, DataTableRow } from "~/components/data-table";
import { clock, short } from "~/lib/format";
import type { HistoryEntry } from "~/lib/types";

const kinds: Record<string, string> = { crash: "Crash", out_of_memory: "Out of memory", ended: "Ended" };

// HistoryTable shows past and present instances by UUID: when each began, when and why it ended, and
// what happened to it, such as crashes and memory kills.
export function HistoryTable({ rows }: { rows: HistoryEntry[] }) {
  return (
    <DataTable>
      <DataTableHeader>
        <DataTableRow>
          <DataTableHead>Instance</DataTableHead>
          <DataTableHead>Node</DataTableHead>
          <DataTableHead>Created</DataTableHead>
          <DataTableHead>Ended</DataTableHead>
          <DataTableHead>What happened</DataTableHead>
        </DataTableRow>
      </DataTableHeader>
      <DataTableBody>
        {rows.map((h) => (
          <DataTableRow key={h.id}>
            <DataTableCell label="Instance">
              <span className="font-medium">{h.game_mode}</span> <code className="text-muted-foreground">{short(h.id)}</code>
            </DataTableCell>
            <DataTableCell label="Node">{h.node_name ?? ""}</DataTableCell>
            <DataTableCell label="Created">{clock(h.created_at)}</DataTableCell>
            <DataTableCell label="Ended">{h.ended_at ? `${clock(h.ended_at)}${h.end_reason ? `: ${h.end_reason}` : ""}` : "Still in use"}</DataTableCell>
            <DataTableCell label="What happened">
              {h.events.length > 0 && (
                <ul className="flex flex-col gap-0.5">
                  {h.events.slice(0, 5).map((e) => (
                    <li key={`${e.at}-${e.kind}`}>
                      {kinds[e.kind] ?? e.kind} at {clock(e.at)}: {e.detail}
                    </li>
                  ))}
                </ul>
              )}
            </DataTableCell>
          </DataTableRow>
        ))}
      </DataTableBody>
    </DataTable>
  );
}
