import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";

import { UnsavedChanges } from "~/components/unsaved-changes";
import { Button } from "~/components/ui/button";
import { Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle } from "~/components/ui/card";
import { Field, FieldDescription, FieldError, FieldGroup, FieldLabel } from "~/components/ui/field";
import { Input } from "~/components/ui/input";
import { Spinner } from "~/components/ui/spinner";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";
import { focusFirst } from "~/lib/checks";

type Global = { label: string; help: string; type?: string; check: (value: string) => string | undefined };

const hostRule = /^[A-Za-z0-9]([A-Za-z0-9-]*[A-Za-z0-9])?(\.[A-Za-z0-9]([A-Za-z0-9-]*[A-Za-z0-9])?)*$/;

// The global settings the panel knows, with the checks it makes too.
const globals: Record<string, Global> = {
  "jdk-url": {
    label: "The network's JDK",
    help: "The address of a .tar.gz from jdk.java.net, which every machine fetches once for its Java servers. It goes with the JDK's SHA-256.",
    type: "url",
    check: (value) => {
      const url = URL.parse(value);
      return url && (url.protocol === "https:" || url.protocol === "http:") && url.host ? undefined : "Use an http or https address.";
    },
  },
  "jdk-sha256": {
    label: "The JDK's SHA-256",
    help: "The SHA-256 of the JDK's file, which the agents check before they unpack it. It goes with the JDK's address.",
    check: (value) => (/^[0-9a-fA-F]{64}$/.test(value) ? undefined : "Use the 64 hexadecimal digits of the SHA-256."),
  },
  "db-address": {
    label: "Game database address",
    help: "The host name or IP address of MariaDB, without a port.",
    check: (value) =>
      hostRule.test(value) || (/^[0-9a-fA-F:.]+$/.test(value) && value.split(":").length > 2) // an IPv6 address
        ? undefined
        : "Use a host name or an IP address, without a port: MariaDB's standard port 3306 is used.",
  },
};

// SettingsForm edits the network's settings, sending only the fields the
// admin edited. After a save its page shows it afresh, through onSaved.
export function SettingsForm({ settings, onSaved }: { settings: Record<string, string>; onSaved: () => void }) {
  const queryClient = useQueryClient();
  const names = [...Object.keys(globals), ...Object.keys(settings).filter((name) => !(name in globals))];
  const [values, setValues] = useState(settings);
  const trimmed = Object.fromEntries(names.map((name) => [name, (values[name] ?? "").trim()]));
  const change = Object.fromEntries(Object.entries(trimmed).filter(([name, value]) => value !== (settings[name] ?? "")));
  const [problems, setProblems] = useState<Record<string, string>>({});
  const save = useMutation({
    mutationFn: (change: Record<string, string>) => request("PATCH", "/v1/settings", change),
    onSuccess: async () => {
      await queryClient.invalidateQueries({ queryKey: ["settings"] });
      toast.add({ type: "success", title: "Saved", description: "Running servers take it at their next restart, and any that waited for it start now." });
      onSaved();
    },
    onError: (error) => setProblems({ form: sentence(error) }),
    // Every component's page shows these values as what its fields inherit.
    onSettled: () =>
      Promise.all(["components", "instances", "notices"].map((key) => queryClient.invalidateQueries({ queryKey: [key] }))),
  });
  // The panel finds the newest JDK on jdk.java.net, and the form takes its address and SHA-256, for the admin to save.
  const newest = useMutation({
    mutationFn: () => request<{ version: string; "jdk-url": string; "jdk-sha256": string }>("GET", "/v1/settings/newest-jdk"),
    onSuccess: (jdk) => {
      setValues({ ...values, "jdk-url": jdk["jdk-url"], "jdk-sha256": jdk["jdk-sha256"] });
      setProblems({ ...problems, "jdk-url": "", "jdk-sha256": "", form: "" });
      const same = jdk["jdk-url"] === (settings["jdk-url"] ?? "");
      toast.add({
        type: "success",
        title: same ? `OpenJDK ${jdk.version} is the newest` : `Filled in OpenJDK ${jdk.version}`,
        description: same ? "The network has it already." : "Save the settings, then restart the Java servers.",
      });
    },
    onError: (error) => toast.add({ type: "error", title: "Could not find the newest JDK", description: sentence(error) }),
  });

  function submit(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const found: Record<string, string> = {};
    for (const name of names) {
      const problem = trimmed[name] && globals[name]?.check(trimmed[name]);
      if (problem) found[name] = problem;
    }
    if (!found["jdk-url"] && !found["jdk-sha256"] && !trimmed["jdk-url"] !== !trimmed["jdk-sha256"]) {
      found[trimmed["jdk-url"] ? "jdk-sha256" : "jdk-url"] = "The JDK's address and its SHA-256 go together: fill in both, or neither.";
    }
    setProblems(found);
    focusFirst(names.map((name) => found[name] && `global-${name}`));
    if (Object.keys(found).length > 0) return;
    if (Object.keys(change).length > 0) save.mutate(change);
    else toast.add({ type: "info", title: "Nothing to save", description: "No field was edited." });
  }

  return (
    <form noValidate onSubmit={submit} className="flex flex-col gap-6">
      <UnsavedChanges when={Object.keys(change).length > 0 && !save.isSuccess} />
      <Card>
        <CardHeader>
          <CardTitle>The JDK and the game database</CardTitle>
          <CardDescription>An empty field removes the value.</CardDescription>
        </CardHeader>
        <CardContent>
          <FieldGroup className="max-w-2xl">
            {names.map((name) => (
              <Field key={name} data-invalid={!!problems[name] || undefined}>
                <FieldLabel htmlFor={`global-${name}`}>{globals[name]?.label ?? name}</FieldLabel>
                <Input
                  id={`global-${name}`}
                  name={name}
                  type={globals[name]?.type ?? "text"}
                  autoComplete="off"
                  spellCheck={false}
                  value={values[name] ?? ""}
                  aria-invalid={!!problems[name] || undefined}
                  onChange={(event) => {
                    setValues({ ...values, [name]: event.target.value });
                    setProblems({ ...problems, [name]: "", form: "" });
                  }}
                />
                <FieldError>{problems[name]}</FieldError>
                <FieldDescription>
                  <code>{name}</code>. {globals[name]?.help}
                </FieldDescription>
              </Field>
            ))}
          </FieldGroup>
        </CardContent>
        <CardFooter>
          <Button type="button" variant="outline" disabled={newest.isPending} onClick={() => newest.mutate()}>
            {newest.isPending && <Spinner data-icon="inline-start" />}
            Fill in the newest JDK
          </Button>
        </CardFooter>
      </Card>
      {problems.form && <FieldError>{problems.form}</FieldError>}
      <div>
        <Button type="submit" disabled={save.isPending}>
          {save.isPending && <Spinner data-icon="inline-start" />}
          {save.isPending ? "Saving…" : "Save settings"}
        </Button>
      </div>
    </form>
  );
}
