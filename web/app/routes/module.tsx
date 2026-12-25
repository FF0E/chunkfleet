import { ArrowClockwiseIcon } from "@phosphor-icons/react";
import { useMutation, useSuspenseQuery } from "@tanstack/react-query";
import { Link, data, useNavigate } from "react-router";

import type { Route } from "./+types/module";
import { Confirm } from "~/components/confirm";
import { ServerBadge } from "~/components/instances/state";
import { ModuleRun } from "~/components/modules/module-run";
import { ModuleSettings } from "~/components/modules/module-settings";
import { ModuleVersions } from "~/components/modules/module-versions";
import { Alert, AlertAction, AlertDescription, AlertTitle } from "~/components/ui/alert";
import { Badge } from "~/components/ui/badge";
import {
  Breadcrumb,
  BreadcrumbItem,
  BreadcrumbLink,
  BreadcrumbList,
  BreadcrumbPage,
  BreadcrumbSeparator,
} from "~/components/ui/breadcrumb";
import { Button } from "~/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "~/components/ui/card";
import { toast } from "~/components/ui/toast";
import { request, sentence } from "~/lib/api";
import { capital } from "~/lib/format";
import { instancesQuery, invalidateAll, load, modulesQuery, nodesQuery, queryClient } from "~/lib/queries";

export async function clientLoader({ params }: Route.ClientLoaderArgs) {
  await load(queryClient.query(modulesQuery), queryClient.query(nodesQuery), queryClient.query(instancesQuery));
  if (!queryClient.getQueryData(modulesQuery.queryKey)?.some((m) => m.name === params.name))
    throw data(null, { status: 404 });
  return null;
}

export default function ModulePage({ params }: Route.ComponentProps) {
  const modules = useSuspenseQuery({ ...modulesQuery, refetchInterval: 10_000 }).data;
  const module = modules.find((m) => m.name === params.name);
  const lobby = modules.find((m) => m.lobby);
  const { running } = useSuspenseQuery({ ...instancesQuery, refetchInterval: 2_000 }).data;
  const nodes = useSuspenseQuery(nodesQuery).data;
  const navigate = useNavigate();
  const remove = useMutation({
    mutationFn: () => request("DELETE", `/api/modules/${params.name}`),
    onSuccess: () => {
      void navigate("/modules");
      void invalidateAll();
      toast.add({ type: "success", title: `Removed ${params.name}` });
    },
    onError: (error) => toast.add({ type: "error", title: "Could not remove it", description: sentence(error) }),
  });
  const restart = useMutation({
    mutationFn: () => request("POST", `/api/modules/${params.name}/restart`),
    onSuccess: () => void invalidateAll(),
    onError: (error) => toast.add({ type: "error", title: "Could not restart it", description: sentence(error) }),
  });
  if (!module) return null; // removed a moment ago
  const name = module.label ?? module.name;
  const server = running.find((i) => i.id === module.instance);
  return (
    <>
      <title>{name}</title>
      <div className="flex flex-col gap-2">
        <Breadcrumb>
          <BreadcrumbList>
            <BreadcrumbItem>
              <BreadcrumbLink render={<Link to="/modules" />}>Modules</BreadcrumbLink>
            </BreadcrumbItem>
            <BreadcrumbSeparator />
            <BreadcrumbItem>
              <BreadcrumbPage>{name}</BreadcrumbPage>
            </BreadcrumbItem>
          </BreadcrumbList>
        </Breadcrumb>
        <div className="flex flex-wrap items-center gap-2">
          <h1 className="font-heading text-lg font-semibold">{name}</h1>
          {module.layer ? (
            <Badge variant="outline">Shared layer</Badge>
          ) : (
            <ServerBadge server={server} switchedOn={module.switched_on} />
          )}
          {module.lobby && <Badge variant="outline">Lobby</Badge>}
          {module.instance && (
            <Link to={`/instances/${module.instance}`} className="text-sm underline underline-offset-4">
              Players, controls and log
            </Link>
          )}
        </div>
        <p className="text-sm text-muted-foreground">
          {module.layer
            ? "A shared layer. It runs no server: its files are copied into every module that names it, before that module's own files."
            : `Runs ${capital(module.build ?? `${module.platform} ${module.version ?? ""}, whose exact build the core is still choosing`)}${
                module.base.length > 0
                  ? `, with the shared ${module.base.length > 1 ? "layers" : "layer"} ${module.base.join(" and ")}`
                  : ""
              }.`}{" "}
          Files and other modules name it <code translate="no">{module.name}</code>.
        </p>
      </div>
      {server?.stale && module.switched_on && (
        <Alert>
          <ArrowClockwiseIcon />
          <AlertTitle>A restart is due</AlertTitle>
          <AlertDescription>
            Its server still runs with earlier settings or an earlier version. A restart brings the new ones; its
            players go to the lobby.
          </AlertDescription>
          <AlertAction>
            <Button variant="outline" size="xs" disabled={restart.isPending} onClick={() => restart.mutate()}>
              Restart now
            </Button>
          </AlertAction>
        </Alert>
      )}
      <div className="grid items-start gap-4 lg:grid-cols-3 lg:grid-rows-[auto_1fr]">
        {!module.layer && (
          <div className="lg:col-start-3">
            <ModuleRun module={module} nodes={nodes} lobby={lobby && (lobby.label ?? lobby.name)} />
          </div>
        )}
        <div className="lg:col-span-2 lg:col-start-1 lg:row-span-2 lg:row-start-1">
          {module.settings.length > 0 ? (
            <ModuleSettings key={module.name} module={module} />
          ) : (
            <p className="text-sm text-muted-foreground">This layer has no settings.</p>
          )}
        </div>
        <div className="flex flex-col gap-4 lg:col-start-3">
          <Card>
            <CardHeader>
              <CardTitle>Versions</CardTitle>
              <CardDescription>
                Every zip you add is kept as a version. The server uses the active one from its next start, and an
                earlier one can be made active again.
              </CardDescription>
            </CardHeader>
            <CardContent>
              <ModuleVersions module={module} />
            </CardContent>
          </Card>
          <Confirm
            title={`Remove ${name}?`}
            description={
              module.persistent
                ? "Its server stops, and its folder moves to the trash on its node, where it stays for a week before it is deleted."
                : "Its versions go, and its files leave the nodes."
            }
            action="Remove"
            onConfirm={() => remove.mutate()}
          >
            <Button variant="ghost" size="sm" className="self-end" disabled={remove.isPending}>
              Remove this module
            </Button>
          </Confirm>
        </div>
      </div>
    </>
  );
}
