import { ArrowsClockwiseIcon } from "@phosphor-icons/react";
import { useMutation } from "@tanstack/react-query";

import { Confirm } from "~/components/confirm";
import { Badge } from "~/components/ui/badge";
import { Button } from "~/components/ui/button";
import { Spinner } from "~/components/ui/spinner";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";
import { bytes, short, when } from "~/lib/format";
import { invalidateAll } from "~/lib/queries";
import type { Module } from "~/lib/types";

const isAddress = (origin: string) => /^https?:\/\//.test(origin);

// ModuleVersions lists the uploads of a module, newest first, with the server program each runs. One is
// active. Going back to an older one is one click, and a server takes the active one at its next restart.
// A module that came from an address can ask that address for a newer version.
export function ModuleVersions({ module }: { module: Module }) {
  const name = module.label ?? module.name;
  const done = () => void invalidateAll();
  const activate = useMutation({
    mutationFn: (version: string) => request("POST", `/api/modules/${module.name}/activate`, { version }),
    onSuccess: () => {
      done();
      toast.add({
        type: "success",
        title: `Another version of ${name} is active`,
        description: module.switched_on ? "Its server takes it at its next restart." : undefined,
      });
    },
    onError: (error) => toast.add({ type: "error", title: "Could not switch", description: sentence(error) }),
  });
  const remove = useMutation({
    mutationFn: (version: string) => request("DELETE", `/api/modules/${module.name}/versions/${version}`),
    onSuccess: done,
    onError: (error) => toast.add({ type: "error", title: "Could not remove it", description: sentence(error) }),
  });
  // The address the newest version with one came from.
  const source = module.versions.find((v) => isAddress(v.origin))?.origin;
  const check = useMutation({
    mutationFn: () => request<{ added: boolean }>("POST", "/api/modules/import", { url: source }),
    onSuccess: ({ added }) => {
      done();
      if (added)
        toast.add({ type: "success", title: `A new version of ${name}`, description: "Make it active to use it." });
      else
        toast.add({ title: `${name} is up to date`, description: "The address gives a version that is here already." });
    },
    onError: (error) =>
      toast.add({
        type: "error",
        title: "Could not look for a new version",
        description: sentence(error),
        timeout: 15_000,
      }),
  });
  const busy = activate.isPending || remove.isPending;
  return (
    <div className="flex flex-col gap-3">
      <ul className="flex flex-col divide-y text-sm">
        {module.versions.map((v) => (
          <li key={v.sha256} className="flex flex-col gap-0.5 py-2 first:pt-0">
            <div className="flex flex-wrap items-center justify-between gap-x-2">
              <span className="font-medium">{when(v.uploaded_at)}</span>
              {v.active ? (
                <Badge variant="secondary">Active</Badge>
              ) : (
                <span className="flex">
                  <Button variant="ghost" size="xs" disabled={busy} onClick={() => activate.mutate(v.sha256)}>
                    Make active
                  </Button>
                  <Confirm
                    title="Remove this version?"
                    description={`The version of ${when(v.uploaded_at)} goes for good. The active version and the server stay as they are.`}
                    action="Remove"
                    onConfirm={() => remove.mutate(v.sha256)}
                  >
                    <Button variant="ghost" size="xs" disabled={busy}>
                      Remove
                    </Button>
                  </Confirm>
                </span>
              )}
            </div>
            <span className="text-muted-foreground">
              {[v.runs, v.size !== null && bytes(v.size)].filter(Boolean).join(" · ")}{" "}
              <code translate="no">{short(v.sha256)}</code>
            </span>
            <span className="truncate text-muted-foreground" title={v.origin}>
              {isAddress(v.origin) ? v.origin : v.origin.replace(/^upload /, "Uploaded as ")}
            </span>
          </li>
        ))}
      </ul>
      {source && (
        <Button
          variant="outline"
          size="sm"
          className="self-start"
          disabled={check.isPending}
          onClick={() => check.mutate()}
        >
          {check.isPending ? <Spinner data-icon="inline-start" /> : <ArrowsClockwiseIcon data-icon="inline-start" />}
          Look for a new version
        </Button>
      )}
    </div>
  );
}
