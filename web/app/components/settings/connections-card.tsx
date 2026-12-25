import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "~/components/ui/card";
import type { Module, NodeInfo, Settings } from "~/lib/types";
import { wayTo, wayToCore } from "~/lib/ways";

function Address({ children }: { children: React.ReactNode }) {
  return (
    <code translate="no" className="bg-muted px-1 break-all">
      {children}
    </code>
  );
}

function Connection({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <div className="grid gap-1 border-t pt-3 first:border-t-0 first:pt-0 md:grid-cols-[13rem_minmax(0,1fr)] md:gap-4">
      <dt className="text-sm font-medium">{title}</dt>
      <dd className="flex flex-col gap-1 text-sm">{children}</dd>
    </div>
  );
}

function Note({ children }: { children: React.ReactNode }) {
  return <span className="text-muted-foreground">{children}</span>;
}

// ConnectionsCard lists every connection of the network with the address it really uses right now: who calls
// whom, and whether the way is direct or leads through Cloudflare. It only shows; each address is set where
// it belongs, on Settings or in a node's settings.
export function ConnectionsCard({
  settings,
  nodes,
  modules,
}: {
  settings: Settings;
  nodes: NodeInfo[];
  modules: Module[];
}) {
  const here = window.location.origin;
  const machines = settings.machines_url || here;
  const enrolled = nodes.filter((n) => n.enrolled);
  const velocity = modules.find((m) => m.platform === "velocity");
  const entrance = nodes.find((n) => n.id === velocity?.node);
  const port = velocity?.port ?? 25565;
  return (
    <Card>
      <CardHeader>
        <CardTitle>How the parts connect</CardTitle>
        <CardDescription>
          Who calls whom, at which address, and whether the way is direct or leads through Cloudflare. Game traffic is
          always direct. Only the panel and the calls to the core go through Cloudflare.
        </CardDescription>
      </CardHeader>
      <CardContent>
        <dl className="flex flex-col gap-3">
          <Connection title="Your browser to the panel">
            <span>
              <Address>{here}</Address>
            </span>
            <Note>
              {wayTo(here) === "public"
                ? "Through Cloudflare. Its tunnel hands every request to the core on the core's own machine, so that machine needs no open port for the panel."
                : "Directly, without Cloudflare."}
            </Note>
          </Connection>
          <Connection title="Nodes to the core">
            {enrolled.map((n) => {
              const core = n.core_used || n.core_url || machines;
              return (
                <span key={n.id}>
                  {n.name} calls <Address>{core}</Address>, {wayToCore(core)}.
                </span>
              );
            })}
            <Note>
              The agent on every node calls the core every two seconds, and the bridge inside Velocity keeps one
              connection to it. The core never calls a node, so a node needs no open port for this. A new node on
              another machine will use <Address>{machines}</Address>
              {settings.machines_url ? ", the address for machines below." : ", the address of this panel."}
            </Note>
          </Connection>
          <Connection title="Players to Velocity">
            {entrance ? (
              <span>
                The machine of {entrance.name}, port {port}
                {entrance.facts && entrance.facts.addresses.length > 0 && (
                  <>
                    . Its own addresses:{" "}
                    {entrance.facts.addresses.map((a, i) => (
                      <span key={a}>
                        {i > 0 && ", "}
                        <Address>{a}</Address>
                      </span>
                    ))}
                  </>
                )}
                .
              </span>
            ) : (
              <span>The machine that runs Velocity, port {port}. No Velocity has a node yet.</span>
            )}
            <Note>
              Directly, never through Cloudflare. Players type that machine's public address, or a name of yours that
              points to it. This is the only port that must be open to the internet.
            </Note>
          </Connection>
          <Connection title="Velocity to the servers">
            {enrolled.map((n) => (
              <span key={n.id}>
                {n.name}: <Address>{n.game_address}</Address>, ports {n.port_min} to {n.port_max}
                {entrance && n.id !== entrance.id && wayTo(n.game_address) === "local" && (
                  <span className="text-destructive"> (Velocity on {entrance.name} cannot reach this address)</span>
                )}
              </span>
            ))}
            <Note>
              Directly, at each node's game address, which is set in the node's settings. On Velocity's own machine that
              is 127.0.0.1. A node on another machine needs an address that Velocity's machine can reach, best on a
              private network such as WireGuard.
            </Note>
          </Connection>
          <Connection title="Servers to a database">
            <Note>
              Directly, from the node each server runs on. The values for all modules, below, hold the address, such as
              PG_HOST for the database of the permissions plugin. With servers on several machines it must be an address
              that all of them can reach.
            </Note>
          </Connection>
        </dl>
      </CardContent>
    </Card>
  );
}
