import { useMutation } from "@tanstack/react-query";

import { Confirm } from "~/components/confirm";
import { ModeRun } from "~/components/game-modes/mode-run";
import { ModeSettings } from "~/components/game-modes/mode-settings";
import { ModeVersions } from "~/components/game-modes/mode-versions";
import { Alert, AlertDescription } from "~/components/ui/alert";
import { Badge } from "~/components/ui/badge";
import { Button } from "~/components/ui/button";
import { Card, CardAction, CardContent, CardDescription, CardFooter, CardHeader, CardTitle } from "~/components/ui/card";
import { Separator } from "~/components/ui/separator";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";
import { mb } from "~/lib/format";
import { invalidateAll } from "~/lib/queries";
import type { GameMode, NodeInfo } from "~/lib/types";

function describe(mode: GameMode) {
  if (mode.layer) return "a shared layer, copied before the game modes that name it";
  const parts = [mode.platform && mode.version ? `${mode.platform} ${mode.version}` : null, mode.build ? `pinned to ${mode.build}` : "build not pinned yet"];
  if (mode.memory_mb) parts.push(`${mb(mode.memory_mb)} each`);
  if (mode.slots) parts.push(`${mode.slots} players`);
  if (mode.base.length) parts.push(`layers ${mode.base.join(", ")}`);
  return parts.filter(Boolean).join(", ");
}

// ModeCard shows one game mode or shared layer: how it runs, its settings and its versions.
export function ModeCard({ mode, nodes }: { mode: GameMode; nodes: NodeInfo[] }) {
  const remove = useMutation({
    mutationFn: () => request("DELETE", `/api/game-modes/${mode.name}`),
    onSuccess: () => {
      void invalidateAll();
      toast.add({ type: "success", title: `Removed ${mode.name}` });
    },
    onError: (error) => toast.add({ type: "error", title: "Could not remove", description: sentence(error) }),
  });
  return (
    <Card>
      <CardHeader>
        <CardTitle>{mode.label ?? mode.name}</CardTitle>
        <CardDescription>
          <code translate="no">{mode.name}</code>, {describe(mode)}
        </CardDescription>
        <CardAction className="flex gap-1">
          {mode.layer ? (
            <Badge variant="outline">Layer</Badge>
          ) : (
            <>
              {mode.bridge && <Badge variant="outline">Bridge</Badge>}
              <Badge variant="outline">{mode.persistent ? "Persistent" : "Disposable"}</Badge>
              {mode.switched_on && <Badge variant="secondary">On</Badge>}
            </>
          )}
        </CardAction>
      </CardHeader>
      <CardContent className="flex flex-col gap-4">
        {mode.missing.length > 0 && (
          <Alert variant="destructive">
            <AlertDescription>Fill in {mode.missing.join(", ")} before it can start.</AlertDescription>
          </Alert>
        )}
        {!mode.layer && mode.persistent && <ModeRun mode={mode} nodes={nodes} />}
        {!mode.layer && !mode.persistent && (
          <Alert>
            <AlertDescription>Disposable game modes are started by the scheduler, which comes with stage two.</AlertDescription>
          </Alert>
        )}
        {mode.settings.length > 0 && (
          <>
            <Separator />
            <ModeSettings mode={mode} />
          </>
        )}
        <Separator />
        <ModeVersions mode={mode} />
      </CardContent>
      <CardFooter>
        <Confirm
          title={`Remove ${mode.name}?`}
          description={
            mode.persistent
              ? "Its server stops, and its folder moves to the trash on its node, where it stays for a week before it is deleted."
              : "Its versions go, and its files leave the nodes."
          }
          action="Remove"
          onConfirm={() => remove.mutate()}
        >
          <Button variant="ghost" size="sm" className="ml-auto" disabled={remove.isPending}>
            Remove
          </Button>
        </Confirm>
      </CardFooter>
    </Card>
  );
}
