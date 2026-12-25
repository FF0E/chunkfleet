import { useMutation } from "@tanstack/react-query";

import { Confirm } from "~/components/confirm";
import { CopyButton } from "~/components/copy-button";
import { EditNode } from "~/components/nodes/edit-node";
import { NewInstallCommand } from "~/components/nodes/install-command";
import { Badge } from "~/components/ui/badge";
import { Button } from "~/components/ui/button";
import {
  Card,
  CardAction,
  CardContent,
  CardDescription,
  CardFooter,
  CardHeader,
  CardTitle,
} from "~/components/ui/card";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";
import { percent, size, used } from "~/lib/format";
import { invalidateAll } from "~/lib/queries";
import type { NodeInfo } from "~/lib/types";
import { wayToCore } from "~/lib/ways";

function Status({ node }: { node: NodeInfo }) {
  if (!node.enrolled) return <Badge variant="outline">Not installed</Badge>;
  if (node.online) return <Badge variant="secondary">Online</Badge>;
  return <Badge variant="destructive">Silent</Badge>;
}

function Row({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="grid grid-cols-[8rem_minmax(0,1fr)] gap-3 py-1">
      <dt className="text-muted-foreground">{label}</dt>
      <dd className="min-w-0 break-words">{children}</dd>
    </div>
  );
}

// NodeCard shows one node: whether its agent calls, the machine, its use, and its settings. An agent of
// another build than the core's comes with the command that updates it.
export function NodeCard({ node }: { node: NodeInfo }) {
  const remove = useMutation({
    mutationFn: () => request("DELETE", `/api/nodes/${node.id}`),
    onSuccess: () => {
      void invalidateAll();
      toast.add({
        type: "success",
        title: `Removed ${node.name}`,
        description: "Its agent stops its servers and keeps their folders.",
      });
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
          {f
            ? `${f.hostname}, ${f.arch}, ${f.cpus} CPUs, ${size(f.memory_mb)}`
            : "Run its install command on the machine. It appears here within seconds."}
          {node.agent_version && `, agent ${node.agent_version}`}
        </CardDescription>
        <CardAction>
          <Status node={node} />
        </CardAction>
      </CardHeader>
      {node.enrolled && (
        <CardContent>
          <dl className="text-sm">
            {u && f && (
              <Row label="In use">
                CPU {percent(u.cpu)}, memory {used(u.memory_used_mb, f.memory_mb)}, disk {size(u.disk_free_mb)} free of{" "}
                {size(u.disk_total_mb)}
              </Row>
            )}
            <Row label="Memory budget">{used(node.memory_planned_mb, node.memory_mb)} taken by its servers' limits</Row>
            <Row label="Servers">{node.instances}</Row>
            <Row label="Game address">
              {node.game_address}, ports {node.port_min} to {node.port_max}.{" "}
              <span className="text-muted-foreground">Velocity reaches its servers here, directly.</span>
            </Row>
            <Row label="Calls the core at">
              {node.core_used ? (
                <>
                  {node.core_used}, <span className="text-muted-foreground">{wayToCore(node.core_used)}.</span>
                </>
              ) : (
                node.core_url || "The address for machines"
              )}
            </Row>
            {node.compression && <Row label="Compression">On, between Velocity and its servers</Row>}
            {node.update_command && (
              <Row label="Update">
                <span className="flex flex-col items-start gap-1.5">
                  <span>
                    Its agent is another build than the core. This command on the machine updates it; its servers keep
                    running.
                  </span>
                  <code translate="no" className="bg-muted px-1.5 py-1 text-xs break-all select-all">
                    {node.update_command}
                  </code>
                  <CopyButton text={node.update_command} />
                </span>
              </Row>
            )}
          </dl>
        </CardContent>
      )}
      <CardFooter className="flex flex-wrap gap-2">
        {node.enrolled && <EditNode node={node} />}
        <NewInstallCommand id={node.id} name={node.name} />
        <Confirm
          title={`Remove ${node.name}?`}
          description="Its token stops working at once. Its agent then stops every server on it and keeps their folders, worlds included. A module that ran here is switched off, and starts a fresh world on the node it gets next."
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
