// Telemetry section shapes. Mirror the Rust collectors (serde camelCase).
import type { Reading } from "./reading";

export interface CpuSection {
  name: string | null;
  logical: number;
  total: Reading<number>;
  perCore: Reading<number[]>;
  frequencyMhz: Reading<number>;
  baseMhz: Reading<number>;
  packageTemp: Reading<number>;
  thermalZones: Reading<{ name: string; celsius: number }[]>;
  queueLength: Reading<number>;
  contextSwitches: Reading<number>;
}

export interface MemorySection {
  total: Reading<number>;
  available: Reading<number>;
  inUse: Reading<number>;
  usedPercent: Reading<number>;
  standby: Reading<number>;
  modified: Reading<number>;
  free: Reading<number>;
  commitTotal: Reading<number>;
  commitLimit: Reading<number>;
  commitPercent: Reading<number>;
  systemCache: Reading<number>;
  pagedPool: Reading<number>;
  nonpagedPool: Reading<number>;
  pageFaults: Reading<number>;
  pagesInput: Reading<number>;
  pageReads: Reading<number>;
  /** RAM held by the Memory Compression store. */
  compressed: Reading<number>;
  pressure: import("@/features/toolkit/types").Pressure;
}

export interface Adapter {
  luid: string;
  index: number;
  alias: string;
  description: string;
  kind: "ethernet" | "wifi" | "cellular" | "other";
  mac: string;
  connected: boolean;
  linkSpeedBps: number;
  rxBps: Reading<number>;
  txBps: Reading<number>;
  rxTotal: number;
  txTotal: number;
}

export interface NetworkSection {
  adapters: Adapter[];
  rxBps: Reading<number>;
  txBps: Reading<number>;
  connected: boolean;
}

export interface PhysicalDiskActivity {
  instance: string;
  activePercent: number;
  readBps: number;
  writeBps: number;
  queue: number;
  latencyMs: number;
}

export interface Volume {
  root: string;
  label: string;
  fileSystem: string;
  driveType: "fixed" | "removable" | "network" | "optical" | "ramdisk" | "unknown";
  total: number;
  free: number;
  usedPercent: number;
}

export interface DiskSection {
  disks: Reading<PhysicalDiskActivity[]>;
  totalReadBps: Reading<number>;
  totalWriteBps: Reading<number>;
  maxActivePercent: Reading<number>;
  volumes: Reading<Volume[]>;
}

export interface GpuReading {
  luid: string;
  name: string;
  vendor: string;
  utilization: Reading<number>;
  engines: Reading<Record<string, number>>;
  dedicatedUsed: Reading<number>;
  dedicatedTotal: Reading<number>;
  sharedUsed: Reading<number>;
  temperature: Reading<number>;
  powerW: Reading<number>;
  clockMhz: Reading<number>;
  memoryClockMhz: Reading<number>;
  fanPercent: Reading<number>;
  active: boolean;
}

export interface GpuSection {
  adapters: GpuReading[];
  maxUtilization: Reading<number>;
  maxTemperature: Reading<number>;
}

export interface PowerSection {
  hasBattery: boolean;
  acOnline: boolean | null;
  percent?: Reading<number> | null;
  secondsRemaining?: Reading<number> | null;
  charging?: boolean | null;
  batterySaver: boolean;
  rateW?: Reading<number> | null;
  designCapacityMwh?: Reading<number> | null;
  fullChargeCapacityMwh?: Reading<number> | null;
  wearPercent?: Reading<number> | null;
  cycleCount?: Reading<number> | null;
}

export interface SystemSection {
  uptimeSecs: Reading<number>;
  processes: Reading<number>;
  threads: Reading<number>;
  handles: Reading<number>;
  elevated: boolean;
  hostname: string;
}

export interface Sections {
  cpu: CpuSection;
  memory: MemorySection;
  network: NetworkSection;
  disk: DiskSection;
  gpu: GpuSection;
  power: PowerSection;
  system: SystemSection;
}

export interface Frame {
  t: number;
  sections: Partial<Sections>;
  errors: Record<string, string>;
  metrics: [string, number][];
}

export interface SensorCapability {
  id: string;
  label: string;
  group: string;
  status: import("./reading").DataStatus;
  source: string;
  note?: string;
}

export interface AppInfo {
  version: string;
  elevated: boolean;
  dataDir: string;
  logDir: string;
  dbSize: number;
  schemaVersion: number;
  previousCrash: string | null;
  hostname: string;
  username: string;
  homeDir: string;
}

export interface LogEntry {
  id: number;
  ts: number;
  kind: string;
  summary: string;
  details: unknown;
  ok: boolean;
}
