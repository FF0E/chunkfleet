import { PlugsIcon, WarningIcon } from "@phosphor-icons/react";
import { Link } from "react-router";

import { CopyButton } from "~/components/copy-button";
import { Alert, AlertDescription, AlertTitle } from "~/components/ui/alert";
import { sentence } from "~/lib/api";
import type { Notice } from "~/lib/types";

// Notices shows the core's problems of the moment on every page, until they clear. Each leads to the
// page of the server, module or node it is about. A command to run on a machine stands beside its
// notice, ready to copy.
export function Notices({ notices }: { notices: Notice[] }) {
  if (notices.length === 0) return null;
  return (
    <Alert>
      <WarningIcon />
      <AlertTitle>{notices.length === 1 ? "1 problem" : `${notices.length} problems`}</AlertTitle>
      <AlertDescription>
        <ul className="flex flex-col gap-1.5 break-words">
          {notices.map((notice) => (
            <li key={notice.text} className="flex flex-col items-start gap-1">
              <Link to={notice.link}>{notice.text}</Link>
              {notice.command && (
                <span className="flex flex-wrap items-center gap-2">
                  <code translate="no" className="bg-muted px-1.5 py-1 text-foreground select-all">
                    {notice.command}
                  </code>
                  <CopyButton text={notice.command} />
                </span>
              )}
            </li>
          ))}
        </ul>
      </AlertDescription>
    </Alert>
  );
}

// Unreachable says that the core did not answer the last update, while the
// page goes on showing what it had.
export function Unreachable({ error }: { error: unknown }) {
  return (
    <Alert variant="destructive">
      <PlugsIcon />
      <AlertTitle>No answer from the core</AlertTitle>
      <AlertDescription>{sentence(error)} The page shows what it last had and keeps asking.</AlertDescription>
    </Alert>
  );
}
