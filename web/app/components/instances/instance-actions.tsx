import { useMutation, useQueryClient } from "@tanstack/react-query";

import { Confirm } from "~/components/confirm";
import { MoveDialog } from "~/components/instances/move-dialog";
import { Button } from "~/components/ui/button";
import { Spinner } from "~/components/ui/spinner";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";
import type { Instance } from "~/lib/types";

type Action = "start" | "stop" | "restart";

const doing: Record<Action, string> = {
  start: "Starting",
  stop: "Stopping",
  restart: "Restarting",
};

const drain = "A server with the base first moves its players to the lobby, for at most 30\u00a0s.";

// InstanceActions starts, stops, restarts or moves an instance, asking first
// for all but a start. An instance being deleted takes none.
export function InstanceActions({ instance }: { instance: Instance }) {
  const queryClient = useQueryClient();
  const act = useMutation({
    mutationFn: (action: Action) => request<Instance>("POST", `/v1/instances/${encodeURIComponent(instance.name)}/${action}`),
    onSuccess: (_, action) =>
      toast.add({ type: "success", title: `${doing[action]} ${instance.name}`, description: "Its agent acts within seconds." }),
    onError: (error, action) => toast.add({ type: "error", title: `Could not ${action} ${instance.name}`, description: sentence(error) }),
    onSettled: () =>
      Promise.all([
        queryClient.invalidateQueries({ queryKey: ["instances"] }),
        queryClient.invalidateQueries({ queryKey: ["notices"] }),
      ]),
  });
  if (instance.desired === "deleted") return null;
  const pending = act.isPending ? act.variables : undefined;
  return (
    <div className="flex flex-wrap gap-1">
      {instance.desired === "running" ? (
        <Confirm
          title={`Stop ${instance.name}?`}
          description={`Its server stops and stays stopped until you start it. ${drain}`}
          action="Stop"
          onConfirm={() => act.mutate("stop")}
        >
          <Button variant="outline" size="xs" disabled={act.isPending}>
            {pending === "stop" && <Spinner data-icon="inline-start" />}
            Stop
          </Button>
        </Confirm>
      ) : (
        <Button variant="outline" size="xs" disabled={act.isPending} onClick={() => act.mutate("start")}>
          {pending === "start" && <Spinner data-icon="inline-start" />}
          Start
        </Button>
      )}
      <Confirm
        title={`Restart ${instance.name}?`}
        description={`Its server stops and starts again, which applies a changed setting, memory or blueprint. ${drain}`}
        action="Restart"
        onConfirm={() => act.mutate("restart")}
      >
        <Button variant="outline" size="xs" disabled={act.isPending}>
          {pending === "restart" && <Spinner data-icon="inline-start" />}
          Restart
        </Button>
      </Confirm>
      {instance.kept && <MoveDialog instance={instance} />}
    </div>
  );
}
