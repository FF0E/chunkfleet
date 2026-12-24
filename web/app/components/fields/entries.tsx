import { useQuery } from "@tanstack/react-query";

import type { EntryProps } from "~/components/fields/field-input";
import {
  Combobox,
  ComboboxChip,
  ComboboxChips,
  ComboboxChipsInput,
  ComboboxContent,
  ComboboxEmpty,
  ComboboxItem,
  ComboboxList,
  ComboboxValue,
  useComboboxAnchor,
} from "~/components/ui/combobox";
import { Select, SelectContent, SelectGroup, SelectItem, SelectTrigger, SelectValue } from "~/components/ui/select";
import { short } from "~/lib/format";
import { instancesQuery, modulesQuery, playersQuery } from "~/lib/queries";

type Option = { value: string; label: string };

function Options({
  id,
  items,
  value,
  onChange,
  placeholder,
}: {
  id: string;
  items: Option[];
  value: string;
  onChange: (value: string) => void;
  placeholder?: string;
}) {
  return (
    <Select items={items} value={value || null} onValueChange={(next) => next && onChange(next)}>
      <SelectTrigger id={id} className="w-full">
        <SelectValue placeholder={placeholder} />
      </SelectTrigger>
      <SelectContent>
        <SelectGroup>
          {items.map((item) => (
            <SelectItem key={item.value} value={item.value}>
              {item.label}
            </SelectItem>
          ))}
        </SelectGroup>
      </SelectContent>
    </Select>
  );
}

// ChoiceEntry picks one of the options a field names.
export function ChoiceEntry({ id, field, value, onChange }: EntryProps) {
  return (
    <Options
      id={id}
      items={field.options.map((o) => ({ value: o, label: o }))}
      value={value}
      onChange={onChange}
      placeholder="Choose one"
    />
  );
}

// useServers names the running servers players can be on: every one but Velocity.
function useServers() {
  const modules = useQuery(modulesQuery).data ?? [];
  const running = useQuery(instancesQuery).data?.running ?? [];
  return running.flatMap((i) => {
    const module = modules.find((m) => m.name === i.module);
    if (!module || module.platform === "velocity" || i.state !== "running") return [];
    return [{ ...i, name: module.label ?? module.name }];
  });
}

// InstanceEntry picks another running server.
export function InstanceEntry({ id, value, onChange, instance }: EntryProps) {
  const items = useServers()
    .filter((s) => s.id !== instance)
    .map((s) => ({ value: s.id, label: `${s.name} ${short(s.id)}, ${s.players ?? 0} of ${s.slots ?? "?"} players` }));
  return (
    <Options
      id={id}
      items={items}
      value={value}
      onChange={onChange}
      placeholder={items.length ? "Choose a server" : "No other server runs"}
    />
  );
}

type PlayerOption = Option & { where: string };

// PlayersEntry picks any number of the players who are online on other servers.
export function PlayersEntry({ id, value, onChange, instance }: EntryProps) {
  const anchor = useComboboxAnchor();
  const servers = useServers();
  const online = useQuery({ ...playersQuery, refetchInterval: 2_000 }).data ?? [];
  const items: PlayerOption[] = online
    .filter((p) => p.instance !== instance)
    .map((p) => ({
      value: p.id,
      label: p.name,
      where: servers.find((s) => s.id === p.instance)?.name ?? "connecting",
    }));
  const chosen = value === "" ? [] : value.split(",");
  const selected = items.filter((i) => chosen.includes(i.value));
  return (
    <Combobox
      items={items}
      multiple
      value={selected}
      onValueChange={(next: PlayerOption[]) => onChange(next.map((i) => i.value).join(","))}
      isItemEqualToValue={(a: PlayerOption, b: PlayerOption) => a.value === b.value}
    >
      <ComboboxChips ref={anchor}>
        <ComboboxValue>
          {selected.map((i) => (
            <ComboboxChip key={i.value}>{i.label}</ComboboxChip>
          ))}
        </ComboboxValue>
        <ComboboxChipsInput id={id} placeholder={selected.length === 0 ? "Choose players" : undefined} />
      </ComboboxChips>
      <ComboboxContent anchor={anchor}>
        <ComboboxEmpty>
          {items.length === 0 ? "Nobody is online on another server." : "Nobody by that name."}
        </ComboboxEmpty>
        <ComboboxList>
          {(i: PlayerOption) => (
            <ComboboxItem key={i.value} value={i}>
              {i.label} <span className="text-muted-foreground">{i.where}</span>
            </ComboboxItem>
          )}
        </ComboboxList>
      </ComboboxContent>
    </Combobox>
  );
}
