import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { KeyboardMusic, Minus, Plus, RotateCcw } from "lucide-react";
import { usePlayerStore } from "@/stores/player-store";
import { isVideoSourceQueueId } from "@/playback";
import { PlayerPopover } from "./PlayerPopover";

const KEY_LIMIT = 6;
const TEMPO_MIN = 0.5;
const TEMPO_MAX = 1.5;
const TEMPO_STEP = 0.05;

function formatSemitones(semitones: number) {
  if (semitones > 0) return `+${semitones}`;
  if (semitones < 0) return `\u2212${Math.abs(semitones)}`;
  return "0";
}

export function KeyTempoControls() {
  const { t } = useTranslation();
  const snapshot = usePlayerStore((s) => s.snapshot);
  const setPitch = usePlayerStore((s) => s.setPitchSemitones);
  const setTempo = usePlayerStore((s) => s.setTempoRate);
  const pitch = snapshot?.pitch_semitones ?? 0;
  const tempo = snapshot?.tempo_rate ?? 1;
  const disabled = !snapshot?.song_id || isVideoSourceQueueId(snapshot.song_id);
  const keyValue = `${formatSemitones(pitch)} st`;
  const tempoValue = `${tempo.toFixed(2)}×`;
  const summary = [
    pitch !== 0 ? formatSemitones(pitch) : null,
    tempo !== 1 ? tempoValue : null,
  ]
    .filter(Boolean)
    .join(" · ");
  return (
    <PlayerPopover
      label={t("player.keyTempo")}
      triggerLabel={t("player.keyTempoState", {
        key: keyValue,
        tempo: tempoValue,
      })}
      disabled={disabled}
      modified={summary !== ""}
      playbackAction="key-tempo"
      panelClassName="flex w-max min-w-[15rem] flex-col gap-1.5"
      triggerContent={
        <>
          <KeyboardMusic size={18} aria-hidden="true" />
          {summary && (
            <span className="text-xs font-semibold tabular-nums">
              {summary}
            </span>
          )}
        </>
      }
    >
      <StepperRow
        label={t("player.key")}
        value={keyValue}
        changed={pitch !== 0}
        decrease={{
          label: t("player.lowerKey"),
          disabled: pitch <= -KEY_LIMIT,
          onClick: () => void setPitch(pitch - 1),
        }}
        increase={{
          label: t("player.raiseKey"),
          disabled: pitch >= KEY_LIMIT,
          onClick: () => void setPitch(pitch + 1),
        }}
        reset={{
          label: t("player.resetKey"),
          disabled: pitch === 0,
          onClick: () => void setPitch(0),
        }}
      />
      <StepperRow
        label={t("player.tempo")}
        value={tempoValue}
        changed={tempo !== 1}
        decrease={{
          label: t("player.decreaseTempo"),
          disabled: tempo <= TEMPO_MIN,
          onClick: () => void setTempo(Number((tempo - TEMPO_STEP).toFixed(2))),
        }}
        increase={{
          label: t("player.increaseTempo"),
          disabled: tempo >= TEMPO_MAX,
          onClick: () => void setTempo(Number((tempo + TEMPO_STEP).toFixed(2))),
        }}
        reset={{
          label: t("player.resetTempo"),
          disabled: tempo === 1,
          onClick: () => void setTempo(1),
        }}
      />
    </PlayerPopover>
  );
}

interface StepAction {
  label: string;
  disabled: boolean;
  onClick: () => void;
}

function StepperRow(props: {
  label: string;
  value: string;
  changed: boolean;
  decrease: StepAction;
  increase: StepAction;
  reset: StepAction;
}) {
  return (
    <div
      role="group"
      aria-label={props.label}
      className="flex h-8 items-center justify-between gap-4"
    >
      <span className="truncate text-[11px] text-[var(--color-text-dim)]">
        {props.label}
      </span>
      <div className="flex shrink-0 items-center gap-1.5">
        <div className="flex items-center rounded-[10px] bg-[var(--color-ghost-hover)] p-0.5">
          <StepButton action={props.decrease}>
            <Minus size={14} aria-hidden="true" />
          </StepButton>
          <output
            className={`w-[4.25rem] text-center text-[13px] font-medium tabular-nums ${
              props.changed
                ? "text-[var(--color-accent)]"
                : "text-[var(--color-text)]"
            }`}
          >
            {props.value}
          </output>
          <StepButton action={props.increase}>
            <Plus size={14} aria-hidden="true" />
          </StepButton>
        </div>
        <StepButton action={props.reset}>
          <RotateCcw size={14} aria-hidden="true" />
        </StepButton>
      </div>
    </div>
  );
}

function StepButton({
  action,
  children,
}: {
  action: StepAction;
  children: ReactNode;
}) {
  return (
    // aria-disabled keeps focus on the button when a step reaches a bound
    // or a reset returns to the default.
    <button
      type="button"
      aria-label={action.label}
      aria-disabled={action.disabled}
      onClick={action.disabled ? undefined : action.onClick}
      className="flex size-7 items-center justify-center rounded-lg text-[var(--color-text-dim)] transition-colors focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-[var(--color-focus-ring)] aria-disabled:cursor-default aria-disabled:opacity-35 [&:not([aria-disabled=true])]:hover:bg-[var(--color-hover)] [&:not([aria-disabled=true])]:hover:text-[var(--color-text)]"
    >
      {children}
    </button>
  );
}
