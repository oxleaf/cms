// Where the admin goes after signing in: the `redirect` query parameter when it is an admin path,
// else the admin home.

/** Whether the text holds a control character. */
function hasControl(text: string): boolean {
  for (let index = 0; index < text.length; index += 1) {
    const code = text.charCodeAt(index);
    if (code < 0x20 || code === 0x7f) return true;
  }
  return false;
}

/**
 * The target of a sign-in: `redirect` when it is `/admin` or starts with `/admin/`, does not start
 * with `//` and holds no backslash or control character; otherwise `/admin`.
 */
export function signInTarget(redirect: string | null | undefined): string {
  if (redirect === null || redirect === undefined) return "/admin";
  const admin = redirect === "/admin" || redirect.startsWith("/admin/");
  const unsafe = redirect.startsWith("//") || redirect.includes("\\") || hasControl(redirect);
  return admin && !unsafe ? redirect : "/admin";
}
