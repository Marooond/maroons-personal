import { buildTree, compare, matchesFilter, matchesSearch, type ProcRow } from "./model";

function p(pid: number, ppid: number, name: string, extra: Partial<ProcRow> = {}): ProcRow {
  return {
    key: `${pid}:${pid * 10}`,
    pid,
    ppid,
    name,
    createTime: String(pid * 10),
    threads: 1,
    handles: 1,
    session: 1,
    cpu: 0,
    workingSet: 0,
    privateWs: 0,
    privateBytes: 0,
    ioReadBps: null,
    ioWriteBps: null,
    gpu: null,
    exe: null,
    user: null,
    elevated: false,
    critical: false,
    accessDenied: false,
    hasWindow: false,
    isWindows: false,
    mine: false,
    protectedReason: null,
    ...extra,
  };
}

describe("process filters", () => {
  const app = p(10, 1, "chrome.exe", { hasWindow: true, mine: true });
  const bg = p(11, 1, "steamwebhelper.exe", { mine: true });
  const win = p(12, 1, "svchost.exe", { isWindows: true });
  it("splits apps, background and Windows processes", () => {
    expect(matchesFilter(app, "apps")).toBe(true);
    expect(matchesFilter(bg, "background")).toBe(true);
    expect(matchesFilter(win, "windows")).toBe(true);
    expect(matchesFilter(win, "background")).toBe(false);
    expect(matchesFilter(win, "mine")).toBe(false);
  });
  it("searches name, PID, path and user", () => {
    expect(matchesSearch(app, "chrome")).toBe(true);
    expect(matchesSearch(app, "10")).toBe(true);
    expect(matchesSearch(p(5, 1, "x.exe", { exe: "C:\\Tools\\x.exe" }), "tools")).toBe(true);
    expect(matchesSearch(app, "zzz")).toBe(false);
  });
});

describe("sorting", () => {
  it("sorts by CPU descending with PID as tie-break, unknown CPU last", () => {
    const rows = [p(1, 0, "a", { cpu: 5 }), p(2, 0, "b", { cpu: null }), p(3, 0, "c", { cpu: 50 }), p(4, 0, "d", { cpu: 5 })];
    expect(rows.sort(compare("cpu", true)).map((r) => r.pid)).toEqual([3, 4, 1, 2]);
  });
});

describe("tree", () => {
  it("nests children under parents that started before them", () => {
    const rows = [p(1, 0, "explorer.exe"), p(2, 1, "cmd.exe"), p(3, 2, "ping.exe")];
    const t = buildTree(rows, compare("name", false), new Set(), () => true);
    expect(t.map((x) => [x.row.name, x.depth])).toEqual([
      ["explorer.exe", 0],
      ["cmd.exe", 1],
      ["ping.exe", 2],
    ]);
  });
  it("does not attach a child to a newer process that reused the parent PID", () => {
    const parent = p(7, 0, "newer.exe", { createTime: "1000", key: "7:1000" });
    const child = p(8, 7, "older-child.exe", { createTime: "500", key: "8:500" });
    const t = buildTree([parent, child], compare("name", false), new Set(), () => true);
    expect(t.every((x) => x.depth === 0)).toBe(true);
  });
  it("keeps ancestors of matches and hides collapsed subtrees", () => {
    const rows = [p(1, 0, "explorer.exe"), p(2, 1, "cmd.exe"), p(3, 2, "ping.exe")];
    const only = buildTree(rows, compare("name", false), new Set(), (r) => r.name === "ping.exe");
    expect(only.map((x) => x.row.name)).toEqual(["explorer.exe", "cmd.exe", "ping.exe"]);
    const col = buildTree(rows, compare("name", false), new Set(["2:20"]), () => true);
    expect(col.map((x) => x.row.name)).toEqual(["explorer.exe", "cmd.exe"]);
  });
});
