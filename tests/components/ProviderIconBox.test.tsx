import { render } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { ProviderIconBox } from "@/components/ProviderIconBox";
import { hasIcon, isTileIcon } from "@/icons/extracted";
import { iconMetadata } from "@/icons/extracted/metadata";
import { hasLocalIcon } from "@/icons/local";
import { pngDataUri } from "../fixtures/customIcon";

describe("ProviderIconBox", () => {
  it("lets icons with their own solid background fill the box", () => {
    const { container } = render(
      <ProviderIconBox icon="88api" name="88API" size={44} glyphSize={20} />,
    );
    const box = container.firstElementChild as HTMLElement;
    const img = box.querySelector("img") as HTMLImageElement;

    expect(box.className).not.toContain("border-border-default");
    expect(img.style.width).toBe("44px");
    expect(img.className).toContain("object-cover");
  });

  it("keeps transparent logos small and centered inside a bordered box", () => {
    const { container } = render(
      <ProviderIconBox icon="dmxapi" name="DMXAPI" size={44} glyphSize={20} />,
    );
    const box = container.firstElementChild as HTMLElement;
    const img = box.querySelector("img") as HTMLImageElement;

    expect(box.className).toContain("border-border-default");
    expect(img.style.width).toBe("20px");
  });

  it("fills the box with an uploaded icon", () => {
    const { container } = render(
      <ProviderIconBox icon={pngDataUri(96, 96)} name="Acme" />,
    );
    const box = container.firstElementChild as HTMLElement;
    const img = box.querySelector("img") as HTMLImageElement;

    expect(box.className).not.toContain("border-border-default");
    expect(img.style.width).toBe("32px");
  });

  it("renders the black StepFun mark in the text color, ignoring a saved brand color", () => {
    const { container } = render(
      <ProviderIconBox icon="stepfun" name="StepFun" color="#16D6D2" />,
    );
    const icon = container.querySelector('[title="StepFun"]') as HTMLElement;

    expect(icon.style.color).toBe("");
    expect(icon.querySelector("path")?.getAttribute("fill")).toBe(
      "currentColor",
    );
  });

  it("keeps the Kimi K in the text color and its dot blue, ignoring a saved brand color", () => {
    const { container } = render(
      <ProviderIconBox icon="kimi" name="Kimi" color="#6366F1" />,
    );
    const icon = container.querySelector('[title="Kimi"]') as HTMLElement;
    const fills = [...icon.querySelectorAll("path")].map((path) =>
      path.getAttribute("fill"),
    );

    expect(icon.style.color).toBe("");
    expect(fills.sort()).toEqual(["#1783FF", "currentColor"]);
  });

  it("only marks icons that exist in the icon index", () => {
    const tiles = Object.keys(iconMetadata).filter(isTileIcon);

    expect(tiles.length).toBeGreaterThan(0);
    for (const name of tiles) {
      expect(hasIcon(name) || hasLocalIcon(name), name).toBe(true);
    }
  });
});
