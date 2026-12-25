import { Fragment } from "react";
import { Link } from "react-router";

import { LastEnd, StateBadge } from "~/components/instances/state";
import { Badge } from "~/components/ui/badge";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "~/components/ui/table";
import { ago, fromUnix, percent, size, ticks, used } from "~/lib/format";
import type { RunningInstance } from "~/lib/types";

// Velocity first, since everything depends on it, then by name.
function inOrder(rows: RunningInstance[]) {
  const name = (i: RunningInstance) => i.label ?? i.module ?? "";
  return [...rows].sort(
    (a, b) => Number(b.platform === "velocity") - Number(a.platform === "velocity") || name(a).localeCompare(name(b)),
  );
}

// With servers on several nodes they stand under their node. On one node the list needs no headings.
function byNode(rows: RunningInstance[]): [string | null, RunningInstance[]][] {
  const nodes = [...new Set(rows.map((i) => i.node_name ?? "Unknown node"))].sort();
  if (nodes.length < 2) return [[null, inOrder(rows)]];
  return nodes.map((node) => [node, inOrder(rows.filter((i) => (i.node_name ?? "Unknown node") === node))]);
}

function Name({ instance }: { instance: RunningInstance }) {
  return (
    <Link to={`/instances/${instance.id}`} className="font-medium underline-offset-4 hover:underline">
      {instance.label ?? instance.module ?? "Unknown"}
    </Link>
  );
}

function State({ instance }: { instance: RunningInstance }) {
  return (
    <span className="flex flex-wrap gap-1">
      <StateBadge instance={instance} />
      {instance.stale && <Badge variant="outline">Restart due</Badge>}
    </span>
  );
}

const players = (i: RunningInstance) => (i.players !== null ? `${i.players} of ${i.slots ?? "?"}` : "");
const pace = (i: RunningInstance) => (i.ticks !== null ? ticks(i.ticks) : "");
const memory = (i: RunningInstance) =>
  i.memory_mb === null ? "" : i.memory_limit_mb ? used(i.memory_mb, i.memory_limit_mb) : size(i.memory_mb);

// InstanceTable shows the servers that run: how each does, who is on it, and what it uses of its limits.
// Each opens on its own page, with its players, controls and log. On a narrow screen every server is
// two lines, so that a phone shows the whole network at a glance.
export function InstanceTable({ rows, now }: { rows: RunningInstance[]; now: number }) {
  const groups = byNode(rows);
  return (
    <div className="@container">
      <ul className="flex flex-col @3xl:hidden">
        {groups.map(([node, servers]) => (
          <Fragment key={node ?? ""}>
            {node && <li className="pt-4 pb-1 font-heading text-sm font-semibold">{node}</li>}
            {servers.map((i) => (
              <li key={i.id} className="flex flex-col gap-1 border-b py-2 text-sm">
                <span className="flex flex-wrap items-center justify-between gap-2">
                  <Name instance={i} />
                  <State instance={i} />
                </span>
                <span className="text-muted-foreground">
                  {[
                    players(i) && `${players(i)} players`,
                    memory(i),
                    i.cpu !== null && `${percent(i.cpu)} CPU`,
                    pace(i) && `${pace(i)} ticks`,
                  ]
                    .filter(Boolean)
                    .join(" · ")}
                </span>
                <span className="empty:hidden">
                  <LastEnd instance={i} now={now} />
                </span>
              </li>
            ))}
          </Fragment>
        ))}
      </ul>
      <Table className="hidden @3xl:table">
        <TableHeader>
          <TableRow>
            <TableHead className="text-muted-foreground">Server</TableHead>
            <TableHead className="text-muted-foreground">State</TableHead>
            <TableHead className="text-muted-foreground">Ticks</TableHead>
            <TableHead className="text-muted-foreground">Players</TableHead>
            <TableHead className="text-muted-foreground">Memory</TableHead>
            <TableHead className="text-muted-foreground">CPU</TableHead>
            <TableHead className="text-muted-foreground">Up since</TableHead>
            <TableHead className="text-muted-foreground">Last end</TableHead>
          </TableRow>
        </TableHeader>
        <TableBody>
          {groups.map(([node, servers]) => (
            <Fragment key={node ?? ""}>
              {node && (
                <TableRow className="hover:bg-transparent">
                  <TableCell colSpan={8} className="pt-4 font-heading font-semibold">
                    {node}
                  </TableCell>
                </TableRow>
              )}
              {servers.map((i) => (
                <TableRow key={i.id} className="align-top">
                  <TableCell>
                    <Name instance={i} />
                  </TableCell>
                  <TableCell>
                    <State instance={i} />
                  </TableCell>
                  <TableCell>{pace(i)}</TableCell>
                  <TableCell>{players(i)}</TableCell>
                  <TableCell>{memory(i)}</TableCell>
                  <TableCell>{i.cpu !== null ? percent(i.cpu) : ""}</TableCell>
                  <TableCell>{i.since ? ago(fromUnix(i.since), now) : ""}</TableCell>
                  <TableCell className="whitespace-normal">
                    <LastEnd instance={i} now={now} />
                  </TableCell>
                </TableRow>
              ))}
            </Fragment>
          ))}
        </TableBody>
      </Table>
    </div>
  );
}
