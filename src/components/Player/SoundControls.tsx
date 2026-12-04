import { useTranslation } from "react-i18next";
import { SlidersHorizontal } from "lucide-react";
import { usePlayerStore } from "@/stores/player-store";
import { PlayerPopover } from "./PlayerPopover";
import { PreviewStemSliders } from "./PreviewStemSliders";

export function SoundControls() {
  const { t } = useTranslation();
  const hasStems = usePlayerStore(
    (s) => (s.snapshot?.preview_stems?.length ?? 0) > 0,
  );
  return (
    <PlayerPopover
      label={t("player.soundSettings")}
      triggerLabel={t("player.soundSettings")}
      triggerContent={<SlidersHorizontal size={18} aria-hidden="true" />}
      disabled={!hasStems}
      playbackAction="sound-controls"
      panelClassName="flex w-80 max-w-[85vw] flex-col gap-1"
    >
      <PreviewStemSliders />
    </PlayerPopover>
  );
}
