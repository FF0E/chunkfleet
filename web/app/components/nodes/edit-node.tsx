import { useMutation } from "@tanstack/react-query";
import { useState } from "react";

import { Button } from "~/components/ui/button";
import { Checkbox } from "~/components/ui/checkbox";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle, DialogTrigger } from "~/components/ui/dialog";
import { Field, FieldContent, FieldDescription, FieldError, FieldGroup, FieldLabel, FieldLegend, FieldSet } from "~/components/ui/field";
import { Input } from "~/components/ui/input";
import { Spinner } from "~/components/ui/spinner";
import { Switch } from "~/components/ui/switch";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";
import { addressProblem, focusFirst, ipProblem, numberProblem } from "~/lib/checks";
import { invalidateAll } from "~/lib/queries";
import type { GameMode, NodeInfo } from "~/lib/types";

// EditNode sets a node's memory budget, game address, port range, core address, compression and the
// game modes it accepts.
export function EditNode({ node, modes }: { node: NodeInfo; modes: GameMode[] }) {
  const [open, setOpen] = useState(false);
  const initial = () => ({
    memory: String(node.memory_mb),
    address: node.game_address,
    min: String(node.port_min),
    max: String(node.port_max),
    core: node.core_url,
    compression: node.compression,
    accepts: node.accepts,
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
        accepts: v.accepts,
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
  const runnable = modes.filter((m) => !m.layer);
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
          <DialogDescription>Changes reach the node within two seconds; servers take a new address or port at their next start.</DialogDescription>
        </DialogHeader>
        <form id={`edit-${node.id}`} noValidate onSubmit={submit}>
          <FieldGroup>
            {field("memory", "Memory budget in MB", "The memory this node's servers may take together, by their limits.", text("memory", "numeric"))}
            {field(
              "address",
              "Game address",
              node.facts?.addresses.length
                ? `Where its servers listen and Velocity reaches them. The node reports ${node.facts.addresses.join(", ")}; use 127.0.0.1 when Velocity runs on this node.`
                : "Where its servers listen and Velocity reaches them; 127.0.0.1 when Velocity runs on this node.",
              text("address"),
            )}
            <div className="grid grid-cols-2 gap-4">
              {field("min", "Ports from", "Below 32768.", text("min", "numeric"))}
              {field("max", "Ports to", "Included.", text("max", "numeric"))}
            </div>
            {field("core", "Core address", "Leave empty for the machines address from Settings; on the core's own machine use http://127.0.0.1:8740.", text("core", "url"))}
            <Field orientation="horizontal">
              <Switch id="node-compression" checked={v.compression} onCheckedChange={(checked) => setV({ ...v, compression: checked })} />
              <FieldContent>
                <FieldLabel htmlFor="node-compression">Compression to Velocity</FieldLabel>
                <FieldDescription>On when Velocity reaches this node across the internet; off on one machine or a private network.</FieldDescription>
              </FieldContent>
            </Field>
            {runnable.length > 0 && (
              <FieldSet>
                <FieldLegend variant="label">Game modes it accepts</FieldLegend>
                {runnable.map((m) => (
                  <Field key={m.name} orientation="horizontal">
                    <Checkbox
                      id={`accept-${node.id}-${m.name}`}
                      checked={v.accepts.includes(m.name)}
                      onCheckedChange={(checked) => setV({ ...v, accepts: checked ? [...v.accepts, m.name] : v.accepts.filter((n) => n !== m.name) })}
                    />
                    <FieldLabel htmlFor={`accept-${node.id}-${m.name}`} className="font-normal">
                      {m.label ?? m.name}
                    </FieldLabel>
                  </Field>
                ))}
              </FieldSet>
            )}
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
