// What the panel's API answers, as docs/api.md describes it.

export type Notice = { text: string; link: string };

export type Facts = {
  hostname: string;
  os: string;
  arch: string;
  cpus: number;
  memory: number;
  addresses: string[] | null;
  version: string;
  mode: string;
};

export type Machine = {
  name: string;
  port_min: number;
  port_max: number;
  online: boolean;
  last_seen?: string;
  facts: Partial<Facts>; // empty until its agent reports
  address?: string;
  metrics?: { load: number; memory_free: number; disk_free: number };
  token?: string; // only in the answer that adds the machine
};

export type Module = { name: string; version: string; role: string; platform: string; kept: boolean };

export type Component = {
  name: string;
  module: string;
  version: string;
  memory: number;
  instances: number;
  ready: number;
  port: number;
  settings: Record<string, string>;
  closed: boolean; // a mode out of the lobby's menu, which takes no new players
  removed: boolean; // on its way out, gone once its servers are
};

export type SettingField = {
  name: string;
  label: string;
  help: string;
  secret: boolean;
  restart: boolean;
  declared: boolean;
  value: string;
  inherited: string;
};

export type ComponentDetail = Component & { role: string; on_demand: boolean; versions: string[]; fields: SettingField[] };

export type Crash = { time: string; exit: string; count: number; log: string[] | null };

export type BaseStatus = {
  ready: boolean;
  joinable: boolean;
  players: number;
  phase?: string;
  problems?: string[];
  not_responding?: boolean;
};

export type Instance = {
  name: string;
  component: string;
  machine: string;
  port: number;
  desired: string;
  gen: number;
  state: string;
  observed_gen: number;
  error?: string;
  crash?: Crash;
  cpu?: number;
  memory_used?: number;
  base?: BaseStatus;
  move_to?: string;
  kept: boolean;
};

export type LogAnswer = { lines: string[]; next: number; reset: boolean };
