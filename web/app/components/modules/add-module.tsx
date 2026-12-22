import { DownloadSimpleIcon, UploadSimpleIcon } from "@phosphor-icons/react";
import { useMutation } from "@tanstack/react-query";
import { useRef, useState } from "react";

import { Button } from "~/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle, DialogTrigger } from "~/components/ui/dialog";
import { Field, FieldDescription, FieldError, FieldGroup, FieldLabel } from "~/components/ui/field";
import { Input } from "~/components/ui/input";
import { Spinner } from "~/components/ui/spinner";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";
import { addressProblem, focusFirst } from "~/lib/checks";
import { invalidateAll } from "~/lib/queries";

type Added = { name: string; sha256: string };

function added(a: Added) {
  void invalidateAll();
  toast.add({ type: "success", title: `Added a version of ${a.name}`, description: "The first version of a module becomes its active one." });
}

// UploadModule sends a zip from this computer. Through Cloudflare a zip may be at most 100 MB;
// ImportModule takes larger ones from an address.
export function UploadModule() {
  const input = useRef<HTMLInputElement>(null);
  const upload = useMutation({
    mutationFn: (file: File) => {
      const form = new FormData();
      form.append("file", file);
      return request<Added>("POST", "/api/game-modes/upload", form);
    },
    onSuccess: added,
    onError: (error) => toast.add({ type: "error", title: "The module was refused", description: sentence(error), timeout: 15_000 }),
    onSettled: () => {
      if (input.current) input.current.value = "";
    },
  });
  return (
    <>
      <input
        ref={input}
        type="file"
        accept=".zip,application/zip"
        className="hidden"
        aria-label="Module zip"
        onChange={(e) => {
          const file = e.target.files?.[0];
          if (file) upload.mutate(file);
        }}
      />
      <Button disabled={upload.isPending} onClick={() => input.current?.click()}>
        {upload.isPending ? <Spinner data-icon="inline-start" /> : <UploadSimpleIcon data-icon="inline-start" />}
        {upload.isPending ? "Uploading…" : "Upload a zip"}
      </Button>
    </>
  );
}

export function ImportModule() {
  const [open, setOpen] = useState(false);
  const [url, setUrl] = useState("");
  const [problem, setProblem] = useState<string>();
  const importing = useMutation({
    mutationFn: (url: string) => request<Added>("POST", "/api/game-modes/import", { url }),
    onSuccess: (a) => {
      added(a);
      setOpen(false);
    },
    onError: (error) => {
      setProblem(sentence(error));
      focusFirst(["import-url"]);
    },
  });
  function submit(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const p = url.trim() === "" ? "Paste the zip's address." : addressProblem(url.trim().split("/").slice(0, 3).join("/"));
    setProblem(p);
    if (p) return focusFirst(["import-url"]);
    importing.mutate(url.trim());
  }
  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        setOpen(next);
        if (!next) {
          setUrl("");
          setProblem(undefined);
          importing.reset();
        }
      }}
    >
      <DialogTrigger render={<Button variant="outline" />}>
        <DownloadSimpleIcon data-icon="inline-start" />
        Import from an address
      </DialogTrigger>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Import a module</DialogTitle>
          <DialogDescription>The core downloads the zip itself and checks it as strictly as an upload.</DialogDescription>
        </DialogHeader>
        <form id="import-module" noValidate onSubmit={submit}>
          <FieldGroup>
            <Field data-invalid={problem ? true : undefined}>
              <FieldLabel htmlFor="import-url">Address of the zip</FieldLabel>
              <Input id="import-url" type="url" value={url} aria-invalid={problem ? true : undefined} onChange={(e) => setUrl(e.target.value)} />
              <FieldError>{problem}</FieldError>
              <FieldDescription>The link to a zip, such as those in the README of chunkfleet-modules. It may be larger than Cloudflare's limit of 100 MB for uploads.</FieldDescription>
            </Field>
          </FieldGroup>
        </form>
        <DialogFooter>
          <Button type="submit" form="import-module" disabled={importing.isPending}>
            {importing.isPending && <Spinner data-icon="inline-start" />}
            Import
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
