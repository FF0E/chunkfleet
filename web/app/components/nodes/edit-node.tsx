import { useMutation } from "@tanstack/react-query";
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
import { invalidateAll } from "~/lib/queries";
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
      <FieldDescription>{description}</FieldDescription>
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
              node.facts
                ? `The memory this node's servers may take together, by their limits. The machine has ${size(node.facts.memory_mb)}.`
                : "The memory this node's servers may take together, by their limits.",
              text("memory", "numeric"),
            )}
            {field(
              "address",
              "Game address",
              "Where its servers listen and Velocity reaches them: 127.0.0.1 when Velocity runs on this node, else one of the node's own addresses that Velocity's node can reach.",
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
            <div className="grid grid-cols-2 gap-4">
              {field("min", "Ports from", "Below 32768.", text("min", "numeric"))}
              {field("max", "Ports to", "Included.", text("max", "numeric"))}
            </div>
            {field(
              "core",
              "Core address",
              "Where its agent and bridges reach the core. Empty is the machines address from Settings. A node on the core's own machine sets itself to the core's local address.",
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
                  On when Velocity reaches this node across the internet; off on one machine or a private network.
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
