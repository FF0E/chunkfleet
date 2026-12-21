import { ArrowClockwiseIcon } from "@phosphor-icons/react";
import { useQuery } from "@tanstack/react-query";
import { useEffect, useRef } from "react";

import { Alert, AlertDescription } from "~/components/ui/alert";
import { Button } from "~/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "~/components/ui/dialog";
import { ScrollArea } from "~/components/ui/scroll-area";
import { Spinner } from "~/components/ui/spinner";
import { request, sentence } from "~/lib/api";
import { plain } from "~/lib/format";

// LogDialog shows the end of an instance's console output, which the agent reads from systemd's
// journal on its node when asked.
export function LogDialog({ id, name, open, onOpenChange }: { id: string; name: string; open: boolean; onOpenChange: (open: boolean) => void }) {
  const log = useQuery({
    queryKey: ["log", id],
    queryFn: () => request<{ lines: string[] }>("GET", `/api/instances/${id}/log?lines=300`),
    enabled: open,
    staleTime: 0,
  });
  // The newest lines matter most, so the log opens at its end.
  const end = useRef<HTMLDivElement>(null);
  useEffect(() => {
    end.current?.scrollIntoView({ block: "end" });
  }, [log.data]);
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-4xl">
        <DialogHeader>
          <DialogTitle>Log of {name}</DialogTitle>
          <DialogDescription>The last 300 lines from the node's journal.</DialogDescription>
        </DialogHeader>
        {log.isPending && <Spinner className="text-muted-foreground" />}
        {log.error && (
          <Alert variant="destructive">
            <AlertDescription>{sentence(log.error)}</AlertDescription>
          </Alert>
        )}
        {log.data && (
          <ScrollArea className="h-[60svh] bg-muted">
            <pre className="p-3 font-mono text-xs whitespace-pre-wrap break-all">{log.data.lines.map(plain).join("\n") || "The journal holds no lines for it."}</pre>
            <div ref={end} />
          </ScrollArea>
        )}
        <div>
          <Button variant="outline" size="sm" disabled={log.isFetching} onClick={() => void log.refetch()}>
            <ArrowClockwiseIcon data-icon="inline-start" />
            Read again
          </Button>
        </div>
      </DialogContent>
    </Dialog>
  );
}
