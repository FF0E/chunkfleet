import { PackageIcon } from "@phosphor-icons/react";
import { useSuspenseQuery } from "@tanstack/react-query";

import { ImportPackage, UploadPackage } from "~/components/game-modes/add-package";
import { ModeCard } from "~/components/game-modes/mode-card";
import { Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from "~/components/ui/empty";
import { gameModesQuery, load, nodesQuery, queryClient } from "~/lib/queries";

export function clientLoader() {
  return load(queryClient.query(gameModesQuery), queryClient.query(nodesQuery));
}

export default function GameModes() {
  const modes = useSuspenseQuery({ ...gameModesQuery, refetchInterval: 10_000 }).data;
  const nodes = useSuspenseQuery(nodesQuery).data;
  // Velocity first, then the menu's order, then by name: the order the agent starts them in.
  const runnable = modes
    .filter((m) => !m.layer)
    .sort((a, b) => Number(b.platform === "velocity") - Number(a.platform === "velocity") || (a.order ?? 0) - (b.order ?? 0) || a.name.localeCompare(b.name));
  const layers = modes.filter((m) => m.layer);
  const add = (
    <div className="flex flex-wrap gap-2">
      <UploadPackage />
      <ImportPackage />
    </div>
  );
  return (
    <>
      <title>Game modes</title>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h1 className="font-heading text-lg font-semibold">Game modes</h1>
        {modes.length > 0 && add}
      </div>
      {modes.length === 0 ? (
        <Empty className="border">
          <EmptyHeader>
            <EmptyMedia variant="icon">
              <PackageIcon />
            </EmptyMedia>
            <EmptyTitle>No game modes yet</EmptyTitle>
            <EmptyDescription>A game mode is a zip with a game module and gamemode.toml at its top. Upload shared layers first.</EmptyDescription>
          </EmptyHeader>
          <EmptyContent>{add}</EmptyContent>
        </Empty>
      ) : (
        <>
          <div className="grid items-start gap-4 lg:grid-cols-2">
            {runnable.map((mode) => (
              <ModeCard key={mode.name} mode={mode} nodes={nodes} />
            ))}
          </div>
          {layers.length > 0 && (
            <section className="flex flex-col gap-4">
              <h2 className="font-heading text-base font-semibold">Shared layers</h2>
              <div className="grid items-start gap-4 lg:grid-cols-2">
                {layers.map((mode) => (
                  <ModeCard key={mode.name} mode={mode} nodes={nodes} />
                ))}
              </div>
            </section>
          )}
        </>
      )}
    </>
  );
}
