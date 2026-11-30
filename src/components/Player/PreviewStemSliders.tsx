import { useTranslation } from "react-i18next";
import { Volume2, VolumeX } from "lucide-react";
import { AudioLevelSlider } from "./AudioLevelSlider";
import { usePlayerStore } from "@/stores/player-store";
import type { PreviewStemChannel } from "@/types/ipc";

export function PreviewStemSliders() {
  const stems = usePlayerStore((s) => s.snapshot?.preview_stems);
  return stems?.map((stem) => <PreviewStemRow key={stem.id} stem={stem} />);
}

function PreviewStemRow({ stem }: { stem: PreviewStemChannel }) {
  const { t } = useTranslation();
  const setState = usePlayerStore((s) => s.setPreviewStemState);
  const label =
    stem.role === "accompaniment"
      ? t("stems.accompaniment")
      : stem.role === "backing_vocal"
        ? t("stems.backingVocal")
        : stem.label
          ? t("stems.namedLeadVocal", { name: stem.label })
          : t("stems.leadVocal");
  return (
    <div
      className="grid h-7 grid-cols-[1.75rem_minmax(0,1fr)_5.5rem_2.25rem] items-center gap-2"
      data-preview-stem={stem.id}
    >
      <button
        type="button"
        aria-label={t(stem.muted ? "stems.unmute" : "stems.mute", {
          stem: label,
        })}
        aria-pressed={stem.muted}
        onClick={() => void setState(stem.id, { muted: !stem.muted })}
        className={`flex size-7 items-center justify-center rounded-lg transition-colors hover:bg-[var(--color-hover)] focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-[var(--color-focus-ring)] ${
          stem.muted
            ? "text-[var(--color-text-dimmer)]"
            : "text-[var(--color-control-primary)]"
        }`}
      >
        {stem.muted ? (
          <VolumeX size={16} aria-hidden="true" />
        ) : (
          <Volume2 size={16} aria-hidden="true" />
        )}
      </button>
      <span
        className={`truncate text-[11px] ${
          stem.muted ? "text-[var(--color-text-dimmer)]" : ""
        }`}
        title={label}
      >
        {label}
      </span>
      <AudioLevelSlider
        label={label}
        value={stem.volume}
        onChange={(volume) => void setState(stem.id, { volume })}
        widthClass="w-full min-w-0"
        tooltip={false}
      />
      <span
        aria-hidden="true"
        className={`text-right text-[11px] tabular-nums ${
          stem.muted
            ? "text-[var(--color-text-dimmer)]"
            : "text-[var(--color-text-dim)]"
        }`}
      >
        {Math.round(stem.volume * 100)}%
      </span>
    </div>
  );
}
