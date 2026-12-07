import { Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from "~/components/ui/empty";
import {
  MessageScroller,
  MessageScrollerButton,
  MessageScrollerContent,
  MessageScrollerItem,
  MessageScrollerProvider,
  MessageScrollerViewport,
} from "~/components/ui/message-scroller";
import { Spinner } from "~/components/ui/spinner";
import type { ConsoleLog as Log } from "~/lib/queries";

// ConsoleLog shows an instance's output. It follows new lines while the
// reader is at the end, stays put once they scroll up, and offers a way back.
export function ConsoleLog({ log }: { log: Log }) {
  const first = log.next - log.lines.length; // the number of the first line shown
  return (
    <div translate="no" className="h-[60svh] min-h-64 border bg-muted/40">
      {log.lines.length === 0 ? (
        <Empty className="h-full">
          <EmptyHeader>
            <EmptyMedia variant="icon">
              <Spinner />
            </EmptyMedia>
            <EmptyTitle>Waiting for its output…</EmptyTitle>
            <EmptyDescription>Its agent sends the log's last lines within a few seconds, then each new line.</EmptyDescription>
          </EmptyHeader>
        </Empty>
      ) : (
        <MessageScrollerProvider autoScroll defaultScrollPosition="end">
          <MessageScroller>
            <MessageScrollerViewport aria-label="Output">
              <MessageScrollerContent className="gap-0 p-2 font-mono text-[11px]/relaxed">
                {log.lines.map((line, i) => (
                  <MessageScrollerItem
                    key={first + i}
                    messageId={String(first + i)}
                    className="min-h-[1lh] break-all whitespace-pre-wrap [contain-intrinsic-size:auto_1lh]"
                  >
                    {line}
                  </MessageScrollerItem>
                ))}
              </MessageScrollerContent>
            </MessageScrollerViewport>
            <MessageScrollerButton />
          </MessageScroller>
        </MessageScrollerProvider>
      )}
    </div>
  );
}
