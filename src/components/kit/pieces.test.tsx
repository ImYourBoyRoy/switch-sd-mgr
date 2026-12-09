// @vitest-environment jsdom
// ./src/components/kit/pieces.test.tsx
/** The pieces a card screen is built from: button hierarchy, status pill, version chip, summary panel, stat tile, step track, fold, filter chips, item row and the card tile. */
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { Cpu } from "lucide-react";
import { t } from "../../i18n";
import { Button, CapacityRing, CardTile, FilterChips, Fold, ItemRow, StatTile, StatusPill, StepTrack, SummaryPanel, VersionChip } from "./index";

afterEach(cleanup);

describe("Button", () => {
  it("has three levels plus danger, two extra sizes, and never changes its label", () => {
    render(
      <>
        <Button variant="primary">Update all 3</Button>
        <Button>Open</Button>
        <Button variant="quiet" size="sm">
          Later
        </Button>
        <Button variant="danger" size="lg">
          Remove
        </Button>
      </>,
    );
    expect(screen.getByRole("button", { name: "Update all 3" }).className).toBe("btn-primary");
    expect(screen.getByRole("button", { name: "Open" }).className).toBe("btn-secondary");
    expect(screen.getByRole("button", { name: "Later" }).className).toBe("btn-quiet btn-sm");
    expect(screen.getByRole("button", { name: "Remove" }).className).toBe("btn-danger btn-lg");
    expect(screen.getByRole("button", { name: "Open" }).getAttribute("type")).toBe("button");
  });

  it("shows a spinner while busy and keeps the label, and still clicks when idle", () => {
    const click = vi.fn();
    const { rerender } = render(<Button onClick={click}>Read it</Button>);
    fireEvent.click(screen.getByRole("button", { name: "Read it" }));
    expect(click).toHaveBeenCalledTimes(1);
    rerender(
      <Button busy disabled>
        Read it
      </Button>,
    );
    expect(screen.getByRole("button", { name: /Read it/ }).querySelector(".inline-loader")).not.toBeNull();
  });
});

describe("StatusPill and VersionChip", () => {
  it("writes the status in words with a mark, in a tone", () => {
    render(
      <>
        <StatusPill tone="good">Up to date</StatusPill>
        <StatusPill tone="accent">Update ready</StatusPill>
        <StatusPill>Not on card</StatusPill>
      </>,
    );
    expect(screen.getByText("Up to date").getAttribute("data-tone")).toBe("good");
    expect(screen.getByText("Update ready").getAttribute("data-tone")).toBe("accent");
    expect(screen.getByText("Not on card").getAttribute("data-tone")).toBe("neutral");
    // Never colour alone: every pill carries an icon.
    for (const word of ["Up to date", "Update ready", "Not on card"]) expect(screen.getByText(word).querySelector("svg")).not.toBeNull();
  });

  it("says a version change to a screen reader as 'from to to' and shows it with an arrow", () => {
    const { container } = render(<VersionChip from="1.12.1" to="1.12.2" />);
    expect(screen.getByText(t("care.version.change", { from: "1.12.1", to: "1.12.2" }))).toBeTruthy();
    expect(container.querySelector(".version-chip svg")).not.toBeNull();
    expect(container.querySelectorAll("[aria-hidden='true'].num")).toHaveLength(2);
  });
});

describe("SummaryPanel", () => {
  it("is a labelled region coloured by mood, with the sentence, the text and the one button", () => {
    render(
      <SummaryPanel mood="behind" title="3 updates are ready." action={<Button variant="primary">Update all 3</Button>}>
        <p>You will see every change before anything is written.</p>
      </SummaryPanel>,
    );
    const panel = screen.getByRole("region", { name: "3 updates are ready." });
    expect(panel.getAttribute("data-mood")).toBe("behind");
    expect(within(panel).getByRole("heading", { level: 2 })).toBeTruthy();
    expect(within(panel).getByText("You will see every change before anything is written.")).toBeTruthy();
    expect(within(panel).getByRole("button", { name: "Update all 3" })).toBeTruthy();
  });

  it("has a mood for current, attention and neutral, and a quieter look for saved answers", () => {
    render(
      <>
        <SummaryPanel mood="current" title="One" />
        <SummaryPanel mood="attention" title="Two" />
        <SummaryPanel mood="neutral" title="Three" stale />
      </>,
    );
    expect(screen.getByRole("region", { name: "One" }).getAttribute("data-mood")).toBe("current");
    expect(screen.getByRole("region", { name: "Two" }).getAttribute("data-mood")).toBe("attention");
    expect(screen.getByRole("region", { name: "Three" }).getAttribute("data-stale")).toBe("true");
  });
});

describe("StatTile", () => {
  it("has a name, a status, one line and one action", () => {
    render(<StatTile icon={Cpu} title="Firmware" status={<StatusPill>Not read yet</StatusPill>} line="Not read from this card yet." action={<Button>Read it</Button>} />);
    const tile = screen.getByRole("article", { name: "Firmware" });
    expect(within(tile).getByRole("heading", { level: 3 })).toBeTruthy();
    expect(within(tile).getByText("Not read yet")).toBeTruthy();
    expect(within(tile).getByText("Not read from this card yet.")).toBeTruthy();
    expect(within(tile).getAllByRole("button")).toHaveLength(1);
  });
});

describe("StepTrack", () => {
  it("is a labelled list of boxes with a state each, joined by arrows (not after the last)", () => {
    const { container } = render(
      <StepTrack
        label="Where it stands"
        steps={[
          { id: "a", label: "On the card", value: "23.0.1", state: "current" },
          { id: "b", label: "Newest you can use", value: "23.5.0", sub: "Atmosphere supports it", state: "next" },
          { id: "c", label: "Newest released", value: "Not known yet", state: "unknown" },
        ]}
      />,
    );
    const list = screen.getByRole("list", { name: "Where it stands" });
    expect(within(list).getAllByRole("listitem").map((li) => li.getAttribute("data-state"))).toEqual(["current", "next", "unknown"]);
    expect(container.querySelectorAll(".step-arrow")).toHaveLength(2);
    expect(within(list).getByText("Atmosphere supports it")).toBeTruthy();
  });
});

describe("Fold", () => {
  it("keeps its title open or closed, and opens its lines on a click", () => {
    render(
      <Fold title="What happens">
        <p>Plain lines.</p>
      </Fold>,
    );
    const toggle = screen.getByRole("button", { name: "What happens" });
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    expect(screen.queryByText("Plain lines.")).toBeNull();
    fireEvent.click(toggle);
    expect(screen.getByRole("button", { name: "What happens" }).getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByText("Plain lines.")).toBeTruthy();
    expect(document.getElementById(toggle.getAttribute("aria-controls") ?? "")?.textContent).toBe("Plain lines.");
  });
});

describe("FilterChips", () => {
  it("is a radio group with counts: one chosen, a click chooses another", () => {
    const change = vi.fn();
    render(<FilterChips label="Show" value="all" onChange={change} choices={[{ id: "all", label: "All", count: 17 }, { id: "behind", label: "Update ready", count: 3 }]} />);
    const group = screen.getByRole("radiogroup", { name: "Show" });
    expect(within(group).getByRole("radio", { name: /All/ }).getAttribute("aria-checked")).toBe("true");
    expect(within(group).getByRole("radio", { name: /Update ready/ }).getAttribute("aria-checked")).toBe("false");
    fireEvent.click(within(group).getByRole("radio", { name: /Update ready/ }));
    expect(change).toHaveBeenCalledWith("behind");
  });
});

describe("ItemRow", () => {
  const art = <span className="care-icon" />;
  it("shows a proven change as a chip, with a status and one action", () => {
    render(
      <ul>
        <ItemRow art={art} name="sys-patch" sub="Keeps your games starting" change={{ from: "1.6.2", to: "1.6.3" }} status={<StatusPill tone="accent">Update ready</StatusPill>} action={<Button size="sm">Update</Button>} lean="update" />
      </ul>,
    );
    const row = screen.getByText("sys-patch").closest("li") as HTMLElement;
    expect(row.getAttribute("data-lean")).toBe("update");
    expect(within(row).getByText(t("care.version.change", { from: "1.6.2", to: "1.6.3" }))).toBeTruthy();
    expect(within(row).getByText("Update ready")).toBeTruthy();
    expect(within(row).getAllByRole("button")).toHaveLength(1);
  });

  it("shows a plain version when nothing changes and no button when there is no action", () => {
    render(
      <ul>
        <ItemRow art={art} name="Hekate" version="6.5.5" status={<StatusPill tone="good">Up to date</StatusPill>} />
      </ul>,
    );
    const row = screen.getByText("Hekate").closest("li") as HTMLElement;
    expect(within(row).getByText("6.5.5")).toBeTruthy();
    expect(within(row).queryByRole("button")).toBeNull();
    expect(row.querySelector(".version-chip")).toBeNull();
  });
});

describe("the card tile", () => {
  it("draws the card, says the space in words and tells how full the ring is", () => {
    render(<CardTile picker={<select aria-label="Choose a card" />} kind="Test card" usedPercent={34} space="41.2 GB free of 62.5 GB" health={<StatusPill tone="good">Healthy</StatusPill>} />);
    const tile = screen.getByRole("region", { name: t("card.tile.label") });
    expect(within(tile).getByText("41.2 GB free of 62.5 GB")).toBeTruthy();
    expect(within(tile).getByText("Healthy")).toBeTruthy();
    expect(within(tile).getByRole("img", { name: t("card.ring.used", { percent: 34 }) })).toBeTruthy();
    expect(tile.querySelector(".card-art")).not.toBeNull();
  });

  it("says so when the space is not known, and marks a nearly full card", () => {
    const { rerender } = render(<CapacityRing percent={null} />);
    expect(screen.getByRole("img", { name: t("card.ring.unknown") })).toBeTruthy();
    rerender(<CapacityRing percent={95} />);
    expect(screen.getByRole("img", { name: t("card.ring.used", { percent: 95 }) }).getAttribute("data-full")).toBe("true");
  });
});
