import { useMutation } from "@tanstack/react-query";
import { useState } from "react";

import { Button } from "~/components/ui/button";
import { Field, FieldDescription, FieldGroup, FieldLabel } from "~/components/ui/field";
import { Input } from "~/components/ui/input";
import { Spinner } from "~/components/ui/spinner";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";
import { invalidateAll } from "~/lib/queries";
import type { GameMode } from "~/lib/types";

// ModeSettings fills in the values a package declares. A secret is never shown again; leaving its field
// empty keeps it. Values reach a server at its next start.
export function ModeSettings({ mode }: { mode: GameMode }) {
  const [values, setValues] = useState<Record<string, string>>({});
  const save = useMutation({
    mutationFn: () => request("PATCH", `/api/game-modes/${mode.name}`, { values }),
    onSuccess: () => {
      void invalidateAll();
      setValues({});
      toast.add({ type: "success", title: `Saved the settings of ${mode.name}`, description: "A running server takes them at its next restart." });
    },
    onError: (error) => toast.add({ type: "error", title: "Could not save", description: sentence(error) }),
  });
  if (mode.settings.length === 0) return null;
  const id = (name: string) => `${mode.name}-${name}`;
  return (
    <form
      noValidate
      className="flex flex-col gap-4"
      onSubmit={(e) => {
        e.preventDefault();
        save.mutate();
      }}
    >
      <FieldGroup>
        {mode.settings.map((s) => (
          <Field key={s.name} data-invalid={mode.missing.includes(s.name) && values[s.name] === undefined ? true : undefined}>
            <FieldLabel htmlFor={id(s.name)}>{s.label}</FieldLabel>
            <Input
              id={id(s.name)}
              type={s.secret ? "password" : "text"}
              autoComplete="off"
              placeholder={s.secret ? (s.has_value ? "Set; type to replace" : "Not set") : (s.default ?? "")}
              value={values[s.name] ?? (s.secret ? "" : (s.value ?? ""))}
              onChange={(e) => setValues({ ...values, [s.name]: e.target.value })}
            />
            <FieldDescription>
              {s.help ? `${s.help} ` : ""}
              <code>{`\${${s.name}}`}</code>
              {s.default !== null && !s.secret ? `, ${s.default} when empty` : ""}
            </FieldDescription>
          </Field>
        ))}
      </FieldGroup>
      <div>
        <Button type="submit" variant="outline" size="sm" disabled={save.isPending || Object.keys(values).length === 0}>
          {save.isPending && <Spinner data-icon="inline-start" />}
          Save settings
        </Button>
      </div>
    </form>
  );
}
