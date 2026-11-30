import { useTranslation } from "react-i18next";
import { useLyricsStore } from "@/stores/lyrics-store";
import type { LyricLine } from "@/types/ipc";

type Agent = NonNullable<LyricLine["agent"]>;

const SLOT_STYLE: Record<Agent["slot"], string> = {
  Singer1: "border-[var(--color-accent)] text-[var(--color-text)]",
  Singer2:
    "border-dashed border-[var(--color-text-dim)] text-[var(--color-text)]",
  Group: "border-double border-[var(--color-text)] text-[var(--color-text)]",
  Other: "border-[var(--color-text-dimmer)] text-[var(--color-text)]",
};

const SLOT_FALLBACK_KEY = {
  Singer1: "lyrics.singer1",
  Singer2: "lyrics.singer2",
  Group: "lyrics.both",
  Other: "lyrics.singer",
} as const satisfies Record<Agent["slot"], string>;

const multiAgentCache = new WeakMap<readonly LyricLine[], boolean>();

function hasMultipleAgents(lines: readonly LyricLine[]): boolean {
  const cached = multiAgentCache.get(lines);
  if (cached !== undefined) return cached;
  const ids = new Set<string>();
  for (const { agent } of lines) {
    if (agent?.slot === "Group") {
      multiAgentCache.set(lines, true);
      return true;
    }
    if (agent) ids.add(agent.id);
  }
  const result = ids.size > 1;
  multiAgentCache.set(lines, result);
  return result;
}

export function LyricSingerBadge({
  line,
  className = "",
}: {
  line: LyricLine;
  className?: string;
}) {
  const { t } = useTranslation();
  const isDuet = useLyricsStore((store) => hasMultipleAgents(store.lines));
  const agent = line.agent;
  const name = agent?.label?.trim();
  if (!agent || (!isDuet && !name)) return null;

  return (
    <span
      data-singer-slot={agent.slot}
      className={`inline-flex w-fit items-center rounded-full border px-2 py-0.5 font-sans text-xs font-semibold leading-none ${SLOT_STYLE[agent.slot]} ${className}`}
    >
      {name || t(SLOT_FALLBACK_KEY[agent.slot])}
    </span>
  );
}
