import { useMutation } from "@tanstack/react-query";
import { useState } from "react";

import { FieldInput } from "~/components/fields/field-input";
import { Button } from "~/components/ui/button";
import { Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle } from "~/components/ui/card";
import { FieldGroup, FieldLegend, FieldSet } from "~/components/ui/field";
import { Spinner } from "~/components/ui/spinner";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";
import { focusFirst } from "~/lib/checks";
import { fieldProblem } from "~/lib/fields";
import { invalidateAll } from "~/lib/queries";
import type { Module, Setting } from "~/lib/types";

function grouped(settings: Setting[]) {
  const groups = new Map<string, Setting[]>();
  for (const s of settings) groups.set(s.group, [...(groups.get(s.group) ?? []), s]);
  return [...groups.entries()];
}

// ModuleSettings is the form for everything the owner can change about a module: the settings every
// module has and those its module.toml declares. The values in the file are the defaults; what is set
// here wins and stays when a new version of the module comes.
export function ModuleSettings({ module }: { module: Module }) {
  // Only what was touched: a new value, or an empty one to go back to the default.
  const [edits, setEdits] = useState<Record<string, string>>({});
  const save = useMutation({
    mutationFn: () =>
      request("PATCH", `/api/modules/${module.name}`, {
        values: Object.fromEntries(Object.entries(edits).map(([name, v]) => [name, v.trim() === "" ? null : v.trim()])),
      }),
    onSuccess: () => {
      const waits = module.switched_on && module.settings.some((s) => s.name in edits && !s.live);
      void invalidateAll();
      setEdits({});
      toast.add({
        type: "success",
        title: "Saved the settings",
        description: waits ? "The running server takes them at its next restart." : undefined,
      });
    },
    onError: (error) => toast.add({ type: "error", title: "Could not save", description: sentence(error) }),
  });
  const id = (s: Setting) => `${module.name}-${s.name}`;
  const problem = (s: Setting) => {
    const edit = edits[s.name];
    if (edit !== undefined) return fieldProblem(s, edit);
    if (s.problem) return `${s.problem}. The default counts until you change it.`;
    if (module.missing.includes(s.name)) return "Fill this in before the module can start.";
  };
  const edit = (s: Setting, value: string) => setEdits({ ...edits, [s.name]: value });
  const changed = Object.keys(edits).length;
  return (
    <Card>
      <CardHeader>
        <CardTitle>Settings</CardTitle>
        <CardDescription>
          What the module brings is the default. Your changes stay when you add a new version.
        </CardDescription>
      </CardHeader>
      <CardContent>
        <form
          id="module-settings"
          noValidate
          onSubmit={(e) => {
            e.preventDefault();
            const wrong = module.settings.filter((s) => s.name in edits && problem(s));
            if (wrong.length > 0) return focusFirst(wrong.map(id));
            save.mutate();
          }}
        >
          <FieldGroup>
            {grouped(module.settings).map(([group, settings]) => (
              <FieldSet key={group} className="not-first:border-t not-first:pt-4">
                <FieldLegend>{group}</FieldLegend>
                <FieldGroup className="grid items-start gap-x-8 md:grid-cols-2">
                  {settings.map((s) => {
                    const own = edits[s.name] ?? s.value ?? "";
                    // A switch and a choice always show what counts; a text field shows the default behind it.
                    const shown = s.kind === "switch" || s.kind === "choice" ? own || (s.default ?? "") : own;
                    const normal = s.kind === "switch" ? (s.default === "true" ? "on" : "off") : s.default;
                    const set = edits[s.name] === undefined ? s.has_value : edits[s.name] !== "";
                    return (
                      <FieldInput
                        key={s.name}
                        id={id(s)}
                        field={s}
                        value={shown}
                        onChange={(value) => edit(s, value)}
                        problem={problem(s)}
                        placeholder={
                          s.kind === "secret" && s.has_value ? "Set; type to replace" : (s.default ?? "") || "Not set"
                        }
                      >
                        {set && (
                          <Button
                            type="button"
                            variant="link"
                            size="xs"
                            className="h-auto p-0"
                            onClick={() => edit(s, "")}
                          >
                            {normal ? `Back to ${normal}` : "Clear"}
                          </Button>
                        )}
                      </FieldInput>
                    );
                  })}
                </FieldGroup>
              </FieldSet>
            ))}
          </FieldGroup>
        </form>
      </CardContent>
      <CardFooter className="gap-2">
        <Button type="submit" form="module-settings" disabled={save.isPending || changed === 0}>
          {save.isPending && <Spinner data-icon="inline-start" />}
          {changed > 1 ? `Save ${changed} changes` : "Save"}
        </Button>
        {changed > 0 && (
          <Button variant="ghost" onClick={() => setEdits({})}>
            Discard
          </Button>
        )}
      </CardFooter>
    </Card>
  );
}
