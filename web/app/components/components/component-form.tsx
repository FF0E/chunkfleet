import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";

import { UnsavedChanges } from "~/components/unsaved-changes";
import { Button } from "~/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "~/components/ui/card";
import { Field, FieldDescription, FieldError, FieldGroup, FieldLabel } from "~/components/ui/field";
import { Input } from "~/components/ui/input";
import { Select, SelectContent, SelectGroup, SelectItem, SelectTrigger, SelectValue } from "~/components/ui/select";
import { Spinner } from "~/components/ui/spinner";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";
import { focusFirst, numberProblem } from "~/lib/checks";
import type { ComponentDetail, SettingField } from "~/lib/types";

type Values = { version: string; memory: string; ready: string; instances: string; settings: Record<string, string> };
type Change = { version?: string; memory?: number; ready?: number; instances?: number; settings?: Record<string, string> };

function valuesOf(component: ComponentDetail): Values {
  return {
    version: component.version,
    memory: String(component.memory),
    ready: String(component.ready),
    instances: String(component.instances),
    settings: Object.fromEntries(component.fields.map((field) => [field.name, field.value])),
  };
}

// changed compares the form with what it showed, so a save changes only what
// the admin edited, and a change made elsewhere in the meantime stays.
function changed(shown: Values, values: Values): Change | null {
  const change: Change = {};
  if (values.version !== shown.version) change.version = values.version;
  for (const key of ["memory", "ready", "instances"] as const) {
    if (values[key].trim() !== shown[key]) change[key] = Number(values[key]);
  }
  const settings = Object.fromEntries(Object.entries(values.settings).filter(([name, value]) => value !== shown.settings[name]));
  if (Object.keys(settings).length > 0) change.settings = settings;
  return Object.keys(change).length > 0 ? change : null;
}

function check(values: Values, onDemand: boolean) {
  const found: Record<string, string | undefined> = { memory: numberProblem(values.memory, 1) };
  if (onDemand) {
    found.instances = numberProblem(values.instances, 0);
    found.ready = numberProblem(values.ready, 0);
    if (!found.ready && !found.instances && Number(values.ready) > Number(values.instances)) {
      found.ready = "No more than the instances at most.";
    }
  }
  const order = values.settings["menu-order"]?.trim();
  if (order && !/^[+-]?\d+$/.test(order)) found["menu-order"] = "Use a whole number, which places the mode in the lobby's menu.";
  return Object.fromEntries(Object.entries(found).filter(([, problem]) => problem)) as Record<string, string>;
}

// applies says when a saved change reaches the instances.
function applies(change: Change, fields: SettingField[]) {
  const restart = "Its running instances take it at their next restart, and any that waited for it start now.";
  if (change.version !== undefined || change.memory !== undefined) return restart;
  if (!change.settings) return undefined;
  const live = Object.keys(change.settings).every((name) => {
    const field = fields.find((f) => f.name === name);
    return field?.declared && !field.restart;
  });
  return live ? "Running servers get the change through their base at once." : restart;
}

// fieldId names a field's input: the component's own fields, then one per
// setting.
function fieldId(key: string) {
  return ["version", "memory", "ready", "instances"].includes(key) ? `component-${key}` : `setting-${key}`;
}

function note(field: SettingField) {
  if (!field.declared) return ", not declared by the module, applies at the next start";
  return field.restart ? ", applies at the next start" : ", reaches a running server's base at once";
}

// ComponentForm edits a component's version, memory, instances and
// settings. It keeps what it showed until a save, after which its page shows
// it afresh, through onSaved.
export function ComponentForm({ component, onSaved }: { component: ComponentDetail; onSaved: () => void }) {
  const queryClient = useQueryClient();
  const [shown] = useState(() => valuesOf(component));
  const [values, setValues] = useState(shown);
  const [problems, setProblems] = useState<Record<string, string>>({});
  const save = useMutation({
    mutationFn: (change: Change) => request("PATCH", `/v1/components/${encodeURIComponent(component.name)}`, change),
    onSuccess: async (_, change) => {
      await queryClient.invalidateQueries({ queryKey: ["components"] });
      toast.add({ type: "success", title: "Saved", description: applies(change, component.fields) });
      onSaved();
    },
    onError: (error) => setProblems({ form: sentence(error) }),
    onSettled: () =>
      Promise.all([
        queryClient.invalidateQueries({ queryKey: ["instances"] }),
        queryClient.invalidateQueries({ queryKey: ["notices"] }),
      ]),
  });

  function edit(update: Partial<Values>, field: string) {
    setValues({ ...values, ...update });
    setProblems({ ...problems, [field]: "", form: "" });
  }

  function submit(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const found = check(values, component.on_demand);
    setProblems(found);
    focusFirst(["memory", "ready", "instances", ...component.fields.map((f) => f.name)].map((key) => found[key] && fieldId(key)));
    if (Object.keys(found).length > 0) return;
    const change = changed(shown, values);
    if (change) save.mutate(change);
    else toast.add({ type: "info", title: "Nothing to save", description: "No field was edited." });
  }

  const versions = component.versions.map((version) => ({ label: version, value: version }));
  const number = (key: "memory" | "ready" | "instances", label: string, min: number, description?: string) => (
    <Field data-invalid={!!problems[key] || undefined}>
      <FieldLabel htmlFor={fieldId(key)}>{label}</FieldLabel>
      <Input
        id={fieldId(key)}
        name={key}
        autoComplete="off"
        type="number"
        min={min}
        value={values[key]}
        aria-invalid={!!problems[key] || undefined}
        onChange={(event) => edit({ [key]: event.target.value }, key)}
      />
      <FieldError>{problems[key]}</FieldError>
      {description && <FieldDescription>{description}</FieldDescription>}
    </Field>
  );

  return (
    <form noValidate onSubmit={submit} className="flex flex-col gap-6">
      <UnsavedChanges when={changed(shown, values) !== null && !save.isSuccess} />
      <Card>
        <CardHeader>
          <CardTitle>Module and resources</CardTitle>
        </CardHeader>
        <CardContent>
          <FieldGroup className="grid gap-4 sm:grid-cols-2">
            <Field>
              <FieldLabel htmlFor={fieldId("version")}>Module version</FieldLabel>
              <Select items={versions} value={values.version} onValueChange={(version) => version && edit({ version }, "version")}>
                <SelectTrigger id={fieldId("version")} className="w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectGroup>
                    {versions.map((item) => (
                      <SelectItem key={item.value} value={item.value}>
                        {item.label}
                      </SelectItem>
                    ))}
                  </SelectGroup>
                </SelectContent>
              </Select>
            </Field>
            {number("memory", "Memory in MB", 1)}
            {component.on_demand &&
              number("ready", "Instances ready", 0, "How many wait for players. With none ready, a player who picks the mode waits while one starts.")}
            {component.on_demand &&
              number(
                "instances",
                "Instances at most",
                0,
                "The most it runs at once. Once they all run and none takes players, the lobby menu shows the mode as full.",
              )}
          </FieldGroup>
        </CardContent>
      </Card>
      <Card>
        <CardHeader>
          <CardTitle>Settings</CardTitle>
          <CardDescription>
            An empty field takes the network's value or the module's default, shown in grey; one with neither must be
            filled in before its servers can start. A secret shows as ******** and keeps its value until you type a new
            one. Saving changes only the fields you edited, so a change made elsewhere in the meantime stays.
          </CardDescription>
        </CardHeader>
        <CardContent>
          {component.fields.length === 0 ? (
            <p className="text-muted-foreground">Its module declares no settings.</p>
          ) : (
            <FieldGroup className="max-w-2xl">
              {component.fields.map((field) => (
                <Field key={field.name} data-invalid={!!problems[field.name] || undefined}>
                  <FieldLabel htmlFor={fieldId(field.name)}>{field.label}</FieldLabel>
                  <Input
                    id={fieldId(field.name)}
                    name={field.name}
                    type={field.secret ? "password" : "text"}
                    autoComplete={field.secret ? "new-password" : "off"}
                    spellCheck={false}
                    placeholder={field.inherited}
                    value={values.settings[field.name]}
                    aria-invalid={!!problems[field.name] || undefined}
                    onChange={(event) => edit({ settings: { ...values.settings, [field.name]: event.target.value } }, field.name)}
                  />
                  <FieldError>{problems[field.name]}</FieldError>
                  <FieldDescription>
                    <code>{field.name}</code>
                    {note(field)}. {field.help}
                  </FieldDescription>
                </Field>
              ))}
            </FieldGroup>
          )}
        </CardContent>
      </Card>
      {problems.form && <FieldError>{problems.form}</FieldError>}
      <div>
        <Button type="submit" disabled={save.isPending}>
          {save.isPending && <Spinner data-icon="inline-start" />}
          {save.isPending ? "Saving…" : "Save changes"}
        </Button>
      </div>
    </form>
  );
}
