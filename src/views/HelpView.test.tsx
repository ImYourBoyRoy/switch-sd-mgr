// @vitest-environment jsdom
// ./src/views/HelpView.test.tsx
/** Help: the short answers, and Activity as a readable list the person can narrow to one kind of line. */
import { afterEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { t } from "../i18n";
import type { LogEntry } from "../app-types";
import { HelpView, filterActivity } from "./HelpView";

afterEach(cleanup);

const logs: LogEntry[] = [
  { timestamp: "10:00:01", type: "info", message: "Looked at SWITCHTEST" },
  { timestamp: "10:00:09", type: "success", message: "Updated Atmosphere" },
  { timestamp: "10:01:00", type: "error", message: "Could not reach the store" },
  { timestamp: "10:02:00", type: "success", message: "Updated Hekate" },
];

describe("Activity", () => {
  it("keeps the lines of one kind, in the order they happened, and all of them for 'all'", () => {
    expect(filterActivity(logs, "all")).toHaveLength(4);
    expect(filterActivity(logs, "success").map((l) => l.message)).toEqual(["Updated Atmosphere", "Updated Hekate"]);
    expect(filterActivity(logs, "warn")).toEqual([]);
  });

  it("shows a chip per kind that happened, with its count, and narrows the list when one is chosen", () => {
    render(<HelpView logs={logs} openWalkthrough={() => undefined} openSettings={() => undefined} openExternal={() => undefined} />);
    const list = screen.getByRole("list", { name: t("help.activity.title") });
    expect(within(list).getAllByRole("listitem")).toHaveLength(4);
    expect(screen.getByRole("radio", { name: /^Everything\s*4$/ })).toBeTruthy();
    expect(screen.queryByRole("radio", { name: /^Careful/ })).toBeNull();
    fireEvent.click(screen.getByRole("radio", { name: /^Problem\s*1$/ }));
    expect(within(screen.getByRole("list", { name: t("help.activity.title") })).getAllByRole("listitem")).toHaveLength(1);
    expect(screen.getByText("Could not reach the store")).toBeTruthy();
    expect(screen.queryByText("Updated Hekate")).toBeNull();
  });

  it("says nothing has happened yet when the list is empty, with no chips", () => {
    render(<HelpView logs={[]} openWalkthrough={() => undefined} openSettings={() => undefined} openExternal={() => undefined} />);
    expect(screen.getByText(t("help.activity.empty"))).toBeTruthy();
    expect(screen.queryByRole("radiogroup", { name: t("help.activity.filter") })).toBeNull();
  });
});
