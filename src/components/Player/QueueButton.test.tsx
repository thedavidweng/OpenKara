import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, test, vi } from "vite-plus/test";
import { QueueButton } from "./QueueButton";

const { mockQueueState } = vi.hoisted(() => ({
  mockQueueState: {
    queue: [] as string[],
    togglePanel: vi.fn(),
    isOpen: false,
  },
}));

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string) => key,
  }),
}));

vi.mock("@/stores/queue-store", () => ({
  useQueueStore: (selector: (state: typeof mockQueueState) => unknown) =>
    selector(mockQueueState),
}));

vi.mock("@/components/Overlay/Tooltip", () => ({
  Tooltip: ({ children }: { children: React.ReactNode }) => children,
}));

describe("QueueButton", () => {
  test("exposes the unified queue button chrome", () => {
    const markup = renderToStaticMarkup(<QueueButton />);

    expect(markup).toContain('data-queue-button-visual-variant="unified"');
    expect(markup).toContain('aria-label="queue.title"');
  });

  test("uses the shared playback-bar-action-button class and 18px icon", () => {
    const markup = renderToStaticMarkup(<QueueButton />);

    expect(markup).toContain("playback-bar-action-button");
    expect(markup).toContain('data-playback-action="queue"');
    expect(markup).toContain('aria-pressed="false"');
    expect(markup).toContain('width="18"');
    expect(markup).toContain('height="18"');
    expect(markup).not.toContain("min-h-11");
    expect(markup).not.toContain("min-w-11");
    expect(markup).not.toContain("p-2.5");
    expect(markup).not.toContain("rounded-[14px]");
  });

  test("reflects the open state via aria-pressed and data-active", () => {
    mockQueueState.isOpen = true;
    const markup = renderToStaticMarkup(<QueueButton />);

    expect(markup).toContain('aria-pressed="true"');
    expect(markup).toContain('data-active="true"');
    mockQueueState.isOpen = false;
  });

  test("renders a muted count pill attached to the icon when queue is non-empty", () => {
    mockQueueState.queue = [
      { hash: "a" },
      { hash: "b" },
    ] as unknown as typeof mockQueueState.queue;
    const markup = renderToStaticMarkup(<QueueButton />);

    expect(markup).toContain('data-queue-count-badge="true"');
    expect(markup).toContain(">2<");
    expect(markup).toContain('aria-label="queue.title 2"');
    mockQueueState.queue = [];
  });
});

test("shows the queue count in a muted pill and caps it at 99+", () => {
  mockQueueState.queue = ["song-1", "song-2"];
  mockQueueState.isOpen = false;
  const markup = renderToStaticMarkup(<QueueButton />);
  expect(markup).toContain("bg-[var(--color-border-light)]");
  expect(markup).not.toContain("bg-[var(--color-accent)]");
  expect(markup).toContain(">2<");
  mockQueueState.queue = Array.from({ length: 150 }, (_, i) => `song-${i}`);
  expect(renderToStaticMarkup(<QueueButton />)).toContain(">99+<");
  mockQueueState.queue = [];
});

test("uses closed-state hover text token", () => {
  mockQueueState.isOpen = false;
  const markup = renderToStaticMarkup(<QueueButton />);
  expect(markup).toContain("hover:text-[var(--color-text)]");
});
