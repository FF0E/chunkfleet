import { PaperPlaneRightIcon } from "@phosphor-icons/react";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useRef, useState } from "react";

import { Field, FieldDescription, FieldError, FieldLabel } from "~/components/ui/field";
import { InputGroup, InputGroupAddon, InputGroupButton, InputGroupInput } from "~/components/ui/input-group";
import { Spinner } from "~/components/ui/spinner";
import { request, sentence } from "~/lib/api";

// ConsoleInput sends a console line to the server's base, whose output then
// shows in the log.
export function ConsoleInput({ instance }: { instance: string }) {
  const queryClient = useQueryClient();
  const input = useRef<HTMLInputElement>(null);
  const [line, setLine] = useState("");
  const [sent, setSent] = useState("");
  const [problem, setProblem] = useState("");
  const send = useMutation({
    mutationFn: (line: string) =>
      request("POST", `/v1/instances/${encodeURIComponent(instance)}/commands`, { op: "console", line }),
    onSuccess: (_, line) => {
      setSent(line);
      setLine("");
      input.current?.focus();
    },
    onError: (error) => {
      setProblem(sentence(error));
      input.current?.focus();
    },
    onSettled: () => queryClient.invalidateQueries({ queryKey: ["log", instance] }),
  });

  function submit(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (line.trim() !== "") {
      send.mutate(line.trim());
      return;
    }
    setProblem("Type a console command, such as list.");
    input.current?.focus();
  }

  return (
    <form noValidate onSubmit={submit}>
      <Field data-invalid={problem !== "" || undefined}>
        <FieldLabel htmlFor="console-line" className="sr-only">
          Console command
        </FieldLabel>
        <InputGroup>
          <InputGroupInput
            ref={input}
            id="console-line"
            name="line"
            autoComplete="off"
            spellCheck={false}
            placeholder="A console command, such as list…"
            value={line}
            aria-invalid={problem !== "" || undefined}
            onChange={(event) => {
              setLine(event.target.value);
              setProblem("");
            }}
          />
          <InputGroupAddon align="inline-end">
            <InputGroupButton type="submit" disabled={send.isPending}>
              {send.isPending ? <Spinner data-icon="inline-start" /> : <PaperPlaneRightIcon data-icon="inline-start" />}
              {send.isPending ? "Sending…" : "Send"}
            </InputGroupButton>
          </InputGroupAddon>
        </InputGroup>
        <FieldError>{problem}</FieldError>
        <FieldDescription>
          {sent && (
            <>
              Sent <code>{sent}</code>.{" "}
            </>
          )}
          A line goes to the server's base, which runs it as a console command, and its output shows above. A server
          without the base takes no console lines: a line its base does not take within 10&nbsp;s is dropped, with a note
          above.
        </FieldDescription>
      </Field>
    </form>
  );
}
