import { useMutation, useQueryClient, useSuspenseQuery } from "@tanstack/react-query";
import { useState } from "react";
import { Link, useNavigate } from "react-router";

import { Button } from "~/components/ui/button";
import { Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle } from "~/components/ui/card";
import { Field, FieldDescription, FieldError, FieldGroup, FieldLabel } from "~/components/ui/field";
import { Input } from "~/components/ui/input";
import { Select, SelectContent, SelectGroup, SelectItem, SelectTrigger, SelectValue } from "~/components/ui/select";
import { Spinner } from "~/components/ui/spinner";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";
import { componentNameProblem, focusFirst, portProblem } from "~/lib/checks";
import { modulesQuery } from "~/lib/queries";
import type { Component } from "~/lib/types";

type Problems = { name?: string; module?: string; port?: string; form?: string };

// CreateComponent makes a component from a module version, and then
// opens its page, where its settings are.
export function CreateComponent() {
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const { data: modules } = useSuspenseQuery(modulesQuery);
  const [name, setName] = useState("");
  const [module, setModule] = useState<string | null>(null); // name@version
  const [port, setPort] = useState("");
  const [problems, setProblems] = useState<Problems>({});
  const create = useMutation({
    mutationFn: (body: { name: string; module: string; version: string; port?: number }) =>
      request<Component>("POST", "/v1/components", body),
    onSuccess: (component) => {
      toast.add({ type: "success", title: `Component ${component.name} created` });
      navigate(`/components/${component.name}`);
    },
    onError: (error) => {
      setProblems({ form: sentence(error) });
      focusFirst(["component-name"]);
    },
    onSettled: () =>
      Promise.all(
        ["components", "instances", "notices"].map((key) => queryClient.invalidateQueries({ queryKey: [key] })),
      ),
  });

  const items = [
    { label: "Pick a module", value: null },
    ...modules.map((m) => ({ label: `${m.name} ${m.version}`, value: `${m.name}@${m.version}` })),
  ];

  function submit(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const found: Problems = {
      name: componentNameProblem(name.trim()),
      module: module === null ? "Pick the module it is made from." : undefined,
      port: portProblem(port),
    };
    setProblems(found);
    focusFirst([found.name && "component-name", found.module && "component-module", found.port && "component-port"]);
    if (Object.values(found).some(Boolean) || module === null) return;
    const [moduleName, version] = module.split("@");
    create.mutate({ name: name.trim(), module: moduleName, version, ...(port.trim() && { port: Number(port) }) });
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle>Create a component</CardTitle>
        <CardDescription>
          Its instance starts at once. One on demand starts one instance to wait for players, and more as players need them.
          Settings such as database passwords are on the component's own page. A proxy takes its port from its bind
          setting.
        </CardDescription>
      </CardHeader>
      <CardContent>
        <form id="create-component" noValidate onSubmit={submit}>
          <FieldGroup className="grid gap-4 sm:grid-cols-3">
            <Field data-invalid={!!problems.name || undefined}>
              <FieldLabel htmlFor="component-name">Name</FieldLabel>
              <Input
                id="component-name"
                name="name"
                autoComplete="off"
                spellCheck={false}
                maxLength={32}
                placeholder="such as smp…"
                value={name}
                aria-invalid={!!problems.name || undefined}
                onChange={(event) => {
                  setName(event.target.value);
                  setProblems({ ...problems, name: undefined, form: undefined });
                }}
              />
              <FieldError>{problems.name}</FieldError>
            </Field>
            <Field data-invalid={!!problems.module || undefined}>
              <FieldLabel htmlFor="component-module">Module</FieldLabel>
              <Select
                items={items}
                value={module}
                onValueChange={(value) => {
                  setModule(value);
                  setProblems({ ...problems, module: undefined, form: undefined });
                }}
              >
                <SelectTrigger id="component-module" className="w-full" aria-invalid={!!problems.module || undefined}>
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
              <FieldError>{problems.module}</FieldError>
              {modules.length === 0 && (
                <FieldDescription>
                  <Link to="/modules">Upload a module</Link> first.
                </FieldDescription>
              )}
            </Field>
            <Field data-invalid={!!problems.port || undefined}>
              <FieldLabel htmlFor="component-port">Port</FieldLabel>
              <Input
                id="component-port"
                name="port"
                autoComplete="off"
                type="number"
                min={1}
                max={65535}
                placeholder="the lowest free port of its machine"
                value={port}
                aria-invalid={!!problems.port || undefined}
                onChange={(event) => {
                  setPort(event.target.value);
                  setProblems({ ...problems, port: undefined, form: undefined });
                }}
              />
              <FieldError>{problems.port}</FieldError>
            </Field>
          </FieldGroup>
          {problems.form && <FieldError className="mt-4">{problems.form}</FieldError>}
        </form>
      </CardContent>
      <CardFooter>
        <Button type="submit" form="create-component" disabled={create.isPending}>
          {create.isPending && <Spinner data-icon="inline-start" />}
          {create.isPending ? "Creating…" : "Create component"}
        </Button>
      </CardFooter>
    </Card>
  );
}
