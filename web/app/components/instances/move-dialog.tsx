import { useMutation, useQueryClient, useSuspenseQuery } from "@tanstack/react-query";
import { useState } from "react";

import { Button } from "~/components/ui/button";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "~/components/ui/dialog";
import { Field, FieldError, FieldLabel } from "~/components/ui/field";
import { Select, SelectContent, SelectGroup, SelectItem, SelectTrigger, SelectValue } from "~/components/ui/select";
import { Spinner } from "~/components/ui/spinner";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";
import { focusFirst } from "~/lib/checks";
import { machinesQuery } from "~/lib/queries";
import type { Instance } from "~/lib/types";

// MoveDialog moves a kept instance with its folder to the machine the admin
// picks, or calls off a move that waits when the admin picks its own machine.
export function MoveDialog({ instance }: { instance: Instance }) {
  const queryClient = useQueryClient();
  const { data: machines } = useSuspenseQuery(machinesQuery);
  const [open, setOpen] = useState(false);
  const [machine, setMachine] = useState<string | null>(null);
  const [problem, setProblem] = useState("");
  const move = useMutation({
    mutationFn: (to: string) => request<Instance>("POST", `/v1/instances/${encodeURIComponent(instance.name)}/move`, { machine: to }),
    onSuccess: (_, to) => {
      setOpen(false);
      toast.add(
        to === instance.machine
          ? { type: "success", title: `Called off the move of ${instance.name}`, description: `It stays on ${to}.` }
          : { type: "success", title: `Moving ${instance.name} to ${to}`, description: "It stops here, and starts there once its folder has arrived." },
      );
    },
    onError: (error) => {
      setProblem(sentence(error));
      focusFirst([`move-${instance.name}-machine`]);
    },
    onSettled: () =>
      Promise.all([
        queryClient.invalidateQueries({ queryKey: ["instances"] }),
        queryClient.invalidateQueries({ queryKey: ["notices"] }),
      ]),
  });

  const items = [
    { label: "Pick a machine", value: null },
    ...machines.map((m) => ({ label: m.name === instance.machine ? `${m.name}, its own` : m.name, value: m.name })),
  ];

  function submit(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (machine !== null && (machine !== instance.machine || instance.move_to)) {
      move.mutate(machine);
      return;
    }
    setProblem(machine === null ? "Pick the machine it goes to." : `It is on ${machine} already.`);
    focusFirst([`move-${instance.name}-machine`]);
  }

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        setOpen(next);
        setMachine(null);
        setProblem("");
      }}
    >
      <DialogTrigger render={<Button variant="outline" size="xs" />}>Move</DialogTrigger>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Move {instance.name}?</DialogTitle>
          <DialogDescription>
            It stops, its folder goes through the panel to the other machine, and it starts there. Its old folder stays
            behind. Its own machine, {instance.machine}, calls off a move that waits.
          </DialogDescription>
        </DialogHeader>
        <form id={`move-${instance.name}`} noValidate onSubmit={submit}>
          <Field data-invalid={problem !== "" || undefined}>
            <FieldLabel htmlFor={`move-${instance.name}-machine`}>To the machine</FieldLabel>
            <Select
              items={items}
              value={machine}
              onValueChange={(value) => {
                setMachine(value);
                setProblem("");
              }}
            >
              <SelectTrigger id={`move-${instance.name}-machine`} className="w-full" aria-invalid={problem !== "" || undefined}>
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectGroup>
                  {items.map((item) => (
                    <SelectItem key={item.label} value={item.value}>
                      {item.label}
                    </SelectItem>
                  ))}
                </SelectGroup>
              </SelectContent>
            </Select>
            <FieldError>{problem}</FieldError>
          </Field>
        </form>
        <DialogFooter>
          <DialogClose render={<Button variant="outline" />}>Cancel</DialogClose>
          <Button type="submit" form={`move-${instance.name}`} disabled={move.isPending}>
            {move.isPending && <Spinner data-icon="inline-start" />}
            {move.isPending ? "Moving…" : "Move"}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
