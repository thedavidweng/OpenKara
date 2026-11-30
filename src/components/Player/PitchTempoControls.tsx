import { useTranslation } from "react-i18next";
import { usePlayerStore } from "@/stores/player-store";
import { isVideoSourceQueueId } from "@/playback";

export function PitchTempoControls() {
  const { t } = useTranslation();
  const snapshot = usePlayerStore((s) => s.snapshot);
  const setPitch = usePlayerStore((s) => s.setPitchSemitones);
  const setTempo = usePlayerStore((s) => s.setTempoRate);
  const pitch = snapshot?.pitch_semitones ?? 0;
  const tempo = snapshot?.tempo_rate ?? 1;
  const disabled = !snapshot?.song_id || isVideoSourceQueueId(snapshot.song_id);
  return (
    <div className="flex flex-col gap-3">
      <Stepper
        label={t("player.pitch")}
        value={`${pitch > 0 ? "+" : ""}${pitch} st`}
        decrease={t("player.decreasePitch")}
        increase={t("player.increasePitch")}
        reset={t("player.resetPitch")}
        resetText={t("player.reset")}
        atMin={disabled || pitch <= -6}
        atMax={disabled || pitch >= 6}
        disabled={disabled}
        onDecrease={() => void setPitch(pitch - 1)}
        onIncrease={() => void setPitch(pitch + 1)}
        onReset={() => void setPitch(0)}
      />
      <Stepper
        label={t("player.tempo")}
        value={`${tempo.toFixed(2)}x`}
        decrease={t("player.decreaseTempo")}
        increase={t("player.increaseTempo")}
        reset={t("player.resetTempo")}
        resetText={t("player.reset")}
        atMin={disabled || tempo <= 0.5}
        atMax={disabled || tempo >= 1.5}
        disabled={disabled}
        onDecrease={() => void setTempo(Number((tempo - 0.05).toFixed(2)))}
        onIncrease={() => void setTempo(Number((tempo + 0.05).toFixed(2)))}
        onReset={() => void setTempo(1)}
      />
    </div>
  );
}

function Stepper(props: {
  label: string;
  value: string;
  decrease: string;
  increase: string;
  reset: string;
  resetText: string;
  atMin: boolean;
  atMax: boolean;
  disabled: boolean;
  onDecrease: () => void;
  onIncrease: () => void;
  onReset: () => void;
}) {
  const buttonClass =
    "min-h-8 min-w-8 rounded border border-[var(--color-border)] px-2 hover:bg-[var(--color-hover)] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--color-focus-ring)] disabled:opacity-40";
  return (
    <div
      role="group"
      aria-label={props.label}
      className="flex flex-col gap-2 text-xs"
    >
      <div className="flex justify-between gap-3">
        <span>{props.label}</span>
        <output className="tabular-nums">{props.value}</output>
      </div>
      <div className="flex gap-2">
        <button
          type="button"
          className={buttonClass}
          aria-label={props.decrease}
          disabled={props.atMin}
          onClick={props.onDecrease}
        >
          −
        </button>
        <button
          type="button"
          className={buttonClass}
          aria-label={props.increase}
          disabled={props.atMax}
          onClick={props.onIncrease}
        >
          +
        </button>
        <button
          type="button"
          className={`${buttonClass} ml-auto`}
          aria-label={props.reset}
          disabled={props.disabled}
          onClick={props.onReset}
        >
          {props.resetText}
        </button>
      </div>
    </div>
  );
}
