import { useMutation } from "@tanstack/react-query";
import { useState } from "react";

import { Button } from "~/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "~/components/ui/dialog";
import { Field, FieldDescription, FieldError, FieldGroup, FieldLabel } from "~/components/ui/field";
import { Input } from "~/components/ui/input";
import { Spinner } from "~/components/ui/spinner";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";

// The standard actions that need input. The core turns each into a call of the management protocol on
// the server, or for Velocity into a command through its bridge; never a free console command on a
// game server.
export const actions = {
  message: { title: "Message to everyone", player: false, text: "Message", done: "Sent the message" },
  kick: { title: "Kick a player", player: true, text: "Reason (optional)", done: "Kicked the player" },
  allowlist_add: { title: "Add a player to the allowlist", player: true, text: null, done: "Added to the allowlist" },
  allowlist_remove: { title: "Remove a player from the allowlist", player: true, text: null, done: "Removed from the allowlist" },
  op_add: { title: "Make a player an operator", player: true, text: null, done: "Made an operator" },
  op_remove: { title: "Remove an operator", player: true, text: null, done: "Removed the operator" },
  command: { title: "Run a Velocity command", player: false, text: "Command, such as glist", done: "Ran the command" },
} as const;

export type ActionKind = keyof typeof actions;

export function ActionDialog({ id, name, kind, onClose }: { id: string; name: string; kind: ActionKind | null; onClose: () => void }) {
  const [player, setPlayer] = useState("");
  const [text, setText] = useState("");
  const [problem, setProblem] = useState<string>();
  const spec = kind ? actions[kind] : null;
  const run = useMutation({
    mutationFn: () => request<{ ok: boolean }>("POST", `/api/instances/${id}/action`, { action: kind, player: player.trim(), text: text.trim() }),
    onSuccess: () => {
      toast.add({ type: "success", title: spec?.done ?? "Done", description: name });
      close();
    },
    onError: (error) => setProblem(sentence(error)),
  });
  function close() {
    setPlayer("");
    setText("");
    setProblem(undefined);
    run.reset();
    onClose();
  }
  function submit(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (spec?.player && player.trim() === "") return setProblem("Name the player.");
    if ((kind === "message" || kind === "command") && text.trim() === "") return setProblem("Write what to send.");
    run.mutate();
  }
  return (
    <Dialog open={kind !== null} onOpenChange={(open) => !open && close()}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{spec?.title}</DialogTitle>
          <DialogDescription>On {name}.</DialogDescription>
        </DialogHeader>
        <form id={`action-${id}`} noValidate onSubmit={submit}>
          <FieldGroup>
            {spec?.player && (
              <Field>
                <FieldLabel htmlFor={`action-player-${id}`}>Player name</FieldLabel>
                <Input id={`action-player-${id}`} autoComplete="off" value={player} onChange={(e) => setPlayer(e.target.value)} />
              </Field>
            )}
            {spec?.text && (
              <Field>
                <FieldLabel htmlFor={`action-text-${id}`}>{spec.text}</FieldLabel>
                <Input id={`action-text-${id}`} autoComplete="off" value={text} onChange={(e) => setText(e.target.value)} />
                {kind === "command" && <FieldDescription>Velocity's own commands and its plugins', such as LuckPerms's lpv.</FieldDescription>}
              </Field>
            )}
            <Field data-invalid={problem ? true : undefined}>
              <FieldError>{problem}</FieldError>
            </Field>
          </FieldGroup>
        </form>
        <DialogFooter>
          <Button type="submit" form={`action-${id}`} disabled={run.isPending}>
            {run.isPending && <Spinner data-icon="inline-start" />}
            {spec?.title}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
