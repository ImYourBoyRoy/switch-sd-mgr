// ./src/views/care/CareIcon.tsx
/**
 * The small picture of an app. Order: the picture inside the app's own file on the card (read-only, cached by the engine), then the store's
 * picture (downloaded only after a "Look again", so nothing is fetched behind the person's back), then a generated tile (a colour from the name and its first letter, kit/artTile.tsx). Pictures load for visible rows only, a few at a time, and a missing picture
 * becomes the glyph at once, so a row never waits for its icon and never changes height.
 */
import { useEffect, useRef, useState } from "react";
import { useGamesApi } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import type { AppIconRef } from "../../api/careTypes";
import { Package } from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { ArtFace, artAttrs } from "../../components/kit/artTile";

/** Pictures already asked for, by what they stand for (a data URL, or null when there is none): kept for the life of the page. */
const known = new Map<string, string | null>();
const MAX_AT_ONCE = 6;
let running = 0;
const waiting: Array<() => void> = [];

function turn(work: () => Promise<void>) {
  const start = () => {
    running += 1;
    void work().finally(() => {
      running -= 1;
      waiting.shift()?.();
    });
  };
  if (running < MAX_AT_ONCE) start();
  else waiting.push(start);
}

function keyOf(icon: AppIconRef, card: string, network: boolean): string {
  return `${icon.kind}|${card}|${icon.path ?? ""}|${icon.name ?? ""}|${network ? "net" : "local"}`;
}

async function fetchIcon(api: GamesApi, icon: AppIconRef, card: string, network: boolean): Promise<string | null> {
  try {
    if (icon.kind === "nro" && icon.path) {
      const own = await api.iconGet({ kind: "nro", card, path: icon.path });
      if (own.found && own.data_url) return own.data_url;
    }
    if ((icon.kind === "catalog" || icon.kind === "nro") && icon.name) {
      const store = await api.iconGet({ kind: "catalog", name: icon.name, network });
      if (store.found && store.data_url) return store.data_url;
    }
  } catch {
    /* no picture: the glyph is shown */
  }
  return null;
}

export function CareIcon({ icon, card, network, name }: { icon: AppIconRef; card: string; network: boolean; /** The name the generated tile takes its colour and letter from (the app's own name; the store name when it is not given). */ name?: string }) {
  const api = useGamesApi();
  const key = keyOf(icon, card, network);
  const [url, setUrl] = useState<string | null>(known.get(key) ?? null);
  const [visible, setVisible] = useState(typeof IntersectionObserver === "undefined");
  const box = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    if (typeof IntersectionObserver === "undefined" || !box.current) return;
    const watcher = new IntersectionObserver((entries) => entries.some((e) => e.isIntersecting) && setVisible(true), { rootMargin: "120px" });
    watcher.observe(box.current);
    return () => watcher.disconnect();
  }, []);
  useEffect(() => {
    setUrl(known.get(key) ?? null);
    if (!visible || icon.kind === "monogram" || known.has(key)) return;
    let live = true;
    turn(async () => {
      const found = await fetchIcon(api, icon, card, network);
      known.set(key, found);
      if (live) setUrl(found);
    });
    return () => {
      live = false;
    };
  }, [api, icon, card, network, key, visible]);
  const label = name ?? icon.name ?? icon.letter ?? "";
  return (
    <span className="care-icon" ref={box} data-picture={url ? "true" : "false"} aria-hidden="true" {...(url ? {} : artAttrs(label))}>
      {url ? <img src={url} alt="" loading="lazy" draggable={false} /> : <ArtFace name={label} />}
    </span>
  );
}

/** The tile for something that is not an app (Atmosphere, Hekate, the firmware): a glyph on a generated tile, the same size as a picture. */
export function PlainIcon({ glyph = Package, name = "" }: { glyph?: LucideIcon; /** Kept for callers; the glyph is drawn, not a letter. */ letter?: string; /** What the colour is chosen from (the glyph's own name when none is given). */ name?: string }) {
  return (
    <span className="care-icon" data-picture="false" aria-hidden="true" {...artAttrs(name || glyph.displayName || "tile")}>
      <ArtFace name={name} glyph={glyph} />
    </span>
  );
}
