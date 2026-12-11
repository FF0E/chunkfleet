import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "react-router";

import { Confirm } from "~/components/confirm";
import { Button } from "~/components/ui/button";
import { Card, CardDescription, CardFooter, CardHeader, CardTitle } from "~/components/ui/card";
import { Spinner } from "~/components/ui/spinner";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";
import type { ComponentDetail } from "~/lib/types";

const invalidated = ["components", "instances", "notices"];

// CloseOrRemove takes a component out of the network: a mode closes, which
// it undoes by opening, and any component is removed, after asking.
export function CloseOrRemove({ component }: { component: ComponentDetail }) {
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const name = component.name;
  const path = `/v1/components/${encodeURIComponent(name)}`;
  const refresh = () => Promise.all(invalidated.map((key) => queryClient.invalidateQueries({ queryKey: [key] })));
  const close = useMutation({
    mutationFn: (closed: boolean) => request("PATCH", path, { closed }),
    onSuccess: (_, closed) =>
      toast.add({
        type: "success",
        title: closed ? `Mode ${name} closed` : `Mode ${name} open`,
        description: closed
          ? "It is out of the lobby's menu. Its running rounds finish, and its other servers stop."
          : "It is back in the lobby's menu.",
      }),
    onError: (error) => toast.add({ type: "error", title: `Could not change mode ${name}`, description: sentence(error) }),
    onSettled: refresh,
  });
  const remove = useMutation({
    mutationFn: () => request<ComponentDetail | undefined>("DELETE", path),
    onSuccess: async (left) => {
      toast.add({
        type: "success",
        title: left ? `Removing component ${name}` : `Component ${name} removed`,
        description: left ? "Its servers stop, and it goes once they are gone." : "Its module stays on the modules page.",
      });
      await refresh();
      await navigate("/components");
    },
    onError: (error) => toast.add({ type: "error", title: `Could not remove component ${name}`, description: sentence(error) }),
  });
  const mode = component.role === "mode";
  const busy = close.isPending || remove.isPending;
  let description = "Remove stops its servers, their players going to the lobby first, and deletes the component once they are gone.";
  if (mode) {
    description =
      "Close takes the mode out of the lobby's menu, so it takes no new players: its running rounds finish, and its other servers stop. Open brings it back. Remove stops its servers at once, then deletes the component.";
  }
  let warning = "";
  if (component.role === "proxy") warning = " Every server then waits for a new proxy, which makes a new forwarding secret.";
  if (component.role === "lobby") warning = " Players then land in another lobby, or cannot join without one.";
  if (mode && !component.closed) warning = " To let running rounds finish first, close the mode, and remove it once its servers are gone.";
  return (
    <Card>
      <CardHeader>
        <CardTitle>{mode ? "Close or remove" : "Remove"}</CardTitle>
        <CardDescription>{description} A kept server's folder stays on its machine, and the module stays on the modules page.</CardDescription>
      </CardHeader>
      <CardFooter className="gap-3">
        {mode &&
          (component.closed ? (
            <Button variant="outline" disabled={busy} onClick={() => close.mutate(false)}>
              {close.isPending && <Spinner data-icon="inline-start" />}
              Open
            </Button>
          ) : (
            <Confirm
              title={`Close mode ${name}?`}
              description="It leaves the lobby's menu at once and takes no new players. Its running rounds finish, players waiting for a round go to the lobby, and its other servers stop."
              action="Close"
              onConfirm={() => close.mutate(true)}
            >
              <Button variant="outline" disabled={busy}>
                {close.isPending && <Spinner data-icon="inline-start" />}
                Close
              </Button>
            </Confirm>
          ))}
        <Confirm
          title={`Remove component ${name}?`}
          description={`Its servers stop now, their players going to the lobby first, and the component goes once they are gone. Its settings go with it.${warning}`}
          action="Remove"
          onConfirm={() => remove.mutate()}
        >
          <Button variant="destructive" disabled={busy}>
            {remove.isPending && <Spinner data-icon="inline-start" />}
            Remove
          </Button>
        </Confirm>
      </CardFooter>
    </Card>
  );
}
