// What the core's panel API answers, as crates/core/src/api.rs writes it.

export type Session = { signed_in: boolean; name: string };

export type Notice = { text: string; link: string };

export type Facts = { hostname: string; arch: string; cpus: number; memory_mb: number; addresses: string[] };
export type Usage = { cpu: number; memory_used_mb: number; disk_free_mb: number; disk_total_mb: number };

export type NodeInfo = {
  id: string;
  name: string;
  enrolled: boolean;
  online: boolean;
  last_seen_seconds: number | null;
  agent_version: string | null;
  core_used: string | null;
  facts: Facts | null;
  usage: Usage | null;
  instances: number;
  memory_mb: number;
  memory_planned_mb: number;
  game_address: string;
  port_min: number;
  port_max: number;
  core_url: string;
  compression: boolean;
  arch: string | null;
  accepts: string[];
};

// What the core asks for, a setting or an input of a control alike: crates/core/src/fields.rs.
export type FieldKind = "text" | "number" | "switch" | "choice" | "size" | "secret" | "players" | "instance";

export type FieldSpec = {
  name: string;
  label: string;
  help: string | null;
  kind: FieldKind;
  default: string | null;
  required: boolean;
  min: number | null;
  max: number | null;
  step: number | null;
  options: string[];
};

export type Setting = FieldSpec & {
  group: string;
  live: boolean; // it reaches a running server without a restart
  value: string | null; // what the owner set; never for a secret
  has_value: boolean;
  problem: string | null; // why the package no longer allows what is set
};

export type Version = { sha256: string; origin: string; uploaded_at: string; active: boolean };

// A module: an uploaded package, such as a game mode, Velocity or a shared layer.
export type Module = {
  name: string;
  layer: boolean;
  active: string | null;
  label: string | null;
  icon: string | null;
  order: number | null;
  platform: string | null;
  version: string | null;
  persistent: boolean | null;
  bridge: boolean | null;
  memory_mb: number | null;
  slots: number | null;
  base: string[];
  build: string | null;
  versions: Version[];
  settings: Setting[];
  missing: string[];
  closing: boolean;
  nodes: string[];
  node: string | null;
  switched_on: boolean;
  restart: number;
  instance: string | null;
};

export type Exit = { at: number; kind: "clean" | "crash" | "out_of_memory"; detail: string };

export type AgentState = "preparing" | "starting" | "running" | "stopping" | "stopped" | "failed" | "ended";
export type LiveState = "starting" | "ready" | "ending" | "unknown";

export type RunningInstance = {
  id: string;
  game_mode: string | null;
  node: string;
  node_name: string | null;
  state: AgentState;
  ready: boolean;
  port: number | null;
  since: number | null;
  restart: number;
  stale: boolean; // it runs with earlier settings or an earlier version
  last_exit: Exit | null;
  error: string | null;
  cpu: number | null;
  memory_mb: number | null;
  players: number | null;
  slots: number | null;
  live_state: LiveState | null;
  address: string | null;
  bridge_connected: boolean;
  silent: boolean;
};

export type OnlinePlayer = { id: string; name: string; instance?: string };

// What can be done with a server or with a player on it: crates/core/src/controls.rs.
export type Control = {
  name: string;
  label: string;
  on: "instance" | "player";
  fields: FieldSpec[];
  confirm: string | null;
  danger: boolean;
};

export type InstanceDetail = {
  id: string;
  game_mode: string;
  label: string | null;
  platform: string | null;
  running: RunningInstance | null;
  limits: { memory_mb: number; cpus: number | null; cpu_weight: number; slots: number };
  players: OnlinePlayer[];
  controls: Control[];
};

export type InstanceEvent = { at: string; kind: string; detail: string };

export type HistoryEntry = {
  id: string;
  game_mode: string;
  node_name: string | null;
  persistent: boolean;
  created_at: string;
  ended_at: string | null;
  end_reason: string | null;
  events: InstanceEvent[];
};

export type Instances = { running: RunningInstance[]; history: HistoryEntry[]; settled: boolean };

export type NetworkValue = { name: string; value: string | null; secret: boolean; has_value: boolean };

export type Settings = {
  panel_url: string | null;
  machines_url: string | null;
  lobby: string | null;
  forwarding_secret_set: boolean;
  values: NetworkValue[];
};
