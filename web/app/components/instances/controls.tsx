import { CaretDownIcon, DotsThreeIcon } from "@phosphor-icons/react";
import { useMutation } from "@tanstack/react-query";
import { createContext, use, useState } from "react";

import { Confirm } from "~/components/confirm";
import { FieldInput } from "~/components/fields/field-input";
import { Alert, AlertDescription } from "~/components/ui/alert";
import { Button } from "~/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "~/components/ui/dialog";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "~/components/ui/dropdown-menu";
import { FieldGroup } from "~/components/ui/field";
import { Spinner } from "~/components/ui/spinner";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";
import { focusFirst } from "~/lib/checks";
import { fieldProblem } from "~/lib/fields";
import { invalidateAll } from "~/lib/queries";
import type { Control, InstanceDetail, OnlinePlayer } from "~/lib/types";

type Asked = { control: Control; player?: OnlinePlayer };
type Start = (control: Control, player?: OnlinePlayer) => void;

const StartContext = createContext<Start>(() => undefined);

// A control of a group is named with its group wherever it stands alone, as in a dialog's title.
const title = (control: Control) => (control.group ? `${control.group}: ${control.label}` : control.label);

// Controls holds what can be done with one server and the players on it. The core describes each control
// and offers only those that fit how the server does right now. This asks for a control's inputs or for a
// yes, runs it, and says how it went. Buttons and menus inside start one with useControl, and none of them
// knows what a control does.
export function Controls({ instance, children }: { instance: InstanceDetail; children: React.ReactNode }) {
  const [asked, setAsked] = useState<Asked | null>(null);
  // What a control had to say, such as who is on the allowlist.
  const [said, setSaid] = useState<{ title: string; text: string } | null>(null);
  const run = useMutation({
    mutationFn: ({ control, player, values }: Asked & { values: Record<string, string> }) =>
      request<{ message: string }>("POST", `/api/instances/${instance.id}/controls/${control.name}`, {
        player: player?.id,
        values,
      }),
    onSuccess: ({ message }, { control, player }) => {
      setAsked(null);
      void invalidateAll();
      if (message) setSaid({ title: title(control), text: message });
      else
        toast.add({
          type: "success",
          title: title(control),
          description: player ? `Done for ${player.name}.` : "Done.",
        });
    },
    onError: (error, { control }) => {
      // A dialog with inputs stays open and shows the reason itself.
      if (control.fields.length === 0)
        toast.add({ type: "error", title: `Could not do it: ${title(control)}`, description: sentence(error) });
    },
  });
  const start: Start = (control, player) => {
    run.reset();
    if (control.fields.length === 0 && !control.confirm) run.mutate({ control, player, values: {} });
    else setAsked({ control, player });
  };
  const name = instance.label ?? instance.module;
  const target = asked?.player ? `${asked.player.name}, on ${name}` : name;
  return (
    <StartContext value={start}>
      {children}
      <Confirm
        open={asked !== null && asked.control.fields.length === 0}
        onOpenChange={(open) => !open && setAsked(null)}
        title={`${asked ? title(asked.control) : ""}: ${target}?`}
        description={asked?.control.confirm}
        action={asked?.control.label ?? ""}
        onConfirm={() => asked && run.mutate({ ...asked, values: {} })}
      />
      <Dialog open={asked !== null && asked.control.fields.length > 0} onOpenChange={(open) => !open && setAsked(null)}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{asked && title(asked.control)}</DialogTitle>
            <DialogDescription>{asked?.control.confirm ?? `${target}.`}</DialogDescription>
          </DialogHeader>
          {asked && (
            <Inputs
              key={`${asked.control.name}-${asked.player?.id ?? ""}`}
              asked={asked}
              instance={instance.id}
              pending={run.isPending}
              error={run.error}
              onRun={(values) => run.mutate({ ...asked, values })}
            />
          )}
        </DialogContent>
      </Dialog>
      <Dialog open={said !== null} onOpenChange={(open) => !open && setSaid(null)}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{said?.title}</DialogTitle>
            <DialogDescription>{name}</DialogDescription>
          </DialogHeader>
          <p className="text-sm break-words">{said?.text}</p>
          <DialogFooter>
            <Button onClick={() => setSaid(null)}>Close</Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </StartContext>
  );
}

export function useControl() {
  return use(StartContext);
}

function Inputs({
  asked,
  instance,
  pending,
  error,
  onRun,
}: {
  asked: Asked;
  instance: string;
  pending: boolean;
  error: Error | null;
  onRun: (values: Record<string, string>) => void;
}) {
  const { control } = asked;
  const [values, setValues] = useState<Record<string, string>>(() =>
    Object.fromEntries(control.fields.map((f) => [f.name, f.default ?? ""])),
  );
  const [tried, setTried] = useState(false);
  const id = (name: string) => `control-${name}`;
  const problem = (name: string) => {
    const field = control.fields.find((f) => f.name === name);
    return field && fieldProblem(field, values[name] ?? "");
  };
  return (
    <form
      noValidate
      className="contents"
      onSubmit={(e) => {
        e.preventDefault();
        setTried(true);
        const wrong = control.fields.filter((f) => problem(f.name));
        if (wrong.length > 0) return focusFirst(wrong.map((f) => id(f.name)));
        onRun(values);
      }}
    >
      <FieldGroup>
        {control.fields.map((f) => (
          <FieldInput
            key={f.name}
            id={id(f.name)}
            field={f}
            instance={instance}
            value={values[f.name] ?? ""}
            onChange={(value) => setValues({ ...values, [f.name]: value })}
            problem={tried ? problem(f.name) : undefined}
          />
        ))}
        {error && (
          <Alert variant="destructive">
            <AlertDescription>{sentence(error)}</AlertDescription>
          </Alert>
        )}
      </FieldGroup>
      <DialogFooter>
        <Button type="submit" variant={control.danger ? "destructive" : "default"} disabled={pending}>
          {pending && <Spinner data-icon="inline-start" />}
          {control.label}
        </Button>
      </DialogFooter>
    </form>
  );
}

// ServerControls are the buttons for the server as a whole. Controls of one group share a menu.
export function ServerControls({ instance }: { instance: InstanceDetail }) {
  const start = useControl();
  const controls = instance.controls.filter((c) => c.on === "instance");
  // Each group once, where its first control stands.
  const shown = controls.filter((c, i) => !c.group || controls.findIndex((x) => x.group === c.group) === i);
  return (
    <div className="flex flex-wrap gap-2">
      {shown.map((c) =>
        c.group ? (
          <DropdownMenu key={c.group}>
            <DropdownMenuTrigger render={<Button variant="outline" size="sm" />}>
              {c.group}
              <CaretDownIcon data-icon="inline-end" />
            </DropdownMenuTrigger>
            <DropdownMenuContent align="start" className="w-52">
              <DropdownMenuGroup>
                {controls
                  .filter((x) => x.group === c.group)
                  .map((x) => (
                    <DropdownMenuItem key={x.name} onClick={() => start(x)}>
                      {x.label}
                    </DropdownMenuItem>
                  ))}
              </DropdownMenuGroup>
            </DropdownMenuContent>
          </DropdownMenu>
        ) : (
          <Button
            key={c.name}
            variant={c.danger ? "destructive" : c.name === "start" ? "default" : "outline"}
            size="sm"
            onClick={() => start(c)}
          >
            {c.label}
          </Button>
        ),
      )}
    </div>
  );
}

// PlayerControls is the menu with what can be done with one player.
export function PlayerControls({ instance, player }: { instance: InstanceDetail; player: OnlinePlayer }) {
  const start = useControl();
  return (
    <DropdownMenu>
      <DropdownMenuTrigger
        render={<Button variant="ghost" size="icon" aria-label={`What to do with ${player.name}`} />}
      >
        <DotsThreeIcon />
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-60">
        <DropdownMenuGroup>
          {instance.controls
            .filter((c) => c.on === "player")
            .map((c) => (
              <DropdownMenuItem
                key={c.name}
                variant={c.danger ? "destructive" : "default"}
                onClick={() => start(c, player)}
              >
                {c.label}
              </DropdownMenuItem>
            ))}
        </DropdownMenuGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
