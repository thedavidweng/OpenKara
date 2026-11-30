import { useEffect, useState } from "react";
import { Tooltip } from "@/components/Overlay/Tooltip";

interface AudioLevelSliderProps {
  label: string;
  value: number;
  onChange: (value: number) => void;
  onDragStart?: () => void;
  onDragEnd?: () => void;
  disabled?: boolean;
  widthClass?: string;
  ariaLabel?: string;
  inputRef?: React.RefObject<HTMLInputElement | null>;
  previewInteractive?: boolean;
  tooltip?: boolean;
}

function formatAudioLevelTooltip(label: string, value: number): string {
  return `${label} ${Math.round(value * 100)}%`;
}

export function AudioLevelSlider({
  label,
  value,
  onChange,
  onDragStart,
  onDragEnd,
  disabled = false,
  widthClass = "w-16",
  ariaLabel,
  inputRef,
  previewInteractive = false,
  tooltip = true,
}: AudioLevelSliderProps) {
  const [isDragging, setIsDragging] = useState(false);

  useEffect(() => {
    if (!isDragging) {
      return;
    }

    const handlePointerFinish = () => {
      setIsDragging(false);
      onDragEnd?.();
    };

    window.addEventListener("pointerup", handlePointerFinish);
    window.addEventListener("pointercancel", handlePointerFinish);

    return () => {
      window.removeEventListener("pointerup", handlePointerFinish);
      window.removeEventListener("pointercancel", handlePointerFinish);
    };
  }, [isDragging, onDragEnd]);

  const slider = (
    <input
      ref={inputRef}
      type="range"
      min="0"
      max="100"
      value={Math.round(value * 100)}
      onChange={(e) => onChange(Number(e.target.value) / 100)}
      onPointerDown={() => {
        setIsDragging(true);
        onDragStart?.();
      }}
      onBlur={() => {
        setIsDragging(false);
        onDragEnd?.();
      }}
      className={`native-slider audio-level-slider shrink-0 ${widthClass}`}
      disabled={disabled}
      data-preview-playback-interactive={
        previewInteractive ? "true" : undefined
      }
      data-dragging={isDragging ? "true" : undefined}
      aria-label={ariaLabel ?? label}
      aria-valuetext={`${Math.round(value * 100)}%`}
    />
  );
  return tooltip ? (
    <Tooltip label={formatAudioLevelTooltip(label, value)}>{slider}</Tooltip>
  ) : (
    slider
  );
}
