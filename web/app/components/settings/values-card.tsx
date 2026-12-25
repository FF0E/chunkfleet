import { PencilSimpleIcon, TrashIcon } from "@phosphor-icons/react";
import { useMutation } from "@tanstack/react-query";
import { useState } from "react";

import { Confirm } from "~/components/confirm";
import { Button } from "~/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "~/components/ui/card";
import { Checkbox } from "~/components/ui/checkbox";
import { Field, FieldError, FieldGroup, FieldLabel } from "~/components/ui/field";
import { Input } from "~/components/ui/input";
import { Spinner } from "~/components/ui/spinner";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "~/components/ui/table";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";
import { placeholderProblem } from "~/lib/checks";
import { invalidateAll } from "~/lib/queries";
import type { NetworkValue } from "~/lib/types";

// ValuesCard holds the values every module can use as placeholders, such as PostgreSQL's address and
// LuckPerms's password. A secret is never shown again. Changing one puts it into the form below, where
// setting a name again replaces its value.
export function ValuesCard({ values }: { values: NetworkValue[] }) {
  const [name, setName] = useState("");
  const [value, setValue] = useState("");
  const [secret, setSecret] = useState(false);
  const [problem, setProblem] = useState<string>();
  const change = useMutation({
    mutationFn: (body: unknown) => request("PATCH", "/api/settings", body),
    onSuccess: () => {
      void invalidateAll();
      setName("");
      setValue("");
      setSecret(false);
    },
    onError: (error) => toast.add({ type: "error", title: "Could not save", description: sentence(error) }),
  });
  const replaces = values.some((v) => v.name === name.trim());
  function edit(v: NetworkValue) {
    setName(v.name);
    setValue(v.value ?? "");
    setSecret(v.secret);
    setProblem(undefined);
    document.getElementById("value-value")?.focus();
  }
  return (
    <Card>
      <CardHeader>
        <CardTitle>Values for all modules</CardTitle>
        <CardDescription>
          What is the same for every server, such as where plugins find their database. A module's files use a value by
          its name: <code>{"${PG_HOST}"}</code> becomes the value of PG_HOST each time a server starts, so a server
          takes a change at its next start. An address here is used from every node. With servers on several machines it
          must be one that all of them can reach, and not 127.0.0.1.
        </CardDescription>
      </CardHeader>
      <CardContent className="flex flex-col gap-6">
        {values.length > 0 && (
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Name</TableHead>
                <TableHead>Value</TableHead>
                <TableHead>
                  <span className="sr-only">Change or remove</span>
                </TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {values.map((v) => (
                <TableRow key={v.name}>
                  <TableCell>
                    <code>{v.name}</code>
                  </TableCell>
                  <TableCell className="max-w-64 truncate">
                    {v.secret ? (v.has_value ? "Secret, set" : "Secret, empty") : v.value}
                  </TableCell>
                  <TableCell className="text-right whitespace-nowrap">
                    <Button variant="ghost" size="icon" aria-label={`Change ${v.name}`} onClick={() => edit(v)}>
                      <PencilSimpleIcon />
                    </Button>
                    <Confirm
                      title={`Remove ${v.name}?`}
                      description="Modules that use it can no longer start until it has a value again."
                      action="Remove"
                      onConfirm={() => change.mutate({ remove_values: [v.name] })}
                    >
                      <Button variant="ghost" size="icon" aria-label={`Remove ${v.name}`}>
                        <TrashIcon />
                      </Button>
                    </Confirm>
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        )}
        <form
          noValidate
          onSubmit={(e) => {
            e.preventDefault();
            const p = placeholderProblem(name.trim());
            setProblem(p);
            if (p) return;
            change.mutate({ values: [{ name: name.trim(), value, secret }] });
          }}
        >
          <FieldGroup>
            <div className="grid gap-4 sm:grid-cols-2">
              <Field data-invalid={problem ? true : undefined}>
                <FieldLabel htmlFor="value-name">Name</FieldLabel>
                <Input
                  id="value-name"
                  autoComplete="off"
                  value={name}
                  onChange={(e) => setName(e.target.value.toUpperCase())}
                />
                <FieldError>{problem}</FieldError>
              </Field>
              <Field>
                <FieldLabel htmlFor="value-value">Value</FieldLabel>
                <Input
                  id="value-value"
                  type={secret ? "password" : "text"}
                  autoComplete="off"
                  value={value}
                  onChange={(e) => setValue(e.target.value)}
                />
              </Field>
            </div>
            <Field orientation="horizontal">
              <Checkbox id="value-secret" checked={secret} onCheckedChange={(c) => setSecret(c === true)} />
              <FieldLabel htmlFor="value-secret" className="font-normal">
                A secret, never shown again
              </FieldLabel>
              <Button type="submit" variant="outline" size="sm" className="ml-auto" disabled={change.isPending}>
                {change.isPending && <Spinner data-icon="inline-start" />}
                {replaces ? `Replace ${name.trim()}` : "Add value"}
              </Button>
            </Field>
          </FieldGroup>
        </form>
      </CardContent>
    </Card>
  );
}
