import { useQuery } from "@tanstack/react-query";
import { useEffect, useRef } from "react";

import { Alert, AlertDescription } from "~/components/ui/alert";
import { ScrollArea } from "~/components/ui/scroll-area";
import { Spinner } from "~/components/ui/spinner";
import { request, sentence } from "~/lib/api";
import { plain } from "~/lib/format";

// InstanceLog shows the end of a server's console output, which the agent reads from systemd's journal on
// its node, also for a server that has stopped. It reads again every few seconds while the page is in
// front, and follows the newest lines unless the owner has scrolled up to read.
export function InstanceLog({ id }: { id: string }) {
  const log = useQuery({
    queryKey: ["log", id],
    queryFn: () => request<{ lines: string[] }>("GET", `/api/instances/${id}/log?lines=300`),
    staleTime: 0,
    refetchInterval: 5_000,
    retry: false,
  });
  const text = useRef<HTMLPreElement>(null);
  // Whether the box shows its end. It does at first, so the log opens at its newest lines.
  const atEnd = useRef(true);
  const box = () => text.current?.closest<HTMLElement>("[data-slot=scroll-area-viewport]");
  useEffect(() => {
    const view = box();
    if (view && atEnd.current) view.scrollTop = view.scrollHeight;
  }, [log.data]);
  return (
    <section className="flex flex-col gap-2">
      <div className="flex flex-wrap items-baseline gap-x-3">
        <h2 className="font-heading text-base font-semibold">Log</h2>
        <p className="text-sm text-muted-foreground">Its last 300 lines, read again every few seconds.</p>
        {log.isLoading && <Spinner className="text-muted-foreground" />}
      </div>
      {log.error && !log.data && (
        <Alert variant="destructive">
          <AlertDescription>{sentence(log.error)}</AlertDescription>
        </Alert>
      )}
      {log.data && (
        <ScrollArea
          className="h-80 bg-muted"
          onScrollCapture={() => {
            const view = box();
            if (view) atEnd.current = view.scrollHeight - view.scrollTop - view.clientHeight < 24;
          }}
        >
          <pre ref={text} className="p-3 font-mono text-xs break-all whitespace-pre-wrap">
            {log.data.lines.map(plain).join("\n") || "The journal holds no lines for it."}
          </pre>
        </ScrollArea>
      )}
    </section>
  );
}
