import { CheckCircleIcon, CircleIcon } from "@phosphor-icons/react";
import { useQuery } from "@tanstack/react-query";
import { Link } from "react-router";

import { Button } from "~/components/ui/button";
import { modulesQuery, nodesQuery, settingsQuery } from "~/lib/queries";

// GettingStarted stands where the servers would, while none runs: the steps from an empty panel to a
// network, each ticked off once it is done, with the next one to take.
export function GettingStarted() {
  const nodes = useQuery(nodesQuery).data ?? [];
  const modules = useQuery(modulesQuery).data ?? [];
  const settings = useQuery(settingsQuery).data;
  const servers = modules.filter((m) => !m.layer);
  const waiting = servers.filter((m) => m.switched_on).length;
  const steps = [
    {
      done: nodes.some((n) => n.enrolled),
      title: "Add a node",
      text: "A node is a machine that runs game servers. The machine the core runs on can be one. You give it a name and run one command on it.",
      to: "/nodes",
      action: "Open Nodes",
    },
    {
      done: servers.length > 0,
      title: "Import the modules",
      text: "A module is something to run: Velocity, which is the way in for players, a lobby, a survival world. The README of chunkfleet-modules lists a link for each. Paste them all at once, or upload zips of your own.",
      to: "/modules",
      action: "Open Modules",
    },
    {
      done: Boolean(settings?.lobby),
      title: "Have a lobby",
      text: "The server players land on when they join, and return to with /lobby. A module that is made as a lobby becomes it by itself. Any other module that runs a server can be made the lobby on its own page.",
      to: "/modules",
      action: "Open Modules",
    },
    {
      done: false,
      title: "Switch the servers on",
      text:
        waiting > 0
          ? `${waiting} switched on and not running yet. Before a first start the core fetches the server programs, which takes a few minutes. The notices at the top say what a server waits for.`
          : "Each module's page has the switch. Velocity comes first, since players join through it: at the address of the machine it runs on, port 25565.",
      to: "/modules",
      action: "Open Modules",
    },
  ];
  const next = steps.findIndex((s) => !s.done);
  return (
    <section className="flex flex-col gap-4 border p-4">
      <div>
        <h2 className="font-heading text-base font-semibold">
          {waiting > 0 ? "No server runs yet" : "No server runs"}
        </h2>
        <p className="text-sm text-muted-foreground">These steps lead from an empty panel to a network.</p>
      </div>
      <ol className="flex flex-col gap-3">
        {steps.map((step, i) => (
          <li key={step.title} className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 text-sm">
            {step.done ? (
              <CheckCircleIcon weight="fill" className="mt-0.5 size-4" aria-label="Done" />
            ) : (
              <CircleIcon className="mt-0.5 size-4 text-muted-foreground" aria-hidden />
            )}
            <div className="flex flex-col items-start gap-1">
              <span className={step.done ? "text-muted-foreground" : "font-medium"}>{step.title}</span>
              {!step.done && <span className="text-muted-foreground">{step.text}</span>}
              {i === next && (
                <Button size="sm" className="mt-1" render={<Link to={step.to} />}>
                  {step.action}
                </Button>
              )}
            </div>
          </li>
        ))}
      </ol>
    </section>
  );
}
