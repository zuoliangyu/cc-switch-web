import { act, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { HoverTip } from "@/components/ui/hover-tip";

function Example() {
  const [open, setOpen] = useState(false);
  return (
    <DropdownMenu open={open} onOpenChange={setOpen}>
      <DropdownMenuTrigger>Provider / Model</DropdownMenuTrigger>
      <DropdownMenuContent>
        <DropdownMenuItem>All providers</DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

describe("DropdownMenu animation guard", () => {
  beforeEach(() => {
    vi.stubGlobal("PointerEvent", MouseEvent);
  });

  it("ignores another pointer toggle for 200ms", async () => {
    // 锁按真实时间计；机器满载时首个用例的 jsdom 样式计算就可能超过 200ms，
    // 用假定时器让「锁定期内」与「锁定期后」不受机器快慢影响。
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    try {
      render(<Example />);
      const trigger = screen.getByRole("button", { name: "Provider / Model" });

      fireEvent.pointerDown(trigger, { button: 0, ctrlKey: false });
      expect(screen.getByRole("menu")).toBeInTheDocument();
      expect(trigger).toHaveAttribute("aria-expanded", "true");

      await act(() => vi.advanceTimersByTimeAsync(0));

      expect(document.body).toHaveStyle({ pointerEvents: "none" });
      expect(trigger).toHaveClass("aria-expanded:pointer-events-auto");

      fireEvent.pointerDown(trigger, { button: 0, ctrlKey: false });
      expect(trigger).toHaveAttribute("aria-expanded", "true");

      await act(() => vi.advanceTimersByTimeAsync(220));
      fireEvent.pointerDown(trigger, { button: 0, ctrlKey: false });
      expect(trigger).toHaveAttribute("aria-expanded", "false");
    } finally {
      vi.useRealTimers();
    }
  });

  it("ignores keyboard toggles during the lock window", async () => {
    render(<Example />);
    const trigger = screen.getByRole("button", { name: "Provider / Model" });

    fireEvent.keyDown(trigger, { key: "Enter" });
    expect(trigger).toHaveAttribute("aria-expanded", "true");

    fireEvent.keyDown(trigger, { key: "Enter" });
    expect(trigger).toHaveAttribute("aria-expanded", "true");

    await act(() => new Promise((resolve) => window.setTimeout(resolve, 220)));
    fireEvent.keyDown(trigger, { key: "Enter" });
    expect(trigger).toHaveAttribute("aria-expanded", "false");
  });

  it("keeps the trigger locked while an Escape dismissal finishes", async () => {
    render(<Example />);
    const trigger = screen.getByRole("button", { name: "Provider / Model" });

    fireEvent.pointerDown(trigger, { button: 0, ctrlKey: false });
    const content = screen.getByRole("menu");
    await act(() => new Promise((resolve) => window.setTimeout(resolve, 220)));

    fireEvent.keyDown(content, { key: "Escape" });
    expect(trigger).toHaveAttribute("aria-expanded", "false");

    fireEvent.pointerDown(trigger, { button: 0, ctrlKey: false });
    expect(trigger).toHaveAttribute("aria-expanded", "false");

    await act(() => new Promise((resolve) => window.setTimeout(resolve, 220)));
    fireEvent.pointerDown(trigger, { button: 0, ctrlKey: false });
    expect(trigger).toHaveAttribute("aria-expanded", "true");
  });

  it("keeps trigger pointer-events matching aria-expanded when wrapped in HoverTip", async () => {
    function ExampleWithHoverTip() {
      const [open, setOpen] = useState(false);
      return (
        <DropdownMenu open={open} onOpenChange={setOpen}>
          <HoverTip content="More actions">
            <DropdownMenuTrigger asChild>
              <button type="button">More</button>
            </DropdownMenuTrigger>
          </HoverTip>
          <DropdownMenuContent>
            <DropdownMenuItem>Edit</DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      );
    }

    render(<ExampleWithHoverTip />);
    const trigger = screen.getByRole("button", { name: "More" });

    fireEvent.pointerDown(trigger, { button: 0, ctrlKey: false });
    expect(screen.getByRole("menu")).toBeInTheDocument();
    expect(trigger).toHaveAttribute("aria-expanded", "true");
    // HoverTip's TooltipTrigger overrides data-state, so pointer-events must rely on aria-expanded
    expect(trigger).toHaveAttribute("data-state", "closed");
    expect(trigger).toHaveClass("aria-expanded:pointer-events-auto");

    fireEvent.pointerDown(trigger, { button: 0, ctrlKey: false });
    expect(trigger).toHaveAttribute("aria-expanded", "true");

    await act(() => new Promise((resolve) => window.setTimeout(resolve, 220)));
    fireEvent.pointerDown(trigger, { button: 0, ctrlKey: false });
    expect(trigger).toHaveAttribute("aria-expanded", "false");
  });

  it("does not block non-toggle keys or secondary pointer clicks during the lock window", async () => {
    render(<Example />);
    const trigger = screen.getByRole("button", { name: "Provider / Model" });

    fireEvent.pointerDown(trigger, { button: 0, ctrlKey: false });
    const content = screen.getByRole("menu");
    await act(() => new Promise((resolve) => window.setTimeout(resolve, 220)));

    fireEvent.keyDown(content, { key: "Escape" });
    expect(trigger).toHaveAttribute("aria-expanded", "false");

    const tabEvent = new KeyboardEvent("keydown", {
      key: "Tab",
      bubbles: true,
      cancelable: true,
    });
    trigger.dispatchEvent(tabEvent);
    expect(tabEvent.defaultPrevented).toBe(false);

    const contextClick = new MouseEvent("pointerdown", {
      button: 2,
      bubbles: true,
      cancelable: true,
    });
    trigger.dispatchEvent(contextClick);
    expect(contextClick.defaultPrevented).toBe(false);
  });
});

describe("DropdownMenuContent overflow", () => {
  function openWith(className?: string) {
    render(
      <DropdownMenu open>
        <DropdownMenuTrigger>Filter</DropdownMenuTrigger>
        <DropdownMenuContent className={className}>
          <DropdownMenuItem>owner/repo</DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>,
    );
    return screen.getByRole("menu");
  }

  it("scrolls instead of clipping items that do not fit the window", () => {
    const menu = openWith("min-w-[220px]");

    expect(menu).toHaveClass(
      "max-h-[var(--radix-dropdown-menu-content-available-height)]",
      "overflow-y-auto",
    );
    expect(menu).not.toHaveClass("overflow-hidden");
  });

  it("lets a menu set its own height limit", () => {
    const menu = openWith("max-h-64 overflow-y-auto");

    expect(menu).toHaveClass("max-h-64", "overflow-y-auto");
    expect(menu).not.toHaveClass(
      "max-h-[var(--radix-dropdown-menu-content-available-height)]",
    );
  });
});
