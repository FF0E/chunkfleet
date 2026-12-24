import { useState } from "react";
import { Link } from "react-router";

import { Button } from "~/components/ui/button";
import { short, when } from "~/lib/format";
import type { HistoryEntry } from "~/lib/types";

type Item = {
  key: string;
  at: string;
  id: string;
  module: string;
  node: string | null;
  text: string;
  bad: boolean;
  gone: boolean;
};

const happened: Record<string, (detail: string) => string> = {
  crash: (detail) => `Crashed: ${detail}`,
  out_of_memory: () => "Killed for using more memory than its limit",
  ended: (detail) => `Stopped by itself: ${detail}`,
};

// What happened, newest first: every crash, memory kill and stop of a server, and the end of every
// instance with its reason.
function items(rows: HistoryEntry[]) {
  const out: Item[] = [];
  for (const h of rows) {
    const base = { id: h.id, module: h.module, node: h.node_name, gone: h.ended_at !== null };
    for (const e of h.events) {
      const text = (happened[e.kind] ?? ((detail: string) => `${e.kind}: ${detail}`))(e.detail);
      out.push({ ...base, key: `${h.id}-${e.at}-${e.kind}`, at: e.at, text, bad: e.kind !== "ended" });
    }
    if (h.ended_at)
      out.push({
        ...base,
        key: `${h.id}-end`,
        at: h.ended_at,
        text: `Ended: ${h.end_reason ?? "no reason given"}`,
        bad: false,
      });
  }
  return out.sort((a, b) => b.at.localeCompare(a.at));
}

const first = 6;

// History is what happened to the servers: the newest few lines, and all of them on request. A server
// that still exists opens on its page.
export function History({ rows }: { rows: HistoryEntry[] }) {
  const [all, setAll] = useState(false);
  const list = items(rows);
  if (list.length === 0) return null;
  return (
    <section className="flex flex-col gap-2">
      <h2 className="font-heading text-base font-semibold">What happened</h2>
      <ul className="flex flex-col text-sm">
        {(all ? list : list.slice(0, first)).map((item) => (
          <li
            key={item.key}
            className="grid gap-x-4 border-b py-1.5 sm:grid-cols-[11rem_minmax(0,14rem)_minmax(0,1fr)]"
          >
            <span className="text-muted-foreground">{when(item.at)}</span>
            <span>
              {item.gone ? (
                <span className="font-medium">{item.module}</span>
              ) : (
                <Link to={`/instances/${item.id}`} className="font-medium underline-offset-4 hover:underline">
                  {item.module}
                </Link>
              )}{" "}
              <code className="text-muted-foreground">{short(item.id)}</code>
              {item.node && <span className="text-muted-foreground"> on {item.node}</span>}
            </span>
            <span className={item.bad ? "text-destructive" : undefined}>{item.text}</span>
          </li>
        ))}
      </ul>
      {list.length > first && (
        <Button variant="ghost" size="sm" className="self-start" onClick={() => setAll(!all)}>
          {all ? "Show the newest only" : `Show all ${list.length}`}
        </Button>
      )}
    </section>
  );
}
