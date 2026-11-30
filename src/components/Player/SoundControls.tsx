import { useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { SlidersHorizontal } from "lucide-react";
import { usePlayerStore } from "@/stores/player-store";
import { PitchTempoControls } from "./PitchTempoControls";
import { PreviewStemSliders } from "./PreviewStemSliders";

export function SoundControls() {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const container = useRef<HTMLDivElement>(null);
  const id = useId();
  const songId = usePlayerStore((s) => s.snapshot?.song_id);
  useEffect(() => {
    if (!open) return;
    const dismissOutside = (event: Event) => {
      if (!container.current?.contains(event.target as Node)) setOpen(false);
    };
    const dismissEscape = (event: KeyboardEvent) => {
      if (
        event.key !== "Escape" ||
        !container.current?.contains(event.target as Node)
      )
        return;
      event.stopPropagation();
      setOpen(false);
      trigger.current?.focus();
    };
    document.addEventListener("pointerdown", dismissOutside);
    document.addEventListener("focusin", dismissOutside);
    document.addEventListener("keydown", dismissEscape);
    return () => {
      document.removeEventListener("pointerdown", dismissOutside);
      document.removeEventListener("focusin", dismissOutside);
      document.removeEventListener("keydown", dismissEscape);
    };
  }, [open]);
  return (
    <div
      ref={container}
      role="group"
      aria-label={t("player.soundSettings")}
      className="relative shrink-0"
    >
      <button
        type="button"
        ref={trigger}
        aria-label={t("player.soundSettings")}
        aria-expanded={open}
        aria-controls={id}
        disabled={!songId}
        onClick={() => setOpen(!open)}
        className="motion-icon-button playback-bar-action-button"
      >
        <SlidersHorizontal size={18} aria-hidden="true" />
      </button>
      {open && (
        <div
          id={id}
          className="app-panel-surface absolute bottom-full right-0 z-[70] mb-3 flex max-h-[70vh] w-72 max-w-[85vw] flex-col gap-3 overflow-y-auto rounded-lg border border-[var(--color-border)] bg-[var(--color-sidebar)] p-4 text-[var(--color-text)] shadow-xl"
        >
          <PreviewStemSliders />
          <PitchTempoControls />
        </div>
      )}
    </div>
  );
}
