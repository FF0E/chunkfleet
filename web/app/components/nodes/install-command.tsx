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
import { wayTo, wayToCore } from "~/lib/ways";

// InstallCommand shows the one command that adds a machine as a node, and says which way it takes to the
// core. Its token works once, for a day.
export function InstallCommand({ command }: { command: string }) {
  const core = /https?:\/\/[^/\s]+/.exec(command)?.[0] ?? "";
  return (
    <div className="flex flex-col gap-3">
      <pre className="overflow-x-auto bg-muted p-3 text-xs whitespace-pre-wrap break-all select-all">{command}</pre>
      <div className="flex items-center gap-2">
        <CopyButton text={command} label="Copy the command" />
        <span className="text-xs text-muted-foreground">The token in it works once, within a day.</span>
      </div>
      <p className="text-sm text-muted-foreground">
        {wayTo(core) === "local"
          ? `Run it as root on the core's own machine: ${core} is an address that only that machine reaches. For a node on another machine, open this panel by its public name, or set the address for machines on Settings, and take the command again.`
          : `Run it on the machine as root. It fetches the agent from the core at ${core}, ${wayToCore(core)}, and the agent keeps calling the core that way. On the core's own machine the agent finds the core there and calls it directly instead.`}
      </p>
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
