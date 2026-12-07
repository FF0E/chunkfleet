import { PlugsIcon, WarningIcon } from "@phosphor-icons/react";
import { Link } from "react-router";

import { Alert, AlertDescription, AlertTitle } from "~/components/ui/alert";
import { sentence } from "~/lib/api";
import type { Notice } from "~/lib/types";

// Notices shows the panel's problems of the moment on every page, each with a
// link to the page with the details, until they clear.
export function Notices({ notices }: { notices: Notice[] }) {
  if (notices.length === 0) return null;
  return (
    <Alert>
      <WarningIcon />
      <AlertTitle>{notices.length === 1 ? "1 problem" : `${notices.length} problems`}</AlertTitle>
      <AlertDescription>
        <ul className="flex flex-col gap-1 break-words">
          {notices.map((notice) => (
            <li key={notice.text}>
              <Link to={notice.link}>{notice.text}</Link>
            </li>
          ))}
        </ul>
      </AlertDescription>
    </Alert>
  );
}

// Unreachable says that the panel did not answer the last update, while the
// page goes on showing what it had.
export function Unreachable({ error }: { error: unknown }) {
  return (
    <Alert variant="destructive">
      <PlugsIcon />
      <AlertTitle>No answer from the panel</AlertTitle>
      <AlertDescription>{sentence(error)} The page shows what it last had and keeps asking.</AlertDescription>
    </Alert>
  );
}
