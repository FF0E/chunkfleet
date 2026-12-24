import { ChoiceEntry, InstanceEntry, PlayersEntry } from "~/components/fields/entries";
import { Field, FieldContent, FieldDescription, FieldError, FieldLabel } from "~/components/ui/field";
import { Input } from "~/components/ui/input";
import { Switch } from "~/components/ui/switch";
import type { FieldSpec } from "~/lib/types";

export type EntryProps = {
  id: string;
  field: FieldSpec;
  value: string; // empty is no value
  onChange: (value: string) => void;
  placeholder?: string;
  instance?: string; // the server a control belongs to, which a choice of players or servers leaves out
};

// FieldInput draws any field the core describes, a module's setting or an input of a control. The panel
// knows kinds of fields, never modules, so a module can ask for anything without a change here.
export function FieldInput({
  problem,
  children,
  ...entry
}: EntryProps & { problem?: string; children?: React.ReactNode }) {
  const { id, field, value, onChange } = entry;
  const help = (field.help ?? children) && (
    <FieldDescription>
      {field.help} {children}
    </FieldDescription>
  );
  if (field.kind === "switch") {
    return (
      <Field orientation="horizontal">
        <FieldContent>
          <FieldLabel htmlFor={id}>{field.label}</FieldLabel>
          {help}
        </FieldContent>
        <Switch id={id} checked={value === "true"} onCheckedChange={(on) => onChange(String(on))} />
      </Field>
    );
  }
  return (
    <Field data-invalid={problem ? true : undefined}>
      <FieldLabel htmlFor={id}>{field.label}</FieldLabel>
      <Entry {...entry} />
      <FieldError>{problem}</FieldError>
      {help}
    </Field>
  );
}

function Entry(props: EntryProps) {
  const { id, field, value, onChange, placeholder } = props;
  switch (field.kind) {
    case "choice":
      return <ChoiceEntry {...props} />;
    case "players":
      return <PlayersEntry {...props} />;
    case "instance":
      return <InstanceEntry {...props} />;
    default:
      return (
        <Input
          id={id}
          type={field.kind === "secret" ? "password" : "text"}
          inputMode={field.kind === "number" ? "decimal" : undefined}
          autoComplete="off"
          placeholder={placeholder}
          value={value}
          onChange={(e) => onChange(e.target.value)}
        />
      );
  }
}
