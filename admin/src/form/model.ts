// The form model of a leaf. The edit screen builds exactly one leaf form.

/** A leaf form over the props of the edit screen. */
export interface LeafForm {
  readonly leaf: unknown;
}

/** Creates the form of the leaf the edit screen shows. */
export function createLeafForm(leaf: unknown): LeafForm {
  return { leaf };
}
