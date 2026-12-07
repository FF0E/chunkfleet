import { ArrowsClockwiseIcon } from "@phosphor-icons/react";

import { Badge } from "~/components/ui/badge";
import type { Instance } from "~/lib/types";

const variants: Record<string, React.ComponentProps<typeof Badge>["variant"]> = {
  running: "default",
  starting: "secondary",
  stopping: "secondary",
  moving: "secondary",
  crashed: "destructive",
  failed: "destructive",
};

// InstanceState shows the state the agent reports, what the server's base
// says, and whether a restart would apply a change.
export function InstanceState({ instance }: { instance: Instance }) {
  const { base } = instance;
  return (
    <div className="flex flex-col items-start gap-1">
      <div className="flex flex-wrap gap-1">
        <Badge variant={variants[instance.state] ?? "outline"}>{instance.state}</Badge>
        {base?.not_responding && <Badge variant="destructive">not responding</Badge>}
      </div>
      {base && (
        <span className="text-muted-foreground">
          {[base.ready ? "ready" : "not ready", base.joinable ? "joinable" : "not joinable", base.phase].filter(Boolean).join(", ")}
        </span>
      )}
      {instance.state === "running" && instance.observed_gen < instance.gen && (
        <span className="flex items-center gap-1">
          <ArrowsClockwiseIcon className="shrink-0" />
          Changed since it started: a restart applies it
        </span>
      )}
    </div>
  );
}
