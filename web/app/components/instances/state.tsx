import { Badge } from "~/components/ui/badge";
import { ago, fromUnix } from "~/lib/format";
import type { RunningInstance } from "~/lib/types";

// StateBadge says what a server's state means in a few words. A server on a silent node keeps its last
// state: silence is not a stop.
export function StateBadge({ instance }: { instance: RunningInstance }) {
  if (instance.silent) return <Badge variant="destructive">Node silent</Badge>;
  switch (instance.state) {
    case "running":
      // A world that runs slowly or not at all is not simply running.
      if (instance.pace === "frozen") return <Badge variant="destructive">Frozen</Badge>;
      if (instance.pace === "slow") return <Badge variant="destructive">Slow</Badge>;
      return <Badge variant="secondary">Running</Badge>;
    case "starting":
      return <Badge variant="outline">Starting</Badge>;
    case "preparing":
      return <Badge variant="outline">Preparing</Badge>;
    case "stopping":
      return <Badge variant="outline">Stopping</Badge>;
    case "failed":
      return <Badge variant="destructive">Failed</Badge>;
    case "ended":
      return <Badge variant="outline">Ended</Badge>;
    default:
      // Reported and not running: it waits for its turn, since a node starts two servers at a time.
      return <Badge variant="outline">Waiting</Badge>;
  }
}

// ServerBadge is the state of a module's server, also while no agent reports it: off, or switched on and
// waiting for its node.
export function ServerBadge({ server, switchedOn }: { server?: RunningInstance | null; switchedOn: boolean }) {
  if (server && switchedOn) return <StateBadge instance={server} />;
  return <Badge variant="outline">{switchedOn ? "Waiting" : "Off"}</Badge>;
}

// LastEnd says why a server does not run as wanted, or how its last run ended.
export function LastEnd({ instance, now }: { instance: RunningInstance; now: number }) {
  if (instance.error) return <span className="text-destructive">{instance.error}</span>;
  if (!instance.last_exit) return null;
  const when = ago(fromUnix(instance.last_exit.at), now);
  if (instance.last_exit.kind === "out_of_memory")
    return <span className="text-destructive">Killed for using too much memory, {when}</span>;
  if (instance.last_exit.kind === "crash")
    return (
      <span className="text-destructive">
        Crashed {when}: {instance.last_exit.detail}
      </span>
    );
  return <span className="text-muted-foreground">Stopped {when}</span>;
}
