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

// ModuleRun runs a persistent server: the node it runs on, the switch that turns it on and off, restart,
// and whether it is the lobby. The server keeps its UUID and its folder for good; off stops it and leaves
// the folder alone. With one node there is nothing to choose, and the switch takes that node. `lobby` is the
// name of the module that is the lobby now.
export function ModuleRun({ module, nodes, lobby }: { module: Module; nodes: NodeInfo[]; lobby?: string }) {
  const act = useMutation({
    mutationFn: ({ path, body, method = "POST" }: { path: string; body?: unknown; method?: string }) =>
      request(method, `/api/modules/${module.name}${path}`, body),
    onSuccess: () => void invalidateAll(),
    onError: (error) =>
      toast.add({ type: "error", title: `Could not change ${module.name}`, description: sentence(error) }),
  });
  const makeLobby = useMutation({
    mutationFn: () => request("PATCH", "/api/settings", { lobby: module.name }),
    onSuccess: () => void invalidateAll(),
    onError: (error) => toast.add({ type: "error", title: "Could not change the lobby", description: sentence(error) }),
  });
  const velocity = module.platform === "velocity";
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
                  ? "The machine this server runs on. There is only one node, so there is nothing to choose."
                  : module.switched_on
                    ? "The machine this server runs on. Switch the server off to choose another. Its folder does not move: the new node starts a fresh one."
                    : "The machine this server runs on. Its folder, with its world, is made there and stays there."}
                {velocity &&
                  ` Velocity is the way into the network: players connect to this machine, on port ${module.port ?? 25565}, which must be open to the internet there.`}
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
                  {node
                    ? "On starts the server and keeps it running: it comes back after a crash and after a reboot. Off stops it and keeps its folder."
                    : "Choose a node first."}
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
            {!velocity && (
              <Field>
                <FieldLabel>Lobby</FieldLabel>
                {module.lobby ? (
                  <FieldDescription>
                    This is the lobby. Players land here when they join the network, /lobby brings them back, and so
                    does a server that stops while they are on it.
                  </FieldDescription>
                ) : (
                  <>
                    <FieldDescription>
                      {lobby
                        ? `The lobby is ${lobby}: players land there when they join, and /lobby brings them back.`
                        : "The network has no lobby yet, so players who join have nowhere to land."}
                    </FieldDescription>
                    <Confirm
                      title={`Make ${module.label ?? module.name} the lobby?`}
                      description={`Players will land here when they join, and /lobby will bring them here${lobby ? `, in place of ${lobby}` : ""}. It takes effect at once.`}
                      action="Make it the lobby"
                      onConfirm={() => makeLobby.mutate()}
                    >
                      <Button variant="outline" size="sm" className="self-start" disabled={makeLobby.isPending}>
                        Make this the lobby
                      </Button>
                    </Confirm>
                  </>
                )}
              </Field>
            )}
          </FieldGroup>
        )}
      </CardContent>
    </Card>
  );
}
