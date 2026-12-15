import type { BlockComponentProps } from "@oxleaf/react";

export default function Quote({ block, attrs }: BlockComponentProps<"quote">) {
  return (
    <blockquote {...attrs} className="border-l-4 border-leaf pl-6 text-xl italic">
      <p>{block.quote}</p>
      {block.author && <footer className="mt-2 text-sm not-italic">{block.author}</footer>}
    </blockquote>
  );
}
