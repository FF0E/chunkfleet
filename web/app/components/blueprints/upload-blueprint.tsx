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
import { blueprintsQuery } from "~/lib/queries";
import type { Blueprint } from "~/lib/types";

// UploadBlueprint imports a blueprint zip as it is.
export function UploadBlueprint() {
  const queryClient = useQueryClient();
  const { data: blueprints } = useSuspenseQuery(blueprintsQuery);
  const [file, setFile] = useState<File | null>(null);
  const [problem, setProblem] = useState("");
  const [field, setField] = useState(0); // a new key empties the file field
  const upload = useMutation({
    mutationFn: (zip: File) => request<Blueprint>("POST", "/v1/blueprints", zip),
    onSuccess: (bp) => {
      const known = blueprints.some((b) => b.name === bp.name && b.version === bp.version);
      toast.add({
        type: "success",
        title: known ? `The panel already has ${bp.name} ${bp.version}` : `Imported ${bp.name} ${bp.version}`,
        description: known ? "Its content is the same." : undefined,
      });
      setFile(null);
      setField(field + 1);
    },
    onError: (error) => {
      setProblem(sentence(error));
      focusFirst(["zip"]);
    },
    onSettled: () => queryClient.invalidateQueries({ queryKey: ["blueprints"] }),
  });

  function submit(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (file?.name.endsWith(".zip")) {
      upload.mutate(file);
      return;
    }
    setProblem(file ? "Choose a zip, as chunkfleet pack makes it." : "Choose a blueprint zip.");
    focusFirst(["zip"]);
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle>Upload a blueprint</CardTitle>
        <CardDescription>
          <code>chunkfleet pack</code> makes the zips. A version never changes once uploaded, so a changed
          blueprint needs a new version.
        </CardDescription>
      </CardHeader>
      <CardContent>
        <form id="upload-blueprint" noValidate onSubmit={submit}>
          <Field data-invalid={problem !== "" || undefined} className="max-w-md">
            <FieldLabel htmlFor="zip">Blueprint zip</FieldLabel>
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
        <Button type="submit" form="upload-blueprint" disabled={upload.isPending}>
          {upload.isPending && <Spinner data-icon="inline-start" />}
          {upload.isPending ? "Uploading…" : "Upload blueprint"}
        </Button>
      </CardFooter>
    </Card>
  );
}
