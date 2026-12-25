import { useMutation } from "@tanstack/react-query";
import { useState } from "react";

import { Button } from "~/components/ui/button";
import { Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle } from "~/components/ui/card";
import { Field, FieldDescription, FieldError, FieldLabel } from "~/components/ui/field";
import { Input } from "~/components/ui/input";
import { Spinner } from "~/components/ui/spinner";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";
import { addressProblem, focusFirst } from "~/lib/checks";
import { invalidateAll } from "~/lib/queries";
import type { Settings } from "~/lib/types";

// MachinesCard sets the public address at which machines other than the core's own reach the core.
export function MachinesCard({ settings }: { settings: Settings }) {
  const [machines, setMachines] = useState(settings.machines_url ?? "");
  const [tried, setTried] = useState(false);
  const problem = addressProblem(machines);
  const save = useMutation({
    mutationFn: () => request("PATCH", "/api/settings", { machines_url: machines.trim() }),
    onSuccess: () => {
      void invalidateAll();
      toast.add({ type: "success", title: "Saved the address for machines" });
    },
    onError: (error) => toast.add({ type: "error", title: "Could not save", description: sentence(error) }),
  });
  return (
    <Card>
      <CardHeader>
        <CardTitle>Address for machines</CardTitle>
        <CardDescription>
          Where agents and bridges on other machines reach the core, through Cloudflare. The install command of a new
          node uses it.
        </CardDescription>
      </CardHeader>
      <CardContent>
        <form
          id="machines"
          noValidate
          onSubmit={(e) => {
            e.preventDefault();
            setTried(true);
            if (problem) return focusFirst(["machines-url"]);
            save.mutate();
          }}
        >
          <Field data-invalid={tried && problem ? true : undefined}>
            <FieldLabel htmlFor="machines-url">Address</FieldLabel>
            <Input
              id="machines-url"
              type="url"
              placeholder={window.location.origin}
              value={machines}
              aria-invalid={tried && problem ? true : undefined}
              onChange={(e) => setMachines(e.target.value)}
            />
            <FieldError>{tried && problem}</FieldError>
            <FieldDescription>
              Empty means the address you open this panel with, which is right for most networks. Give the tunnel a
              second name, such as https://machines.example.net, only when the panel's own name is locked behind
              Cloudflare Access, which machines cannot pass. A node on the core's own machine never uses this address:
              it calls the core directly.
            </FieldDescription>
          </Field>
        </form>
      </CardContent>
      <CardFooter>
        <Button type="submit" form="machines" disabled={save.isPending}>
          {save.isPending && <Spinner data-icon="inline-start" />}
          Save
        </Button>
      </CardFooter>
    </Card>
  );
}
