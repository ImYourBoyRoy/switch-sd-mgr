import { describe, expect, it } from "vitest";
import type { AppState, CareApp, CardStatus, StartUpItem } from "../../api/careTypes";
import { APP_FILTERS, matchesFilter } from "../care/careModel";
import type { AppFilter } from "../care/careModel";
import { allRows, filterCount, homebrewLine, isUnreadablePayload, sectionsOf } from "./homebrewModel";
import type { HomebrewRow } from "./homebrewModel";

const app = (id: string, status: string, kind: string = "app", extra: Partial<CareApp> = {}): CareApp => ({ id, name: id, kind, status, left_alone: false, latest: null, installed: null, ...extra }) as unknown as CareApp;
const startUp = (status: string, left = false): StartUpItem => ({ status, left_alone: left, installed: null, latest: null }) as unknown as StartUpItem;

const statusOf = (items: CareApp[], atmosphere: StartUpItem = startUp("current"), hekate: StartUpItem = startUp("current")): CardStatus =>
  ({
    apps: { items, catalogue: { available: false, from: null, packages: 0 } },
    start_up: { atmosphere, hekate },
  }) as unknown as CardStatus;

const ids = (rows: HomebrewRow[]) => rows.map((row) => (row.kind === "app" ? row.app.id : row.id));

describe("a boot payload whose version cannot be read", () => {
  const items = [app("fusecheck", "version_unknown", "payload"), app("sys_ftpd", "version_unknown"), app("tegra", "current", "payload")];

  it("is only recognised for payloads with an unreadable version", () => {
    expect(items.map(isUnreadablePayload)).toEqual([true, false, false]);
  });

  it("sits with what is installed, not among the things whose version is unclear", () => {
    const sections = sectionsOf(statusOf(items), "", "all");
    expect(ids(sections.unclear)).toEqual(["sys_ftpd"]);
    expect(ids(sections.installed)).toContain("fusecheck");
  });

  it("is counted on its own, so the summary never calls it up to date", () => {
    const line = homebrewLine(sectionsOf(statusOf(items), "", "all"));
    expect(line).toContain("1 boot payload with no readable version");
    expect(line).toContain("1 with an unclear version");
  });
});

describe("the groups the chips and the sections share", () => {
  const states: AppState[] = ["behind", "current", "ahead", "different", "version_unknown", "latest_unknown", "not_installed", "by_hand"];
  const items = states.map((state) => app(state, state));

  it("puts every engine state in exactly one place: behind is Update ready, current and ahead are Installed, the unclear ones are Version unclear, never a section of their own for ahead", () => {
    const s = sectionsOf(statusOf(items), "", "all");
    expect(ids(s.updates)).toEqual(["behind"]);
    expect(ids(s.installed).filter((id) => id !== "atmosphere" && id !== "hekate")).toEqual(["current", "ahead"]);
    expect(ids(s.unclear)).toEqual(["different", "version_unknown", "latest_unknown"]);
    expect(ids(s.add)).toEqual(["not_installed"]);
    expect(s.byHand.map((a) => a.id)).toEqual(["by_hand"]);
    expect(allRows(s)).toHaveLength(states.length + 2);
  });

  it("keeps a thing the card's record leaves alone in its own quiet group", () => {
    const s = sectionsOf(statusOf([app("quiet", "behind", "app", { left_alone: true })], startUp("behind", true)), "", "all");
    expect(ids(s.leftAlone)).toEqual(["atmosphere", "quiet"]);
    expect(s.updates).toEqual([]);
  });

  it("makes the number on every chip the number of rows on screen", () => {
    const status = statusOf(items, startUp("behind"), startUp("not_on_card"));
    for (const filter of APP_FILTERS) {
      const shown = allRows(sectionsOf(status, "", filter));
      expect(filterCount(status, filter), filter).toBe(shown.length);
    }
    expect(filterCount(status, "all")).toBe(states.length + 2);
    // Atmosphere is behind and Hekate is not on the card: they count with the apps in the same groups.
    expect(filterCount(status, "behind")).toBe(2);
    expect(filterCount(status, "not_installed")).toBe(2);
    expect(filterCount(status, "installed")).toBe(2);
    expect(filterCount(status, "unclear")).toBe(3);
    expect(filterCount(status, "by_hand")).toBe(1);
  });

  it("filters an app and its row the same way", () => {
    const status = statusOf(items);
    for (const filter of APP_FILTERS as AppFilter[]) {
      const rows = sectionsOf(status, "", filter);
      const appIds = allRows(rows).flatMap((row) => (row.kind === "app" ? [row.app.id] : []));
      expect([...appIds].sort(), filter).toEqual(items.filter((a) => matchesFilter(a, filter)).map((a) => a.id).sort());
    }
  });

  it("narrows every group with the search", () => {
    const s = sectionsOf(statusOf(items), "ah", "all");
    expect(ids(s.installed)).toEqual(["ahead"]);
    expect(s.updates).toEqual([]);
  });
});

describe("the start-up files", () => {
  it("follow the same groups: behind to update, unknown version unclear, a newer-than-lists card installed", () => {
    const s = sectionsOf(statusOf([], startUp("behind"), startUp("unknown_version")), "", "all");
    expect(ids(s.updates)).toEqual(["atmosphere"]);
    expect(ids(s.unclear)).toEqual(["hekate"]);
    expect(ids(sectionsOf(statusOf([], startUp("ahead"), startUp("current")), "", "installed").installed)).toEqual(["atmosphere", "hekate"]);
  });
});

describe("FTP Server and Legacy FTP", () => {
  const ftp = [app("ftp_server", "current", "app", { name: "FTP Server" }), app("ftpd_classic", "behind", "app", { name: "Legacy FTP" })];

  it("are ordinary rows: installed when current, Update ready when behind, and never a section of their own", () => {
    const s = sectionsOf(statusOf(ftp), "", "all");
    expect(ids(s.installed)).toContain("ftp_server");
    expect(ids(s.updates)).toEqual(["ftpd_classic"]);
    expect(s.unclear).toEqual([]);
    expect(homebrewLine(s)).not.toMatch(/newer than/i);
  });
});
