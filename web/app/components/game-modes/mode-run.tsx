import { useMutation } from "@tanstack/react-query";
import { useState } from "react";

import { Confirm } from "~/components/confirm";
import { Button } from "~/components/ui/button";
import { Field, FieldContent, FieldDescription, FieldError, FieldGroup, FieldLabel } from "~/components/ui/field";
import { Input } from "~/components/ui/input";
import { Select, SelectContent, SelectGroup, SelectItem, SelectTrigger, SelectValue } from "~/components/ui/select";
import { Switch } from "~/components/ui/switch";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";
import { numberProblem } from "~/lib/checks";
import { invalidateAll } from "~/lib/queries";
import type { GameMode, NodeInfo } from "~/lib/types";

// ModeRun runs a persistent server: the node it runs on, the switch that turns it on and off, and
// restart. The server keeps its UUID and its folder for good; off stops it and leaves the folder alone.
export function ModeRun({ mode, nodes }: { mode: GameMode; nodes: NodeInfo[] }) {
  const act = useMutation({
    mutationFn: ({ path, body, method = "POST" }: { path: string; body?: unknown; method?: string }) => request(method, `/api/game-modes/${mode.name}${path}`, body),
    onSuccess: () => void invalidateAll(),
    onError: (error) => toast.add({ type: "error", title: `Could not change ${mode.name}`, description: sentence(error) }),
  });
  const items = nodes.map((n) => ({ value: n.id, label: n.name }));
  const id = `${mode.name}-on`;
  const [timeout, setTimeoutText] = useState(String(mode.start_timeout));
  const timeoutProblem = numberProblem(timeout, 30, 3600);
  return (
    <FieldGroup>
      <Field>
        <FieldLabel htmlFor={`${mode.name}-node`}>Node</FieldLabel>
        <Select
          items={items}
          value={mode.node}
          disabled={mode.switched_on || act.isPending}
          onValueChange={(node) => node && act.mutate({ path: "", method: "PATCH", body: { node } })}
        >
          <SelectTrigger id={`${mode.name}-node`} className="w-full">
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
          {mode.switched_on ? "Switch it off to choose another node. Its world stays on the old node." : "Its world lives on this node."}
        </FieldDescription>
      </Field>
      <Field orientation="horizontal">
        <Switch id={id} checked={mode.switched_on} disabled={act.isPending || !mode.node} onCheckedChange={(on) => act.mutate({ path: "/switch", body: { on } })} />
        <FieldContent>
          <FieldLabel htmlFor={id}>{mode.switched_on ? "On" : "Off"}</FieldLabel>
          <FieldDescription>{mode.node ? "Off stops the server and keeps its folder." : "Choose a node first."}</FieldDescription>
        </FieldContent>
        <Confirm
          title={`Restart ${mode.label ?? mode.name}?`}
          description="Its players are sent to the lobby, it saves and stops, and starts again with the active version and the current settings."
          action="Restart"
          onConfirm={() => act.mutate({ path: "/restart" })}
        >
          <Button variant="outline" size="sm" disabled={!mode.switched_on || act.isPending}>
            Restart
          </Button>
        </Confirm>
      </Field>
      <Field data-invalid={timeoutProblem ? true : undefined}>
        <FieldLabel htmlFor={`${mode.name}-timeout`}>Start timeout in seconds</FieldLabel>
        <div className="flex gap-2">
          <Input id={`${mode.name}-timeout`} inputMode="numeric" value={timeout} onChange={(e) => setTimeoutText(e.target.value)} />
          <Button
            variant="outline"
            disabled={act.isPending || timeoutProblem !== undefined || timeout === String(mode.start_timeout)}
            onClick={() => act.mutate({ path: "", method: "PATCH", body: { start_timeout: Number(timeout) } })}
          >
            Save
          </Button>
        </div>
        <FieldError>{timeoutProblem}</FieldError>
        <FieldDescription>A start that is not ready in time is stopped and counts as failed. A large world may need longer.</FieldDescription>
      </Field>
    </FieldGroup>
  );
}
