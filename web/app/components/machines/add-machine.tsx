import { KeyIcon } from "@phosphor-icons/react";
import { useMutation, useQueryClient, useSuspenseQuery } from "@tanstack/react-query";
import { useState } from "react";

import { Alert, AlertDescription, AlertTitle } from "~/components/ui/alert";
import { Button } from "~/components/ui/button";
import { Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle } from "~/components/ui/card";
import { Field, FieldDescription, FieldError, FieldGroup, FieldLabel } from "~/components/ui/field";
import { Input } from "~/components/ui/input";
import { Spinner } from "~/components/ui/spinner";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";
import { focusFirst, nameProblem, portProblem } from "~/lib/checks";
import { machinesQuery } from "~/lib/queries";
import type { Machine } from "~/lib/types";

type Problems = { name?: string; portMin?: string; portMax?: string; form?: string };

const installScript = "https://raw.githubusercontent.com/FF0E/chunkfleet/main/scripts/install.sh";

// AddMachine adds a machine, and shows its token, which the panel shows only
// this once, while the machine is there.
export function AddMachine() {
  const queryClient = useQueryClient();
  const { data: machines } = useSuspenseQuery(machinesQuery);
  const [name, setName] = useState("");
  const [portMin, setPortMin] = useState("");
  const [portMax, setPortMax] = useState("");
  const [problems, setProblems] = useState<Problems>({});
  const [added, setAdded] = useState<Machine | null>(null);
  // Where the new machine reaches the panel: the browser's address unless the admin gives another, such as the
  // panel's address on a private network, since a browser may come through a tunnel.
  const [panel, setPanel] = useState(window.location.origin);
  const add = useMutation({
    mutationFn: (machine: { name: string; port_min: number; port_max: number }) => request<Machine>("POST", "/v1/machines", machine),
    onSuccess: (machine) => {
      setAdded(machine);
      setName("");
      setPortMin("");
      setPortMax("");
      toast.add({ type: "success", title: `Machine ${machine.name} added`, description: "Its token shows above the form." });
    },
    onError: (error) => {
      setProblems({ form: sentence(error) });
      focusFirst(["machine-name"]);
    },
    onSettled: () =>
      Promise.all([
        queryClient.invalidateQueries({ queryKey: ["machines"] }),
        queryClient.invalidateQueries({ queryKey: ["notices"] }),
      ]),
  });

  function submit(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const found: Problems = {
      name: nameProblem(name.trim(), "main"),
      portMin: portProblem(portMin),
      portMax: portProblem(portMax),
    };
    if (!found.portMin && !found.portMax && Number(portMin || 30066) > Number(portMax || 30999)) {
      found.portMax = "The last port comes after the first.";
    }
    setProblems(found);
    focusFirst([found.name && "machine-name", found.portMin && "port-min", found.portMax && "port-max"]);
    if (Object.values(found).some(Boolean)) return;
    add.mutate({ name: name.trim(), port_min: Number(portMin), port_max: Number(portMax) });
  }

  return (
    <div className="flex flex-col gap-4">
      {added?.token && machines.some((machine) => machine.name === added.name) && (
        <Alert>
          <KeyIcon />
          <AlertTitle>The token of machine {added.name}, shown only this once</AlertTitle>
          <AlertDescription className="flex min-w-0 flex-col gap-3">
            <p>
              Run this on the machine as root. It installs the agent, which connects to the panel at the address below.
              It holds the token, so paste it only there.
            </p>
            <pre className="bg-muted p-2 font-mono break-all whitespace-pre-wrap text-foreground select-all">
              {`curl -fsSL ${installScript} | sudo sh -s agent ${panel.trim() || "PANEL"} ${added.token}`}
            </pre>
            <Field>
              <FieldLabel htmlFor="panel-address">The panel's address for that machine</FieldLabel>
              <Input
                id="panel-address"
                autoComplete="off"
                spellCheck={false}
                value={panel}
                onChange={(event) => setPanel(event.target.value)}
              />
              <FieldDescription>Such as http://10.0.0.1:8080 on a private network, where the panel listens.</FieldDescription>
            </Field>
            <p>Or put the token in the agent's settings file, which only the agent's user may read:</p>
            <pre className="overflow-x-auto bg-muted p-2 font-mono text-foreground select-all">token = "{added.token}"</pre>
          </AlertDescription>
        </Alert>
      )}
      <Card>
        <CardHeader>
          <CardTitle>Add a machine</CardTitle>
          <CardDescription>
            Names are lowercase words joined by hyphens, named by role, never by address. The panel shows the new
            machine's token once.
          </CardDescription>
        </CardHeader>
        <CardContent>
          <form id="add-machine" noValidate onSubmit={submit}>
            <FieldGroup className="grid gap-4 sm:grid-cols-3">
              <Field data-invalid={!!problems.name || undefined}>
                <FieldLabel htmlFor="machine-name">Name</FieldLabel>
                <Input
                  id="machine-name"
                  name="name"
                  autoComplete="off"
                  spellCheck={false}
                  maxLength={32}
                  placeholder="such as main…"
                  value={name}
                  aria-invalid={!!problems.name || undefined}
                  onChange={(event) => {
                    setName(event.target.value);
                    setProblems({ ...problems, name: undefined, form: undefined });
                  }}
                />
                <FieldError>{problems.name}</FieldError>
              </Field>
              <Field data-invalid={!!problems.portMin || undefined}>
                <FieldLabel htmlFor="port-min">Ports for its instances, from</FieldLabel>
                <Input
                  id="port-min"
                  name="port_min"
                  autoComplete="off"
                  type="number"
                  min={1}
                  max={65535}
                  placeholder="30066"
                  value={portMin}
                  aria-invalid={!!problems.portMin || undefined}
                  onChange={(event) => {
                    setPortMin(event.target.value);
                    setProblems({ ...problems, portMin: undefined, portMax: undefined, form: undefined });
                  }}
                />
                <FieldError>{problems.portMin}</FieldError>
              </Field>
              <Field data-invalid={!!problems.portMax || undefined}>
                <FieldLabel htmlFor="port-max">to</FieldLabel>
                <Input
                  id="port-max"
                  name="port_max"
                  autoComplete="off"
                  type="number"
                  min={1}
                  max={65535}
                  placeholder="30999"
                  value={portMax}
                  aria-invalid={!!problems.portMax || undefined}
                  onChange={(event) => {
                    setPortMax(event.target.value);
                    setProblems({ ...problems, portMax: undefined, form: undefined });
                  }}
                />
                <FieldError>{problems.portMax}</FieldError>
              </Field>
            </FieldGroup>
            {problems.form && <FieldError className="mt-4">{problems.form}</FieldError>}
          </form>
        </CardContent>
        <CardFooter className="gap-3">
          <Button type="submit" form="add-machine" disabled={add.isPending}>
            {add.isPending && <Spinner data-icon="inline-start" />}
            {add.isPending ? "Adding…" : "Add machine"}
          </Button>
          <FieldDescription>Empty ports take the range 30066 to 30999.</FieldDescription>
        </CardFooter>
      </Card>
    </div>
  );
}
