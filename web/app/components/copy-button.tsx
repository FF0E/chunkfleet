import { CheckIcon, CopyIcon } from "@phosphor-icons/react";
import { useState } from "react";

import { Button } from "~/components/ui/button";
import { toast } from "~/components/ui/toast";

// CopyButton copies a text with the clipboard API. That needs a secure page (HTTPS, or the core's own
// loopback address); elsewhere it says so, and the text stays selectable on the page.
export function CopyButton({ text, label = "Copy" }: { text: string; label?: string }) {
  const [copied, setCopied] = useState(false);
  async function copy() {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
      setTimeout(() => setCopied(false), 2_000);
    } catch {
      toast.add({
        type: "error",
        title: "Could not copy",
        description: "This page is not served over HTTPS. Select the text and copy it yourself.",
      });
    }
  }
  return (
    <Button type="button" variant="outline" size="sm" onClick={() => void copy()}>
      {copied ? <CheckIcon data-icon="inline-start" /> : <CopyIcon data-icon="inline-start" />}
      {copied ? "Copied" : label}
    </Button>
  );
}
