import { QueryClientProvider } from "@tanstack/react-query";
import { Links, Meta, Outlet, Scripts, ScrollRestoration } from "react-router";

import oxanium from "@fontsource-variable/oxanium/files/oxanium-latin-wght-normal.woff2?url";

import type { Route } from "./+types/root";
import "./app.css";
import { RouteError } from "~/components/route-error";
import { Spinner } from "~/components/ui/spinner";
import { Toaster } from "~/components/ui/toast";
import { TooltipProvider } from "~/components/ui/tooltip";
import { queryClient } from "~/lib/queries";
import { themeScript, useFollowTheme } from "~/lib/theme";

// The font's Latin letters load at once, beside the stylesheet that names them. Nothing loads from
// the internet: the font comes from npm.
export const links: Route.LinksFunction = () => [{ rel: "preload", href: oxanium, as: "font", type: "font/woff2", crossOrigin: "anonymous" }];

// The theme script changes <html> and theme-color before React takes over, hence
// suppressHydrationWarning. The empty icon keeps browsers from asking for /favicon.ico.
export function Layout({ children }: { children: React.ReactNode }) {
  return (
    <html lang="en" suppressHydrationWarning>
      <head>
        <meta charSet="utf-8" />
        <meta name="viewport" content="width=device-width, initial-scale=1" />
        <meta name="color-scheme" content="light dark" />
        <meta name="theme-color" content="#ffffff" suppressHydrationWarning />
        <script dangerouslySetInnerHTML={{ __html: themeScript }} />
        <link rel="icon" href="data:," />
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
      <TooltipProvider>
        <Toaster>
          <Outlet />
        </Toaster>
      </TooltipProvider>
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
