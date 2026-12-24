import { useMutation } from "@tanstack/react-query";
import { useState } from "react";

import { CopyButton } from "~/components/copy-button";
import { Alert, AlertDescription } from "~/components/ui/alert";
import { Button } from "~/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "~/components/ui/dialog";
import { Spinner } from "~/components/ui/spinner";
import { request, sentence } from "~/lib/api";

// InstallCommand shows the one command that adds a machine as a node. Its token works once, for a day.
export function InstallCommand({ command }: { command: string }) {
  return (
    <div className="flex flex-col gap-3">
      <pre className="overflow-x-auto bg-muted p-3 text-xs whitespace-pre-wrap break-all select-all">{command}</pre>
      <div className="flex items-center gap-2">
        <CopyButton text={command} label="Copy the command" />
        <span className="text-xs text-muted-foreground">The token in it works once, within a day.</span>
      </div>
    </div>
  );
}

// NewInstallCommand makes a fresh command for a node, to install its agent again.
export function NewInstallCommand({ id, name }: { id: string; name: string }) {
  const [open, setOpen] = useState(false);
  const make = useMutation({ mutationFn: () => request<{ command: string }>("POST", `/api/nodes/${id}/install`) });
  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        setOpen(next);
        if (next) make.mutate();
        else make.reset();
      }}
    >
      <DialogTrigger render={<Button variant="outline" size="sm" />}>Install command</DialogTrigger>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Install the agent on {name}</DialogTitle>
          <DialogDescription>
            Run this on the node as root, to install its agent or to install it again.
          </DialogDescription>
        </DialogHeader>
        {make.isPending && <Spinner className="text-muted-foreground" />}
        {make.error && (
          <Alert variant="destructive">
            <AlertDescription>{sentence(make.error)}</AlertDescription>
          </Alert>
        )}
        {make.data && <InstallCommand command={make.data.command} />}
        <DialogFooter>
          <Button onClick={() => setOpen(false)}>Done</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
