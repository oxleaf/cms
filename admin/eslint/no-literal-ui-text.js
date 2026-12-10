// The admin's lint rule `oxleaf/no-literal-ui-text`: every user-facing string comes from a
// translation key. It reports, in the admin's `.tsx` files:
//
// - JSX text that contains a letter of any script;
// - a string or template literal with a letter as the value of `aria-label`, `aria-description`,
//   `aria-roledescription`, `aria-valuetext`, `aria-placeholder`, `title`, `alt`, `placeholder` or
//   `label`;
// - a string literal with a space and a letter passed as children (`children="…"` or `{"…"}`).
//
// Text without letters (punctuation, digits, symbols such as "·", "›", "×", "*") is allowed.

const LETTER = /\p{L}/u;
const SPACED_LETTER = /(?=.*\s)(?=.*\p{L})/su;
const TEXT_ATTRIBUTES = new Set([
  "aria-label",
  "aria-description",
  "aria-roledescription",
  "aria-valuetext",
  "aria-placeholder",
  "title",
  "alt",
  "placeholder",
  "label",
]);

/** The text of a string literal or of a template literal's static parts, else `null`. */
function literalText(node) {
  if (node == null) return null;
  if (node.type === "Literal" && typeof node.value === "string") return node.value;
  if (node.type === "TemplateLiteral")
    return node.quasis.map((quasi) => quasi.value.cooked ?? "").join("");
  return null;
}

/** The literal of an attribute value: `"…"` or `{"…"}`/`{`…`}`. */
function attributeLiteral(value) {
  if (value == null) return null;
  if (value.type === "JSXExpressionContainer") return literalText(value.expression);
  return literalText(value);
}

function attributeName(node) {
  return node.name.type === "JSXNamespacedName"
    ? `${node.name.namespace.name}:${node.name.name.name}`
    : node.name.name;
}

const rule = {
  meta: {
    type: "problem",
    docs: { description: "User-facing text in the admin comes from a translation key." },
    messages: {
      text: "Literal UI text {{text}}: use t() with a translation key.",
      attribute: "Literal text in {{name}}: use t() with a translation key.",
    },
    schema: [],
  },
  create(context) {
    return {
      JSXText(node) {
        if (LETTER.test(node.value)) {
          context.report({
            node,
            messageId: "text",
            data: { text: JSON.stringify(node.value.trim()) },
          });
        }
      },
      JSXAttribute(node) {
        const name = attributeName(node);
        const text = attributeLiteral(node.value);
        if (text === null) return;
        if (TEXT_ATTRIBUTES.has(name) && LETTER.test(text)) {
          context.report({ node, messageId: "attribute", data: { name } });
        } else if (name === "children" && SPACED_LETTER.test(text)) {
          context.report({ node, messageId: "attribute", data: { name } });
        }
      },
      JSXExpressionContainer(node) {
        const parent = node.parent;
        if (parent == null || (parent.type !== "JSXElement" && parent.type !== "JSXFragment"))
          return;
        const text = literalText(node.expression);
        if (text !== null && SPACED_LETTER.test(text)) {
          context.report({ node, messageId: "text", data: { text: JSON.stringify(text) } });
        }
      },
    };
  },
};

export default {
  meta: { name: "oxleaf" },
  rules: { "no-literal-ui-text": rule },
};
