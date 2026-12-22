import { ArrowClockwiseIcon } from "@phosphor-icons/react";
import { useQuery } from "@tanstack/react-query";
import { useEffect, useRef } from "react";

import { Alert, AlertDescription } from "~/components/ui/alert";
import { Button } from "~/components/ui/button";
import { ScrollArea } from "~/components/ui/scroll-area";
import { Spinner } from "~/components/ui/spinner";
import { request, sentence } from "~/lib/api";
import { plain } from "~/lib/format";

// InstanceLog shows the end of a server's console output, which the agent reads from systemd's journal
// on its node when asked.
export function InstanceLog({ id }: { id: string }) {
  const log = useQuery({
    queryKey: ["log", id],
    queryFn: () => request<{ lines: string[] }>("GET", `/api/instances/${id}/log?lines=300`),
    staleTime: 0,
    refetchOnWindowFocus: false,
  });
  // The newest lines matter most, so the log opens at its end. Only the box scrolls, not the page.
  const text = useRef<HTMLPreElement>(null);
  useEffect(() => {
    const box = text.current?.closest("[data-slot=scroll-area-viewport]");
    if (box) box.scrollTop = box.scrollHeight;
  }, [log.data]);
  return (
    <section className="flex flex-col gap-2">
      <div className="flex items-center justify-between gap-2">
        <h2 className="font-heading text-base font-semibold">Log</h2>
        <Button variant="outline" size="sm" disabled={log.isFetching} onClick={() => void log.refetch()}>
          {log.isFetching ? <Spinner data-icon="inline-start" /> : <ArrowClockwiseIcon data-icon="inline-start" />}
          Read again
        </Button>
      </div>
      {log.error && (
        <Alert variant="destructive">
          <AlertDescription>{sentence(log.error)}</AlertDescription>
        </Alert>
      )}
      {log.data && (
        <ScrollArea className="h-80 bg-muted">
          <pre ref={text} className="p-3 font-mono text-xs whitespace-pre-wrap break-all">
            {log.data.lines.map(plain).join("\n") || "The journal holds no lines for it."}
          </pre>
        </ScrollArea>
      )}
    </section>
  );
}
