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
    <div className="flex flex-col gap-1" data-preview-stem={stem.id}>
      <div className="flex items-center justify-between gap-3 text-xs">
        <span className="min-w-0 break-words">{label}</span>
        <span className="tabular-nums">{Math.round(stem.volume * 100)}%</span>
      </div>
      <div className="flex items-center gap-3">
        <button
          type="button"
          aria-label={t(stem.muted ? "stems.unmute" : "stems.mute", {
            stem: label,
          })}
          aria-pressed={stem.muted}
          onClick={() => void setState(stem.id, { muted: !stem.muted })}
          className="motion-icon-button playback-bar-action-button"
        >
          {stem.muted ? (
            <VolumeX size={18} aria-hidden="true" />
          ) : (
            <Volume2 size={18} aria-hidden="true" />
          )}
        </button>
        <AudioLevelSlider
          label={label}
          value={stem.volume}
          onChange={(volume) => void setState(stem.id, { volume })}
          widthClass="w-full min-w-0"
        />
      </div>
    </div>
  );
}
