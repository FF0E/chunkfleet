import { CheckIcon, DownloadSimpleIcon, UploadSimpleIcon, XIcon } from "@phosphor-icons/react";
import { useMutation } from "@tanstack/react-query";
import { useRef, useState } from "react";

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
import { Field, FieldDescription, FieldError, FieldGroup, FieldLabel } from "~/components/ui/field";
import { Spinner } from "~/components/ui/spinner";
import { Textarea } from "~/components/ui/textarea";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";
import { focusFirst } from "~/lib/checks";
import { invalidateAll } from "~/lib/queries";

// What the core says about a zip it took in: whether its module is new, and whether the zip is a version
// that was not there yet.
type Added = { name: string; created: boolean; added: boolean };

function outcome(a: Added) {
  if (a.created) return `Added ${a.name}.`;
  if (a.added) return `A new version of ${a.name}. Make it active on its page to use it.`;
  return `${a.name} is here already, in this version.`;
}

// UploadModule sends a zip from this computer. Through Cloudflare a zip may be at most 100 MB;
// ImportModule takes larger ones from an address.
export function UploadModule() {
  const input = useRef<HTMLInputElement>(null);
  const upload = useMutation({
    mutationFn: (file: File) => {
      const form = new FormData();
      form.append("file", file);
      return request<Added>("POST", "/api/modules/upload", form);
    },
    onSuccess: (a) => {
      void invalidateAll();
      toast.add({ type: "success", title: outcome(a) });
    },
    onError: (error) =>
      toast.add({ type: "error", title: "The module was refused", description: sentence(error), timeout: 15_000 }),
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
      <Button variant="outline" disabled={upload.isPending} onClick={() => input.current?.click()}>
        {upload.isPending ? <Spinner data-icon="inline-start" /> : <UploadSimpleIcon data-icon="inline-start" />}
        {upload.isPending ? "Uploading…" : "Upload a zip"}
      </Button>
    </>
  );
}

type Result = { url: string; ok: boolean; text: string };

// Takes the addresses one after the other. One that is refused is tried once more at the end: a module
// that needs a shared layer may stand before it in the list.
async function importAll(urls: string[], progress: (done: number) => void) {
  const results = new Map<string, Result>();
  let queue = urls;
  for (const last of [false, true]) {
    const refused: string[] = [];
    for (const url of queue) {
      try {
        results.set(url, {
          url,
          ok: true,
          text: outcome(await request<Added>("POST", "/api/modules/import", { url })),
        });
      } catch (error) {
        if (last) results.set(url, { url, ok: false, text: sentence(error) });
        else refused.push(url);
      }
      progress(results.size);
    }
    queue = refused;
  }
  return urls.map((url) => results.get(url)!);
}

// ImportModule takes modules from their addresses: one, or a whole list at once, as when a network is set up.
export function ImportModule() {
  const [open, setOpen] = useState(false);
  const [text, setText] = useState("");
  const [problem, setProblem] = useState<string>();
  const [done, setDone] = useState(0);
  const urls = [...new Set(text.split(/\s+/).filter(Boolean))];
  const importing = useMutation({
    mutationFn: (urls: string[]) => importAll(urls, setDone),
    onSettled: () => void invalidateAll(),
  });
  function submit(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const wrong = urls.find((u) => !/^https?:\/\/\S+$/.test(u));
    const p =
      urls.length === 0
        ? "Paste the address of a zip."
        : wrong && `${wrong} is not an address. One starts with https://.`;
    setProblem(p);
    if (p) return focusFirst(["import-urls"]);
    setDone(0);
    importing.mutate(urls);
  }
  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (importing.isPending) return;
        setOpen(next);
        if (!next) {
          setText("");
          setProblem(undefined);
          importing.reset();
        }
      }}
    >
      <DialogTrigger render={<Button />}>
        <DownloadSimpleIcon data-icon="inline-start" />
        Import from addresses
      </DialogTrigger>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Import modules</DialogTitle>
          <DialogDescription>
            The core downloads each zip itself and checks it as strictly as an upload.
          </DialogDescription>
        </DialogHeader>
        {importing.data ? (
          <ul className="flex flex-col gap-2 text-sm">
            {importing.data.map((r) => (
              <li key={r.url} className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-2">
                {r.ok ? (
                  <CheckIcon className="mt-0.5 size-4" aria-label="Done" />
                ) : (
                  <XIcon className="mt-0.5 size-4 text-destructive" aria-label="Refused" />
                )}
                <span className="flex flex-col">
                  <span className={r.ok ? undefined : "text-destructive"}>{r.text}</span>
                  <span className="truncate text-xs text-muted-foreground" title={r.url}>
                    {r.url}
                  </span>
                </span>
              </li>
            ))}
          </ul>
        ) : (
          <form id="import-module" noValidate onSubmit={submit}>
            <FieldGroup>
              <Field data-invalid={problem ? true : undefined}>
                <FieldLabel htmlFor="import-urls">Addresses of the zips</FieldLabel>
                <Textarea
                  id="import-urls"
                  rows={4}
                  spellCheck={false}
                  placeholder="https://…/velocity.zip"
                  className="break-all"
                  value={text}
                  disabled={importing.isPending}
                  aria-invalid={problem ? true : undefined}
                  onChange={(e) => setText(e.target.value)}
                />
                <FieldError>{problem}</FieldError>
                <FieldDescription>
                  One on each line, in any order. The README of chunkfleet-modules lists the links of a first network. A
                  zip may be larger than Cloudflare's limit of 100 MB for uploads.
                </FieldDescription>
              </Field>
            </FieldGroup>
          </form>
        )}
        <DialogFooter>
          {importing.data ? (
            <Button onClick={() => setOpen(false)}>Done</Button>
          ) : (
            <Button type="submit" form="import-module" disabled={importing.isPending}>
              {importing.isPending && <Spinner data-icon="inline-start" />}
              {importing.isPending
                ? `Importing ${Math.min(done + 1, urls.length)} of ${urls.length}…`
                : urls.length > 1
                  ? `Import ${urls.length} modules`
                  : "Import"}
            </Button>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
