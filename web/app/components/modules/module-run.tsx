import { useMutation } from "@tanstack/react-query";
import { Link } from "react-router";

import { Confirm } from "~/components/confirm";
import { Alert, AlertDescription } from "~/components/ui/alert";
import { Button } from "~/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "~/components/ui/card";
import { Field, FieldContent, FieldDescription, FieldGroup, FieldLabel } from "~/components/ui/field";
import { Select, SelectContent, SelectGroup, SelectItem, SelectTrigger, SelectValue } from "~/components/ui/select";
import { Switch } from "~/components/ui/switch";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";
import { invalidateAll } from "~/lib/queries";
import type { Module, NodeInfo } from "~/lib/types";

// ModuleRun runs a persistent server: the node it runs on, the switch that turns it on and off, and
// restart. The server keeps its UUID and its folder for good; off stops it and leaves the folder alone.
// With one node there is nothing to choose, and the switch takes that node.
export function ModuleRun({ module, nodes }: { module: Module; nodes: NodeInfo[] }) {
  const act = useMutation({
    mutationFn: ({ path, body, method = "POST" }: { path: string; body?: unknown; method?: string }) =>
      request(method, `/api/modules/${module.name}${path}`, body),
    onSuccess: () => void invalidateAll(),
    onError: (error) =>
      toast.add({ type: "error", title: `Could not change ${module.name}`, description: sentence(error) }),
  });
  const items = nodes.map((n) => ({ value: n.id, label: n.name }));
  const only = nodes.length === 1 ? nodes[0] : undefined;
  const node = module.node ?? only?.id ?? null;
  return (
    <Card>
      <CardHeader>
        <CardTitle>Server</CardTitle>
      </CardHeader>
      <CardContent>
        {!module.persistent ? (
          <Alert>
            <AlertDescription>
              Modules that start a fresh server for every match are run by the scheduler, which comes with stage two.
            </AlertDescription>
          </Alert>
        ) : nodes.length === 0 ? (
          <p className="text-sm text-muted-foreground">
            A server runs on a node, and there is none yet.{" "}
            <Link to="/nodes" className="text-foreground underline underline-offset-4">
              Add a node
            </Link>{" "}
            first.
          </p>
        ) : (
          <FieldGroup>
            <Field>
              <FieldLabel htmlFor="module-node">Node</FieldLabel>
              <Select
                items={items}
                value={node}
                disabled={module.switched_on || act.isPending || Boolean(only && node === only.id)}
                onValueChange={(next) => next && act.mutate({ path: "", method: "PATCH", body: { node: next } })}
              >
                <SelectTrigger id="module-node" className="w-full">
                  <SelectValue placeholder="Choose the node it runs on" />
                </SelectTrigger>
                <SelectContent>
                  <SelectGroup>
                    {items.map((item) => (
                      <SelectItem key={item.value} value={item.value}>
                        {item.label}
                      </SelectItem>
                    ))}
                  </SelectGroup>
                </SelectContent>
              </Select>
              <FieldDescription>
                {only
                  ? "The only node. Its folder lives there."
                  : module.switched_on
                    ? "Switch it off to choose another node. Its world stays on the old node."
                    : "Its folder, with its world, lives on this node."}
              </FieldDescription>
            </Field>
            <Field orientation="horizontal">
              <Switch
                id="module-on"
                checked={module.switched_on}
                disabled={act.isPending || !node}
                onCheckedChange={(on) => act.mutate({ path: "/switch", body: { on } })}
              />
              <FieldContent>
                <FieldLabel htmlFor="module-on">{module.switched_on ? "On" : "Off"}</FieldLabel>
                <FieldDescription>
                  {node ? "Off stops the server and keeps its folder." : "Choose a node first."}
                </FieldDescription>
              </FieldContent>
              <Confirm
                title={`Restart ${module.label ?? module.name}?`}
                description="Its players are sent to the lobby, it saves and stops, and starts again with the active version and the current settings."
                action="Restart"
                onConfirm={() => act.mutate({ path: "/restart" })}
              >
                <Button variant="outline" size="sm" disabled={!module.switched_on || act.isPending}>
                  Restart
                </Button>
              </Confirm>
            </Field>
          </FieldGroup>
        )}
      </CardContent>
    </Card>
  );
}
