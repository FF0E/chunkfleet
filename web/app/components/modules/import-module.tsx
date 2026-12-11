import { useMutation, useQueryClient, useSuspenseQuery } from "@tanstack/react-query";
import { useState } from "react";

import { Button } from "~/components/ui/button";
import { Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle } from "~/components/ui/card";
import { Field, FieldError, FieldLabel } from "~/components/ui/field";
import { Input } from "~/components/ui/input";
import { Spinner } from "~/components/ui/spinner";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";
import { focusFirst } from "~/lib/checks";
import { modulesQuery } from "~/lib/queries";
import type { Module } from "~/lib/types";

// ImportModule has the panel download a module zip from its link, such as a
// zip on a GitHub release's page, and import it.
export function ImportModule() {
  const queryClient = useQueryClient();
  const { data: modules } = useSuspenseQuery(modulesQuery);
  const [link, setLink] = useState("");
  const [problem, setProblem] = useState("");
  const add = useMutation({
    mutationFn: (url: string) => request<Module>("POST", "/v1/modules", { url }),
    onSuccess: (mod) => {
      const known = modules.some((m) => m.name === mod.name && m.version === mod.version);
      toast.add({
        type: "success",
        title: known ? `The panel already has ${mod.name} ${mod.version}` : `Imported ${mod.name} ${mod.version}`,
        description: known ? "Its content is the same." : undefined,
      });
      setLink("");
    },
    onError: (error) => {
      setProblem(sentence(error));
      focusFirst(["link"]);
    },
    onSettled: () => queryClient.invalidateQueries({ queryKey: ["modules"] }),
  });

  function submit(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const url = link.trim();
    if (/^https?:\/\/\S+$/.test(url)) {
      add.mutate(url);
      return;
    }
    setProblem(url ? "Use a link that starts with https:// or http://." : "Paste the link of a module zip.");
    focusFirst(["link"]);
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle>Import from a link</CardTitle>
        <CardDescription>
          The panel downloads the zip itself, such as from a GitHub release's page, where a right click on the zip copies
          its link.
        </CardDescription>
      </CardHeader>
      <CardContent>
        <form id="import-module" noValidate onSubmit={submit}>
          <Field data-invalid={problem !== "" || undefined}>
            <FieldLabel htmlFor="link">Link of the zip</FieldLabel>
            <Input
              id="link"
              name="link"
              type="url"
              autoComplete="off"
              spellCheck={false}
              placeholder="https://github.com/…/releases/download/…/smp-0.6.0.zip"
              value={link}
              aria-invalid={problem !== "" || undefined}
              onChange={(event) => {
                setLink(event.target.value);
                setProblem("");
              }}
            />
            <FieldError>{problem}</FieldError>
          </Field>
        </form>
      </CardContent>
      <CardFooter>
        <Button type="submit" form="import-module" disabled={add.isPending}>
          {add.isPending && <Spinner data-icon="inline-start" />}
          {add.isPending ? "Importing…" : "Import module"}
        </Button>
      </CardFooter>
    </Card>
  );
}
