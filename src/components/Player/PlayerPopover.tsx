import { type ReactNode, useEffect, useId, useRef, useState } from "react";

interface PlayerPopoverProps {
  label: string;
  triggerLabel: string;
  triggerContent: ReactNode;
  disabled: boolean;
  modified?: boolean;
  playbackAction: string;
  panelClassName: string;
  children: ReactNode;
}

export function PlayerPopover({
  label,
  triggerLabel,
  triggerContent,
  disabled,
  modified = false,
  playbackAction,
  panelClassName,
  children,
}: PlayerPopoverProps) {
  const [open, setOpen] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const container = useRef<HTMLDivElement>(null);
  const id = useId();
  const shown = open && !disabled;
  useEffect(() => {
    if (!shown) return;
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
  }, [shown]);
  return (
    <div ref={container} className="relative shrink-0">
      <button
        type="button"
        ref={trigger}
        aria-label={triggerLabel}
        aria-haspopup="dialog"
        aria-expanded={shown}
        aria-controls={shown ? id : undefined}
        disabled={disabled}
        data-playback-action={playbackAction}
        data-active={shown ? "true" : undefined}
        data-modified={modified ? "true" : undefined}
        onClick={() => setOpen(!open)}
        className={`motion-icon-button playback-bar-action-button ${
          disabled
            ? "text-[var(--color-text-dimmer)]"
            : modified
              ? ""
              : "text-[var(--color-text-dim)] hover:text-[var(--color-text)]"
        }`}
      >
        {triggerContent}
      </button>
      {shown && (
        <div
          id={id}
          role="dialog"
          aria-label={label}
          data-state="open"
          className={`stem-popup app-panel-surface absolute bottom-full right-0 z-[70] mb-3 rounded-xl border border-[color-mix(in_srgb,var(--color-border)_85%,transparent)] bg-[color-mix(in_srgb,var(--color-sidebar)_94%,transparent)] p-3 text-[var(--color-text)] shadow-[var(--shadow-popover)] ${panelClassName}`}
        >
          {children}
        </div>
      )}
    </div>
  );
}
