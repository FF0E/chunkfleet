import { useMutation, useQuery } from "@tanstack/react-query";
import { useState } from "react";

import { Button } from "~/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "~/components/ui/dialog";
import { Field, FieldContent, FieldDescription, FieldError, FieldGroup, FieldLabel } from "~/components/ui/field";
import { Input } from "~/components/ui/input";
import { Spinner } from "~/components/ui/spinner";
import { Switch } from "~/components/ui/switch";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";
import { addressProblem, focusFirst, ipProblem, numberProblem } from "~/lib/checks";
import { size } from "~/lib/format";
import { invalidateAll, modulesQuery, nodesQuery } from "~/lib/queries";
import type { NodeInfo } from "~/lib/types";

// EditNode sets a node's memory budget, game address, port range, core address and compression.
export function EditNode({ node }: { node: NodeInfo }) {
  const [open, setOpen] = useState(false);
  const initial = () => ({
    memory: String(node.memory_mb),
    address: node.game_address,
    min: String(node.port_min),
    max: String(node.port_max),
    core: node.core_url,
    compression: node.compression,
  });
  const [v, setV] = useState(initial);
  const [tried, setTried] = useState(false);
  // Where Velocity runs decides which game address is right.
  const entrance = useQuery(modulesQuery).data?.find((m) => m.platform === "velocity")?.node;
  const entranceName = useQuery(nodesQuery).data?.find((n) => n.id === entrance)?.name;
  const forVelocity = !entrance
    ? "No Velocity has a node yet."
    : entrance === node.id
      ? "Velocity runs on this node, so 127.0.0.1 is right: Velocity and these servers talk inside the machine."
      : `Velocity runs on ${entranceName}, another machine, so this must be an address of this machine that ${entranceName} can reach, best one on a private network.`;
  const problems = {
    memory: numberProblem(v.memory, 0),
    address: ipProblem(v.address),
    min: numberProblem(v.min, 1024, 32767),
    max: numberProblem(v.max, Number(v.min) || 1024, 32767),
    core: addressProblem(v.core),
  };
  const shown = (key: keyof typeof problems) => (tried ? problems[key] : undefined);
  const save = useMutation({
    mutationFn: () =>
      request("PATCH", `/api/nodes/${node.id}`, {
        memory_mb: Number(v.memory),
        game_address: v.address.trim(),
        port_min: Number(v.min),
        port_max: Number(v.max),
        core_url: v.core.trim(),
        compression: v.compression,
      }),
    onSuccess: () => {
      void invalidateAll();
      setOpen(false);
      toast.add({ type: "success", title: `Saved ${node.name}` });
    },
    onError: (error) => toast.add({ type: "error", title: "Could not save", description: sentence(error) }),
  });
  function submit(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setTried(true);
    const ids = (Object.keys(problems) as (keyof typeof problems)[]).map((k) => problems[k] && `node-${k}`);
    if (ids.some(Boolean)) return focusFirst(ids);
    save.mutate();
  }
  const field = (key: keyof typeof problems, label: string, description: string, input: React.ReactNode) => (
    <Field data-invalid={shown(key) ? true : undefined}>
      <FieldLabel htmlFor={`node-${key}`}>{label}</FieldLabel>
      {input}
      <FieldError>{shown(key)}</FieldError>
      {description && <FieldDescription>{description}</FieldDescription>}
    </Field>
  );
  const text = (key: "memory" | "address" | "min" | "max" | "core", mode: "numeric" | "text" | "url" = "text") => (
    <Input
      id={`node-${key}`}
      inputMode={mode === "numeric" ? "numeric" : undefined}
      type={mode === "url" ? "url" : "text"}
      value={v[key]}
      aria-invalid={shown(key) ? true : undefined}
      onChange={(e) => setV({ ...v, [key]: e.target.value })}
    />
  );
  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        setOpen(next);
        if (next) {
          setV(initial());
          setTried(false);
        }
      }}
    >
      <DialogTrigger render={<Button variant="outline" size="sm" />}>Settings</DialogTrigger>
      <DialogContent className="max-h-[90svh] overflow-y-auto">
        <DialogHeader>
          <DialogTitle>Settings of {node.name}</DialogTitle>
          <DialogDescription>
            Changes reach the node within two seconds; servers take a new address or port at their next start.
          </DialogDescription>
        </DialogHeader>
        <form id={`edit-${node.id}`} noValidate onSubmit={submit}>
          <FieldGroup>
            {field(
              "memory",
              "Memory budget in MB",
              `How much memory the servers on this node may take together. Every server that is switched on counts with its memory limit, and the panel warns when they need more than this.${
                node.facts
                  ? ` The machine has ${size(node.facts.memory_mb)}: leave room for the system, and for the core and the database if they run here too.`
                  : ""
              }`,
              text("memory", "numeric"),
            )}
            {field(
              "address",
              "Game address",
              `The address of this machine on which its game servers listen. Velocity connects to them there, directly and never through Cloudflare. Players never use it. ${forVelocity}`,
              <>
                <Input
                  id="node-address"
                  list="node-addresses"
                  autoComplete="off"
                  value={v.address}
                  aria-invalid={shown("address") ? true : undefined}
                  onChange={(e) => setV({ ...v, address: e.target.value })}
                />
                <datalist id="node-addresses">
                  {["127.0.0.1", ...(node.facts?.addresses ?? [])].map((a) => (
                    <option key={a} value={a} />
                  ))}
                </datalist>
              </>,
            )}
            <div className="flex flex-col gap-2">
              <div className="grid grid-cols-2 gap-4">
                {field("min", "Ports from", "", text("min", "numeric"))}
                {field("max", "Ports to", "", text("max", "numeric"))}
              </div>
              <FieldDescription>
                Every server on this node takes two ports from this range: one where Velocity reaches it, and one on
                which the agent manages it from inside the machine. Only Velocity's machine has to reach them, never the
                internet. Stay below 32768, where Linux begins to hand out ports for outgoing connections.
              </FieldDescription>
            </div>
            {field(
              "core",
              "Core address",
              "Where this node's agent, and the bridge of a Velocity on it, call the core. Empty means the address for machines from Settings, which leads through Cloudflare. A node on the core's own machine has http://127.0.0.1:8740 here: a direct call that does not depend on Cloudflare, which its install command set by itself.",
              text("core", "url"),
            )}
            <Field orientation="horizontal">
              <Switch
                id="node-compression"
                checked={v.compression}
                onCheckedChange={(checked) => setV({ ...v, compression: checked })}
              />
              <FieldContent>
                <FieldLabel htmlFor="node-compression">Compression to Velocity</FieldLabel>
                <FieldDescription>
                  Compresses what travels between Velocity and this node's servers. That saves traffic and costs
                  processor time on both sides, so it is worth it only when the connection crosses the internet. Leave
                  it off on one machine and on a private network.
                </FieldDescription>
              </FieldContent>
            </Field>
          </FieldGroup>
        </form>
        <DialogFooter>
          <Button type="submit" form={`edit-${node.id}`} disabled={save.isPending}>
            {save.isPending && <Spinner data-icon="inline-start" />}
            Save
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
