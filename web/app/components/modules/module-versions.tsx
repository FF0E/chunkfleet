import { useMutation } from "@tanstack/react-query";

import { Badge } from "~/components/ui/badge";
import { Button } from "~/components/ui/button";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";
import { clock, short } from "~/lib/format";
import { invalidateAll } from "~/lib/queries";
import type { Module } from "~/lib/types";

// ModuleVersions lists the uploads of a module by fingerprint. Switching back to an older one is one
// click; a persistent server takes it at its next restart.
export function ModuleVersions({ module }: { module: Module }) {
  const activate = useMutation({
    mutationFn: (version: string) => request("POST", `/api/game-modes/${module.name}/activate`, { version }),
    onSuccess: () => {
      void invalidateAll();
      toast.add({ type: "success", title: `Switched ${module.name} to another version`, description: "A running server takes it at its next restart." });
    },
    onError: (error) => toast.add({ type: "error", title: "Could not switch", description: sentence(error) }),
  });
  return (
    <ul className="flex flex-col gap-1 text-sm">
      {module.versions.map((v) => (
        <li key={v.sha256} className="flex flex-wrap items-center gap-2">
          <code translate="no">{short(v.sha256)}</code>
          <span className="text-muted-foreground">{clock(v.uploaded_at)}</span>
          <span className="min-w-0 truncate text-muted-foreground">{v.origin}</span>
          {v.active ? (
            <Badge variant="secondary">Active</Badge>
          ) : (
            <Button variant="ghost" size="xs" disabled={activate.isPending} onClick={() => activate.mutate(v.sha256)}>
              Make active
            </Button>
          )}
        </li>
      ))}
    </ul>
  );
}
