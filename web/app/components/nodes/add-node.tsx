import { PlusIcon } from "@phosphor-icons/react";
import { useMutation } from "@tanstack/react-query";
import { useState } from "react";

import { InstallCommand } from "~/components/nodes/install-command";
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
import { Field, FieldDescription, FieldError, FieldGroup, FieldLabel } from "~/components/ui/field";
import { Input } from "~/components/ui/input";
import { Spinner } from "~/components/ui/spinner";
import { request, sentence } from "~/lib/api";
import { focusFirst, nameProblem } from "~/lib/checks";
import { invalidateAll } from "~/lib/queries";

// AddNode makes a node in the core and shows the command that installs its agent on the machine.
export function AddNode() {
  const [open, setOpen] = useState(false);
  const [name, setName] = useState("");
  const [problem, setProblem] = useState<string>();
  const add = useMutation({
    mutationFn: (name: string) => request<{ id: string; command: string }>("POST", "/api/nodes", { name }),
    onSuccess: () => void invalidateAll(),
    onError: (error) => {
      setProblem(sentence(error));
      focusFirst(["node-name"]);
    },
  });
  function submit(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const p = nameProblem(name.trim(), "node-1");
    setProblem(p);
    if (p) return focusFirst(["node-name"]);
    add.mutate(name.trim());
  }
  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        setOpen(next);
        if (!next) {
          add.reset();
          setName("");
          setProblem(undefined);
        }
      }}
    >
      <DialogTrigger render={<Button />}>
        <PlusIcon data-icon="inline-start" />
        Add node
      </DialogTrigger>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Add a node</DialogTitle>
          <DialogDescription>
            A node is a machine that runs game servers. Give it a name. You then get one command to run on that machine
            as root. It installs a small program, the agent, which calls the core and starts and stops the servers
            there. The machine the core runs on can be a node too.
          </DialogDescription>
        </DialogHeader>
        {add.data ? (
          <InstallCommand command={add.data.command} />
        ) : (
          <form id="add-node" noValidate onSubmit={submit}>
            <FieldGroup>
              <Field data-invalid={problem ? true : undefined}>
                <FieldLabel htmlFor="node-name">Name</FieldLabel>
                <Input
                  id="node-name"
                  value={name}
                  autoComplete="off"
                  aria-invalid={problem ? true : undefined}
                  onChange={(e) => setName(e.target.value)}
                />
                <FieldError>{problem}</FieldError>
                <FieldDescription>Lowercase words joined by hyphens, such as node-1.</FieldDescription>
              </Field>
            </FieldGroup>
          </form>
        )}
        <DialogFooter>
          {add.data ? (
            <Button onClick={() => setOpen(false)}>Done</Button>
          ) : (
            <Button type="submit" form="add-node" disabled={add.isPending}>
              {add.isPending && <Spinner data-icon="inline-start" />}
              Make the install command
            </Button>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
