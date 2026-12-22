import { expect, test } from "vitest";
import { embedMarkup, type EmbedValue } from "@oxleaf/core";
import { embedCases } from "./fixtures/vectors.ts";
import { imageAsset, pdfAsset } from "./fixtures/props.ts";

test("AC-CORE-25 embedMarkup gives the player of every vector", () => {
  for (const { name, embed, player } of embedCases) {
    const markup = embedMarkup(embed as EmbedValue | null);

    expect(markup?.iframe.src, name).toBe(player?.src);
    expect(markup?.iframe.title, name).toBe(player?.title);
    expect(markup?.title, name).toBe(player?.title);
  }
  expect(embedMarkup(undefined)).toBeNull();
  expect(embedMarkup("https://youtu.be/dQw4w9WgXcQ" as unknown as EmbedValue)).toBeNull();
});

test("the play icon is centered whatever element the poster is in", () => {
  const styles = embedMarkup(embedCases[0]!.embed as EmbedValue)?.styles;

  expect(styles?.icon).toEqual({ position: "absolute", inset: "0", margin: "auto" });
});

test("the poster is the image markup with an empty alt", () => {
  const embed = embedCases[0]!.embed as EmbedValue;
  const card = imageAsset.transforms["card"]!;

  const poster = embedMarkup({ ...embed, poster: imageAsset }, { transform: "card" })?.poster;

  expect(poster?.img).toMatchObject({ src: card.src, width: 600, height: 400, alt: "" });
  expect(poster?.sources).toHaveLength(card.sources.length - 1);
  expect(embedMarkup({ ...embed, poster: pdfAsset })?.poster).toBeNull();
});
