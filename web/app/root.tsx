import { QueryClientProvider } from "@tanstack/react-query";
import { Links, Meta, Outlet, Scripts, ScrollRestoration } from "react-router";

import oxanium from "@fontsource-variable/oxanium/files/oxanium-latin-wght-normal.woff2?url";

import type { Route } from "./+types/root";
import "./app.css";
import { RouteError } from "~/components/route-error";
import { Spinner } from "~/components/ui/spinner";
import { Toaster } from "~/components/ui/toast";
import { queryClient } from "~/lib/queries";
import { themeScript, useFollowTheme } from "~/lib/theme";

// The font's Latin letters load at once, beside the stylesheet that names them. Nothing loads from
// the internet: the font comes from npm.
export const links: Route.LinksFunction = () => [
  { rel: "preload", href: oxanium, as: "font", type: "font/woff2", crossOrigin: "anonymous" },
];

// A small picture for the browser's tab: four blocks. It lies in the page itself, so nothing is fetched for it.
const icon =
  "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 16 16'%3E%3Crect width='16' height='16' fill='%23171717'/%3E%3Cpath fill='%23fafafa' d='M3 3h4v4H3zm6 0h4v4H9zM3 9h4v4H3zm6 0h4v4H9z'/%3E%3C/svg%3E";

// The theme script changes <html> and theme-color before React takes over, hence
// suppressHydrationWarning.
export function Layout({ children }: { children: React.ReactNode }) {
  return (
    <html lang="en" suppressHydrationWarning>
      <head>
        <meta charSet="utf-8" />
        <meta name="viewport" content="width=device-width, initial-scale=1" />
        <meta name="color-scheme" content="light dark" />
        <meta name="theme-color" content="#ffffff" suppressHydrationWarning />
        <script dangerouslySetInnerHTML={{ __html: themeScript }} />
        <link rel="icon" type="image/svg+xml" href={icon} />
        <Meta />
        <Links />
      </head>
      <body>
        {children}
        <ScrollRestoration />
        <Scripts />
      </body>
    </html>
  );
}

export default function App() {
  useFollowTheme();
  return (
    <QueryClientProvider client={queryClient}>
      <Toaster>
        <Outlet />
      </Toaster>
    </QueryClientProvider>
  );
}

// The page while the app starts and loads its first data.
export function HydrateFallback() {
  return (
    <div className="flex min-h-svh items-center justify-center">
      <title>Panel</title>
      <Spinner className="text-muted-foreground" />
    </div>
  );
}

export function ErrorBoundary({ error }: Route.ErrorBoundaryProps) {
  return (
    <main className="mx-auto max-w-xl p-6">
      <title>Panel</title>
      <RouteError error={error} />
    </main>
  );
}
