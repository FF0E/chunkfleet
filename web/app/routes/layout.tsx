import { useSuspenseQuery } from "@tanstack/react-query";
import { Navigate, Outlet } from "react-router";

import type { Route } from "./+types/layout";
import { Notices, Unreachable } from "~/components/notices";
import { RouteError } from "~/components/route-error";
import { SiteHeader } from "~/components/site-header";
import { isUnauthorized } from "~/lib/api";
import { load, noticesQuery, queryClient, sessionQuery } from "~/lib/queries";

// Every page but the sign in page: the header, the notices, and the page.

export function clientLoader() {
  return load(queryClient.query(noticesQuery), queryClient.query(sessionQuery));
}

function Shell({ children }: { children: React.ReactNode }) {
  return (
    <div className="flex min-h-svh flex-col">
      <SiteHeader />
      <main className="mx-auto flex w-full max-w-7xl flex-1 flex-col gap-6 p-4 md:p-6">{children}</main>
    </div>
  );
}

export default function SignedIn() {
  const notices = useSuspenseQuery({ ...noticesQuery, refetchInterval: 2_000 });
  // The notices come every 2 s, so a new password or a sign out in another tab leads here to the sign
  // in page within 2 s.
  if (isUnauthorized(notices.error)) return <Navigate to="/login" replace />;
  return (
    <Shell>
      {notices.error && <Unreachable error={notices.error} />}
      <Notices notices={notices.data} />
      <Outlet />
    </Shell>
  );
}

export function ErrorBoundary({ error }: Route.ErrorBoundaryProps) {
  return (
    <Shell>
      <RouteError error={error} />
    </Shell>
  );
}
