import { CaretRightIcon } from "@phosphor-icons/react";

import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "~/components/ui/collapsible";
import { ago, clock, plain } from "~/lib/format";
import type { Crash, Instance } from "~/lib/types";

// InstanceProblems shows why a start failed, the problems the server's base
// reports, and the last crash with its log lines.
export function InstanceProblems({ instance, now }: { instance: Instance; now: number }) {
  const { error, base, crash } = instance;
  if (!error && !base?.problems?.length && !crash) return null;
  return (
    <div className="flex flex-col gap-1">
      {error && <p className="text-destructive">{error}</p>}
      {base?.problems?.map((problem) => (
        <p key={problem} className="text-destructive">
          {problem}
        </p>
      ))}
      {/* A new crash has a new key, so its details start closed. */}
      {crash && <CrashDetails key={crash.time} crash={crash} now={now} />}
    </div>
  );
}

function CrashDetails({ crash, now }: { crash: Crash; now: number }) {
  return (
    <Collapsible>
      <CollapsibleTrigger className="group flex items-start gap-1 text-left text-destructive hover:underline">
        <CaretRightIcon className="mt-0.5 shrink-0 transition-transform group-data-panel-open:rotate-90" />
        Last crash {ago(crash.time, now)}: {crash.exit}
        {crash.count > 1 && `, ${crash.count} in a row`}
      </CollapsibleTrigger>
      <CollapsibleContent>
        <pre className="mt-1 max-h-72 max-w-md overflow-auto bg-muted p-2 font-mono text-[11px]/relaxed">
          {[`At ${clock(crash.time)}, its log ended with:`, ...(crash.log ?? []).map(plain)].join("\n")}
        </pre>
      </CollapsibleContent>
    </Collapsible>
  );
}
