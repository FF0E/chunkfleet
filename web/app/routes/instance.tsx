import { ArrowClockwiseIcon } from "@phosphor-icons/react";
import { useSuspenseQuery } from "@tanstack/react-query";
import { Link } from "react-router";

import type { Route } from "./+types/instance";
import { CopyButton } from "~/components/copy-button";
import { Controls, ServerControls, useControl } from "~/components/instances/controls";
import { InstanceLog } from "~/components/instances/instance-log";
import { PlayersTable } from "~/components/instances/players-table";
import { LastEnd, ServerBadge } from "~/components/instances/state";
import { Alert, AlertAction, AlertDescription, AlertTitle } from "~/components/ui/alert";
import {
  Breadcrumb,
  BreadcrumbItem,
  BreadcrumbLink,
  BreadcrumbList,
  BreadcrumbPage,
  BreadcrumbSeparator,
} from "~/components/ui/breadcrumb";
import { Button } from "~/components/ui/button";
import { ago, fromUnix, percent, short, size, ticks, used } from "~/lib/format";
import { instanceQuery, instancesQuery, load, modulesQuery, playersQuery, queryClient } from "~/lib/queries";
import type { InstanceDetail } from "~/lib/types";

export function clientLoader({ params }: Route.ClientLoaderArgs) {
  return load(
    queryClient.query(instanceQuery(params.id)),
    queryClient.query(instancesQuery),
    queryClient.query(modulesQuery),
    queryClient.query(playersQuery),
  );
}

function Fact({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="flex flex-col gap-0.5">
      <dt className="text-xs text-muted-foreground">{label}</dt>
      <dd className="text-sm">{children}</dd>
    </div>
  );
}

function Facts({ instance, now }: { instance: InstanceDetail; now: number }) {
  const { running, limits } = instance;
  return (
    <dl className="grid grid-cols-2 gap-4 border p-4 sm:grid-cols-4">
      <Fact label="Players">
        {running?.players ?? 0} of {running?.slots ?? limits.slots}
      </Fact>
      <Fact label="Ticks a second, 20 is full speed">
        {running?.ticks != null
          ? `${ticks(running.ticks)}${running.pace === "normal" ? "" : `, ${running.pace}`}`
          : running?.state !== "running"
            ? "Not running"
            : instance.platform === "velocity"
              ? "None: Velocity runs no world"
              : "Not measured: this program cannot be asked"}
      </Fact>
      <Fact label="Memory">
        {running?.memory_mb ? used(running.memory_mb, limits.memory_mb) : `Up to ${size(limits.memory_mb)}`}
      </Fact>
      <Fact label="CPU, 100% is one core">
        {percent(running?.cpu ?? 0)}
        {limits.cpus !== null && ` of ${percent(limits.cpus * 100)}`}
      </Fact>
      <Fact label="Priority">{limits.cpu_weight}</Fact>
      <Fact label="Node">{instance.node_name ?? "None"}</Fact>
      <Reached instance={instance} />
      <Fact label="Up since">{running?.since ? ago(fromUnix(running.since), now) : "Not running"}</Fact>
    </dl>
  );
}

// Reached says where a server is reached and by whom. Players reach Velocity at its machine's public address.
// Every other server is reached by Velocity alone, at its node's game address.
function Reached({ instance }: { instance: InstanceDetail }) {
  const port = instance.running?.port;
  if (instance.platform === "velocity")
    return (
      <Fact label="Players join at">
        {instance.node_addresses.length > 0
          ? `${instance.node_addresses.join(" or ")}${port && port !== 25565 ? `, port ${port}` : ""}`
          : `The address of its machine${port && port !== 25565 ? `, port ${port}` : ""}`}
        <span className="block text-xs text-muted-foreground">
          Directly, on port {port ?? 25565}, which must be open to the internet. These are the machine's own addresses;
          behind a router or with a cloud provider, players use its public one.
        </span>
      </Fact>
    );
  return (
    <Fact label="Velocity reaches it at">
      {instance.running?.address ?? (port ? `Port ${port}` : "Not running")}
      <span className="block text-xs text-muted-foreground">Directly. Players never use this address.</span>
    </Fact>
  );
}

function RestartDue({ instance }: { instance: InstanceDetail }) {
  const start = useControl();
  const restart = instance.controls.find((c) => c.name === "restart");
  if (!instance.running?.stale || !restart) return null;
  return (
    <Alert>
      <ArrowClockwiseIcon />
      <AlertTitle>A restart is due</AlertTitle>
      <AlertDescription>
        It still runs with earlier settings or an earlier version. A restart brings the new ones.
      </AlertDescription>
      <AlertAction>
        <Button variant="outline" size="xs" onClick={() => start(restart)}>
          Restart
        </Button>
      </AlertAction>
    </Alert>
  );
}

// One server: how it does, who is on it, and what can be done with both. The core describes the
// controls, so a module that brings its own shows them here without a change to this page.
export default function InstancePage({ params }: Route.ComponentProps) {
  const query = useSuspenseQuery({ ...instanceQuery(params.id), refetchInterval: 2_000 });
  const instance = query.data;
  const name = instance.label ?? instance.module;
  const { running } = instance;
  return (
    <Controls instance={instance}>
      <title>{name}</title>
      <div className="flex flex-col gap-2">
        <Breadcrumb>
          <BreadcrumbList>
            <BreadcrumbItem>
              <BreadcrumbLink render={<Link to="/instances" />}>Instances</BreadcrumbLink>
            </BreadcrumbItem>
            <BreadcrumbSeparator />
            <BreadcrumbItem>
              <BreadcrumbPage>
                {name} {short(instance.id)}
              </BreadcrumbPage>
            </BreadcrumbItem>
          </BreadcrumbList>
        </Breadcrumb>
        <div className="flex flex-wrap items-center gap-2">
          <h1 className="font-heading text-lg font-semibold">{name}</h1>
          <ServerBadge server={running} switchedOn={instance.switched_on} />
          <Link to={`/modules/${instance.module}`} className="text-sm underline underline-offset-4">
            Settings and versions
          </Link>
        </div>
        {running && (
          <p className="text-sm empty:hidden">
            <LastEnd instance={running} now={query.dataUpdatedAt} />
          </p>
        )}
      </div>
      <RestartDue instance={instance} />
      <Facts instance={instance} now={query.dataUpdatedAt} />
      <ServerControls instance={instance} />
      {running && (
        <section className="flex flex-col gap-2">
          <h2 className="font-heading text-base font-semibold">
            {instance.platform === "velocity" ? "Everyone online" : "Players"}
          </h2>
          <PlayersTable instance={instance} />
        </section>
      )}
      {instance.node && <InstanceLog id={instance.id} />}
      <p className="flex flex-wrap items-center gap-2 text-sm text-muted-foreground">
        Its folder{instance.node_name && ` on ${instance.node_name}`}:
        <code translate="no" className="break-all text-foreground select-all">
          {instance.folder}
        </code>
        <CopyButton text={instance.folder} />
      </p>
    </Controls>
  );
}
