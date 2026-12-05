// Shapes shared by Right Now, Memory and Quick Actions (from collectors::activity / pressure).

export interface RootRef {
  pid: number;
  createTime: string;
  name: string;
}

export interface AppGroup {
  id: string;
  name: string;
  exe: string | null;
  processCount: number;
  cpu: number | null;
  /** Private working set: Task Manager's "Memory" column. */
  privateWs: number;
  privateBytes: number;
  ioReadBps: number | null;
  ioWriteBps: number | null;
  gpu: number | null;
  members: string[];
  roots: RootRef[];
  isWindows: boolean;
  hasWindow: boolean;
  protectedReason: string | null;
}

export interface Headline {
  text: string;
  appId: string | null;
  resource: "cpu" | "memory" | "io" | "gpu" | "idle";
}

export interface Change {
  atMs: number;
  kind: "started" | "spiked" | "stopped";
  appId: string;
  name: string;
  detail: string;
  isWindows: boolean;
}

export interface Growth {
  startBytes: number;
  endBytes: number;
  spanMs: number;
  bytesPerHour: number;
  r2: number;
  risingShare: number;
}

export interface LeakFlag {
  key: string;
  pid: number;
  createTime: string;
  name: string;
  exe: string | null;
  growth: Growth;
  points: [number, number][];
}

export interface LeakWatch {
  flags: LeakFlag[];
  since: number | null;
  tracked: number;
  lastSample: number | null;
  minSpanMs: number;
  intervalMs: number;
}

export interface Evidence {
  label: string;
  detail: string;
  ok: boolean;
}

export interface Pressure {
  level: "enough" | "tight" | "short";
  headline: string;
  evidence: Evidence[];
  cacheCountedAsUsedPercent: number | null;
}

export interface AppUsage {
  from: number;
  to: number;
  apps: { appId: string; name: string; peak: number; points: [number, number, number | null][] }[];
}
