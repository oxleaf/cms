import type { BlockProps, QuoteBlock } from "../types";

export default function Quote({ block, attrs }: BlockProps<QuoteBlock>) {
  return (
    <blockquote {...attrs}>
      <p>{block.quote}</p>
      {block.author ? <footer>{block.author}</footer> : null}
    </blockquote>
  );
}
