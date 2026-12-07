import { useMutation, useQueryClient } from "@tanstack/react-query";

import { Confirm } from "~/components/confirm";
import { Button } from "~/components/ui/button";
import { Spinner } from "~/components/ui/spinner";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";

// RemoveMachine removes a machine with its instances, after asking.
export function RemoveMachine({ name }: { name: string }) {
  const queryClient = useQueryClient();
  const remove = useMutation({
    mutationFn: () => request("DELETE", `/v1/machines/${encodeURIComponent(name)}`),
    onSuccess: () =>
      toast.add({
        type: "success",
        title: `Machine ${name} removed`,
        description: "Its agent stops its servers, whose folders stay on the machine.",
      }),
    onError: (error) => toast.add({ type: "error", title: `Could not remove machine ${name}`, description: sentence(error) }),
    onSettled: () =>
      Promise.all(
        ["machines", "instances", "components", "notices"].map((key) => queryClient.invalidateQueries({ queryKey: [key] })),
      ),
  });
  return (
    <Confirm
      title={`Remove machine ${name}?`}
      description="Its servers stop and their folders stay there, its agent can no longer connect, and a kept component runs as many fewer instances as it had there."
      action="Remove"
      onConfirm={() => remove.mutate()}
    >
      <Button variant="outline" size="xs" disabled={remove.isPending}>
        {remove.isPending && <Spinner data-icon="inline-start" />}
        Remove
      </Button>
    </Confirm>
  );
}
