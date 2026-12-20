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

// UploadModule imports a module zip as it is.
export function UploadModule() {
  const queryClient = useQueryClient();
  const { data: modules } = useSuspenseQuery(modulesQuery);
  const [file, setFile] = useState<File | null>(null);
  const [problem, setProblem] = useState("");
  const [field, setField] = useState(0); // a new key empties the file field
  const upload = useMutation({
    mutationFn: (zip: File) => request<Module>("POST", "/v1/modules", zip),
    onSuccess: (imported) => {
      const known = modules.some((m) => m.name === imported.name && m.version === imported.version);
      toast.add({
        type: "success",
        title: known ? `The panel already has ${imported.name} ${imported.version}` : `Imported ${imported.name} ${imported.version}`,
        description: known ? "Its content is the same." : undefined,
      });
      setFile(null);
      setField(field + 1);
    },
    onError: (error) => {
      setProblem(sentence(error));
      focusFirst(["zip"]);
    },
    onSettled: () => queryClient.invalidateQueries({ queryKey: ["modules"] }),
  });

  function submit(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (file?.name.endsWith(".zip")) {
      upload.mutate(file);
      return;
    }
    setProblem(file ? "Choose a zip, as chunkfleet pack makes it." : "Choose a module zip.");
    focusFirst(["zip"]);
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle>Upload a module</CardTitle>
        <CardDescription>
          <code>chunkfleet pack</code> makes the zips. A version never changes once uploaded, so a changed
          module needs a new version.
        </CardDescription>
      </CardHeader>
      <CardContent>
        <form id="upload-module" noValidate onSubmit={submit}>
          <Field data-invalid={problem !== "" || undefined} className="max-w-md">
            <FieldLabel htmlFor="zip">Module zip</FieldLabel>
            <Input
              key={field}
              id="zip"
              name="zip"
              type="file"
              accept=".zip"
              aria-invalid={problem !== "" || undefined}
              onChange={(event) => {
                setFile(event.target.files?.[0] ?? null);
                setProblem("");
              }}
            />
            <FieldError>{problem}</FieldError>
          </Field>
        </form>
      </CardContent>
      <CardFooter>
        <Button type="submit" form="upload-module" disabled={upload.isPending}>
          {upload.isPending && <Spinner data-icon="inline-start" />}
          {upload.isPending ? "Uploading…" : "Upload module"}
        </Button>
      </CardFooter>
    </Card>
  );
}
