import { DotsThreeIcon } from "@phosphor-icons/react";
import { useMutation } from "@tanstack/react-query";
import { useState } from "react";

import { Confirm } from "~/components/confirm";
import { ActionDialog, type ActionKind } from "~/components/instances/action-dialog";
import { LogDialog } from "~/components/instances/log-dialog";
import { Button } from "~/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "~/components/ui/dropdown-menu";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";
import { invalidateAll } from "~/lib/queries";
import type { RunningInstance } from "~/lib/types";

// InstanceActions holds what can be done with a running server: read its log, the standard actions,
// and switching it off.
export function InstanceActions({ instance, velocity }: { instance: RunningInstance; velocity: boolean }) {
  const name = instance.game_mode ?? instance.id;
  const [log, setLog] = useState(false);
  const [action, setAction] = useState<ActionKind | null>(null);
  const [confirmOff, setConfirmOff] = useState(false);
  const save = useMutation({
    mutationFn: () => request("POST", `/api/instances/${instance.id}/action`, { action: "save" }),
    onSuccess: () => toast.add({ type: "success", title: "Saved the world", description: name }),
    onError: (error) => toast.add({ type: "error", title: "Could not save", description: sentence(error) }),
  });
  const off = useMutation({
    mutationFn: () => request("POST", `/api/game-modes/${instance.game_mode}/switch`, { on: false }),
    onSuccess: () => {
      void invalidateAll();
      toast.add({ type: "success", title: `Switching ${name} off`, description: "It saves and stops; its folder stays." });
    },
    onError: (error) => toast.add({ type: "error", title: "Could not switch it off", description: sentence(error) }),
  });
  const running = instance.state === "running" || instance.state === "starting";
  return (
    <>
      <DropdownMenu>
        <DropdownMenuTrigger render={<Button variant="ghost" size="icon" aria-label={`Actions for ${name}`} />}>
          <DotsThreeIcon />
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end" className="w-60">
          <DropdownMenuGroup>
            <DropdownMenuItem onClick={() => setLog(true)}>Show the log</DropdownMenuItem>
          </DropdownMenuGroup>
          <DropdownMenuSeparator />
          {velocity ? (
            <DropdownMenuGroup>
              <DropdownMenuItem disabled={!running} onClick={() => setAction("command")}>
                Run a Velocity command…
              </DropdownMenuItem>
            </DropdownMenuGroup>
          ) : (
            <DropdownMenuGroup>
              <DropdownMenuItem disabled={!running} onClick={() => setAction("message")}>
                Message to everyone…
              </DropdownMenuItem>
              <DropdownMenuItem disabled={!running} onClick={() => setAction("kick")}>
                Kick a player…
              </DropdownMenuItem>
              <DropdownMenuItem disabled={!running || save.isPending} onClick={() => save.mutate()}>
                Save the world
              </DropdownMenuItem>
              <DropdownMenuItem disabled={!running} onClick={() => setAction("allowlist_add")}>
                Add to the allowlist…
              </DropdownMenuItem>
              <DropdownMenuItem disabled={!running} onClick={() => setAction("allowlist_remove")}>
                Remove from the allowlist…
              </DropdownMenuItem>
              <DropdownMenuItem disabled={!running} onClick={() => setAction("op_add")}>
                Make an operator…
              </DropdownMenuItem>
              <DropdownMenuItem disabled={!running} onClick={() => setAction("op_remove")}>
                Remove an operator…
              </DropdownMenuItem>
            </DropdownMenuGroup>
          )}
          <DropdownMenuSeparator />
          <DropdownMenuGroup>
            <DropdownMenuItem variant="destructive" disabled={!instance.game_mode} onClick={() => setConfirmOff(true)}>
              Switch off…
            </DropdownMenuItem>
          </DropdownMenuGroup>
        </DropdownMenuContent>
      </DropdownMenu>
      <LogDialog id={instance.id} name={name} open={log} onOpenChange={setLog} />
      <ActionDialog id={instance.id} name={name} kind={action} onClose={() => setAction(null)} />
      <Confirm
        open={confirmOff}
        onOpenChange={setConfirmOff}
        title={`Switch ${name} off?`}
        description={velocity ? "Every player disconnects: Velocity is the one way in." : "Its players go to the lobby. It saves and stops, and its folder stays as it is."}
        action="Switch off"
        onConfirm={() => off.mutate()}
      />
    </>
  );
}
