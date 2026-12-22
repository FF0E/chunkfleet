import { useMutation } from "@tanstack/react-query";

import { Confirm } from "~/components/confirm";
import { EditNode } from "~/components/nodes/edit-node";
import { NewInstallCommand } from "~/components/nodes/install-command";
import { Badge } from "~/components/ui/badge";
import { Button } from "~/components/ui/button";
import { Card, CardAction, CardContent, CardDescription, CardFooter, CardHeader, CardTitle } from "~/components/ui/card";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";
import { mb, percent } from "~/lib/format";
import { invalidateAll } from "~/lib/queries";
import type { Module, NodeInfo } from "~/lib/types";

function Status({ node }: { node: NodeInfo }) {
  if (!node.enrolled) return <Badge variant="outline">Not installed</Badge>;
  if (node.online) return <Badge variant="secondary">Online</Badge>;
  return <Badge variant="destructive">Silent</Badge>;
}

function Row({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="grid grid-cols-[9rem_minmax(0,1fr)] gap-3 py-1">
      <dt className="text-muted-foreground">{label}</dt>
      <dd className="min-w-0 break-words">{children}</dd>
    </div>
  );
}

// NodeCard shows one node: whether its agent calls, the machine, its use, and its settings.
export function NodeCard({ node, modules }: { node: NodeInfo; modules: Module[] }) {
  const remove = useMutation({
    mutationFn: () => request("DELETE", `/api/nodes/${node.id}`),
    onSuccess: () => {
      void invalidateAll();
      toast.add({ type: "success", title: `Removed ${node.name}`, description: "Its agent stops its servers and keeps their folders." });
    },
    onError: (error) => toast.add({ type: "error", title: "Could not remove", description: sentence(error) }),
  });
  const f = node.facts;
  const u = node.usage;
  return (
    <Card>
      <CardHeader>
        <CardTitle>{node.name}</CardTitle>
        <CardDescription>
          {f ? `${f.hostname}, ${f.arch}, ${f.cpus} CPUs, ${mb(f.memory_mb)}` : "Waiting for its agent's first call."}
          {node.agent_version && `, agent ${node.agent_version}`}
        </CardDescription>
        <CardAction>
          <Status node={node} />
        </CardAction>
      </CardHeader>
      <CardContent>
        <dl className="text-sm">
          {u && (
            <Row label="In use">
              CPU {percent(u.cpu)}, memory {mb(u.memory_used_mb)}, disk {mb(u.disk_free_mb)} free of {mb(u.disk_total_mb)}
            </Row>
          )}
          <Row label="Memory budget">
            {mb(node.memory_planned_mb)} planned of {mb(node.memory_mb)}
          </Row>
          <Row label="Servers">{node.instances}</Row>
          <Row label="Game address">
            {node.game_address}, ports {node.port_min} to {node.port_max}
          </Row>
          <Row label="Core address">{node.core_used ?? (node.core_url || "the machines address")}</Row>
          <Row label="Compression">{node.compression ? "On" : "Off"}</Row>
          <Row label="Accepts">{node.accepts.length ? node.accepts.join(", ") : "No module yet"}</Row>
        </dl>
      </CardContent>
      <CardFooter className="flex flex-wrap gap-2">
        <EditNode node={node} modules={modules} />
        <NewInstallCommand id={node.id} name={node.name} />
        <Confirm
          title={`Remove ${node.name}?`}
          description="Its token stops working at once. Its agent then stops every server on it and keeps their folders, worlds included."
          action="Remove node"
          onConfirm={() => remove.mutate()}
        >
          <Button variant="ghost" size="sm" className="ml-auto" disabled={remove.isPending}>
            Remove
          </Button>
        </Confirm>
      </CardFooter>
    </Card>
  );
}
