import { WarningCircleIcon } from "@phosphor-icons/react";
import { isRouteErrorResponse, useRevalidator } from "react-router";

import { Alert, AlertAction, AlertDescription, AlertTitle } from "~/components/ui/alert";
import { Button } from "~/components/ui/button";
import { sentence } from "~/lib/api";

// RouteError shows why a page could not load, as its route's ErrorBoundary.
export function RouteError({ error }: { error: unknown }) {
  const revalidator = useRevalidator();
  const message = isRouteErrorResponse(error)
    ? error.status === 404
      ? "There is no such page."
      : `${error.status} ${error.statusText}`
    : sentence(error);
  return (
    <Alert variant="destructive">
      <WarningCircleIcon />
      <AlertTitle>The page could not load</AlertTitle>
      <AlertDescription>{message}</AlertDescription>
      <AlertAction>
        <Button variant="outline" size="xs" onClick={() => revalidator.revalidate()}>
          Try again
        </Button>
      </AlertAction>
    </Alert>
  );
}
