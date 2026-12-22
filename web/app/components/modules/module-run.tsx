import { useMutation } from "@tanstack/react-query";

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
export function ModuleRun({ module, nodes }: { module: Module; nodes: NodeInfo[] }) {
  const act = useMutation({
    mutationFn: ({ path, body, method = "POST" }: { path: string; body?: unknown; method?: string }) => request(method, `/api/game-modes/${module.name}${path}`, body),
    onSuccess: () => void invalidateAll(),
    onError: (error) => toast.add({ type: "error", title: `Could not change ${module.name}`, description: sentence(error) }),
  });
  const items = nodes.map((n) => ({ value: n.id, label: n.name }));
  return (
    <Card>
      <CardHeader>
        <CardTitle>Server</CardTitle>
      </CardHeader>
      <CardContent>
        {module.persistent ? (
          <FieldGroup>
            <Field>
              <FieldLabel htmlFor="module-node">Node</FieldLabel>
              <Select
                items={items}
                value={module.node}
                disabled={module.switched_on || act.isPending}
                onValueChange={(node) => node && act.mutate({ path: "", method: "PATCH", body: { node } })}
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
                {module.switched_on ? "Switch it off to choose another node. Its world stays on the old node." : "Its world lives on this node."}
              </FieldDescription>
            </Field>
            <Field orientation="horizontal">
              <Switch id="module-on" checked={module.switched_on} disabled={act.isPending || !module.node} onCheckedChange={(on) => act.mutate({ path: "/switch", body: { on } })} />
              <FieldContent>
                <FieldLabel htmlFor="module-on">{module.switched_on ? "On" : "Off"}</FieldLabel>
                <FieldDescription>{module.node ? "Off stops the server and keeps its folder." : "Choose a node first."}</FieldDescription>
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
        ) : (
          <Alert>
            <AlertDescription>Modules that start a fresh server for every match are run by the scheduler, which comes with stage two.</AlertDescription>
          </Alert>
        )}
      </CardContent>
    </Card>
  );
}
