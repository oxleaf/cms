/** The attributes every block's own root element carries. */
export type BlockAttrs = { "data-oxleaf-uid": string; "data-oxleaf-block": string };

/** The attributes of a block's root element: its identifier and its type. */
export function blockAttrs(block: { _uid: string; _type: string }): BlockAttrs {
  return { "data-oxleaf-uid": block._uid, "data-oxleaf-block": block._type };
}
