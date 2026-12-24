import { useMutation } from "@tanstack/react-query";
import { useState } from "react";

import { Button } from "~/components/ui/button";
import { Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle } from "~/components/ui/card";
import { Field, FieldDescription, FieldError, FieldGroup, FieldLabel } from "~/components/ui/field";
import { Input } from "~/components/ui/input";
import { Select, SelectContent, SelectGroup, SelectItem, SelectTrigger, SelectValue } from "~/components/ui/select";
import { Spinner } from "~/components/ui/spinner";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";
import { addressProblem, focusFirst } from "~/lib/checks";
import { invalidateAll } from "~/lib/queries";
import type { Module, Settings } from "~/lib/types";

// AddressesCard sets the two public names the Cloudflare Tunnel publishes and the lobby module.
export function AddressesCard({ settings, modules }: { settings: Settings; modules: Module[] }) {
  const [panel, setPanel] = useState(settings.panel_url ?? "");
  const [machines, setMachines] = useState(settings.machines_url ?? "");
  const [lobby, setLobby] = useState<string | null>(settings.lobby);
  const [tried, setTried] = useState(false);
  const problems = { panel: addressProblem(panel), machines: addressProblem(machines) };
  const save = useMutation({
    mutationFn: () =>
      request("PATCH", "/api/settings", { panel_url: panel.trim(), machines_url: machines.trim(), lobby }),
    onSuccess: () => {
      void invalidateAll();
      toast.add({ type: "success", title: "Saved the settings" });
    },
    onError: (error) => toast.add({ type: "error", title: "Could not save", description: sentence(error) }),
  });
  const lobbies = modules
    .filter((m) => !m.layer && m.platform !== "velocity")
    .map((m) => ({ value: m.name, label: m.label ?? m.name }));
  return (
    <Card>
      <CardHeader>
        <CardTitle>Addresses and lobby</CardTitle>
        <CardDescription>The public names of the core, and the module players join in and return to.</CardDescription>
      </CardHeader>
      <CardContent>
        <form
          id="addresses"
          noValidate
          onSubmit={(e) => {
            e.preventDefault();
            setTried(true);
            if (problems.panel || problems.machines)
              return focusFirst([problems.panel && "panel-url", problems.machines && "machines-url"]);
            save.mutate();
          }}
        >
          <FieldGroup>
            <Field data-invalid={tried && problems.panel ? true : undefined}>
              <FieldLabel htmlFor="panel-url">Panel address</FieldLabel>
              <Input id="panel-url" type="url" value={panel} onChange={(e) => setPanel(e.target.value)} />
              <FieldError>{tried && problems.panel}</FieldError>
              <FieldDescription>The name for the owner's browser, such as https://panel.example.net.</FieldDescription>
            </Field>
            <Field data-invalid={tried && problems.machines ? true : undefined}>
              <FieldLabel htmlFor="machines-url">Machines address</FieldLabel>
              <Input id="machines-url" type="url" value={machines} onChange={(e) => setMachines(e.target.value)} />
              <FieldError>{tried && problems.machines}</FieldError>
              <FieldDescription>
                The name agents and bridges use, such as https://machines.example.net. A node can use another address in
                its own settings.
              </FieldDescription>
            </Field>
            <Field>
              <FieldLabel htmlFor="lobby">Lobby module</FieldLabel>
              <Select items={lobbies} value={lobby} onValueChange={(v) => setLobby(v)}>
                <SelectTrigger id="lobby" className="w-full">
                  <SelectValue placeholder="Choose the lobby" />
                </SelectTrigger>
                <SelectContent>
                  <SelectGroup>
                    {lobbies.map((l) => (
                      <SelectItem key={l.value} value={l.value}>
                        {l.label}
                      </SelectItem>
                    ))}
                  </SelectGroup>
                </SelectContent>
              </Select>
              <FieldDescription>Players arrive here, and /lobby brings them back.</FieldDescription>
            </Field>
          </FieldGroup>
        </form>
      </CardContent>
      <CardFooter>
        <Button type="submit" form="addresses" disabled={save.isPending}>
          {save.isPending && <Spinner data-icon="inline-start" />}
          Save
        </Button>
      </CardFooter>
    </Card>
  );
}
