import { createInterface, emitKeypressEvents } from "node:readline";

// The two pieces of the Oxleaf mark sit beside the lowercase wordmark.
const mark = [
  ["     ▄▄███████▄▄", ""],
  ["   ▄████▀▀▀▀▀████▄", ""],
  [" ▄███▀         ▀███▄", ""],
  [" ███▀            ███▄", ""],
  ["███▀", "              ▄▄▄"],
  ["███", "        ▄▄████████"],
  ["███", "      ▄███████████"],
  [" ███", "   ▄█████▀██████▀"],
  [" ▀███▄", "▄███▀▄▄██████▀"],
  ["   ▀█", " ██▀▄███████▀"],
  ["", "      ▀ ▄█████▀▀"],
];

const word = [
  "                  ██                     ▄███",
  "                  ██                     ██",
  " ▄████▄  ██▄ ▄██  ██  ▄████▄   ▄████▄  ▀█████",
  "██▀  ▀██  ▀███▀   ██ ██▄▄▄▄██   ▄▄▄██    ██",
  "██▄  ▄██  ▄███▄   ██ ██▀▀▀▀▀▀  ██▀▀██    ██",
  " ▀████▀  ██▀ ▀██  ██  ▀█████▀  ▀██████   ██",
];

const names = {
  vue: "Vue",
  react: "React",
  sqlite: "SQLite",
  postgres: "PostgreSQL",
  "en,nl": "English + Dutch",
  en: "English",
  nl: "Dutch",
  password: "Password",
  invite: "Invitation",
  yes: "Yes",
  no: "No",
};

export function interactive(
  flags,
  stdin = process.stdin,
  stderr = process.stderr,
  env = process.env,
) {
  return Boolean(
    stdin.isTTY && stderr.isTTY && !env.CI && !flags.yes && !flags.json && !flags["password-stdin"],
  );
}

export class Cancelled extends Error {
  constructor() {
    super("Setup cancelled.");
  }
}

export function prompts(stdin = process.stdin, stderr = process.stderr, env = process.env) {
  const width = stderr.columns || 80;
  const plain = env.TERM === "dumb" || /^(C|POSIX)$/.test(env.LC_ALL || env.LC_CTYPE || env.LANG);
  const color = !plain && env.NO_COLOR === undefined && stderr.hasColors?.();
  const paint = (code, text) => (color && text ? "\x1b[" + code + "m" + text + "\x1b[0m" : text);
  const rgb = color && stderr.hasColors(1 << 24);
  const rust = (text) => paint(rgb ? "38;2;169;72;30" : "33", text);
  const leaf = (text) => paint(rgb ? "38;2;63;143;127" : "36", text);
  const bold = (text) => paint("1", text);
  const menus = !plain && width >= 58;
  const write = (text) => stderr.write(text);

  if (width >= 74 && (!stderr.rows || stderr.rows >= 22)) {
    write("\n");
    for (const [i, [ring, blade]] of mark.entries()) {
      const letters = word[i - 2];
      const gap = letters ? " ".repeat(25 - ring.length - blade.length) : "";
      const line = "  " + rust(ring) + leaf(blade) + gap + bold(letters ?? "") + "\n";
      write(plain ? line.replaceAll("█", "#").replaceAll("▄", "+").replaceAll("▀", '"') : line);
    }
  }
  write("\n  " + bold("Oxleaf") + "  /  New site\n");
  if (menus) write("  ← → choose    Enter accept    Ctrl+C cancel\n");
  write("\n");

  function question(label, fallback) {
    const prompt = "  " + leaf(plain ? ">" : "›") + " " + bold(label) + " [" + fallback + "] ";
    const lines = createInterface({ input: stdin, output: stderr, terminal: !plain });
    return new Promise((resolve, reject) => {
      lines.once("SIGINT", () => lines.close());
      lines.once("close", () => reject(new Cancelled()));
      lines.question(prompt, (answer) => {
        resolve(answer.trim() || fallback);
        lines.close();
      });
    });
  }

  async function select(label, choices, fallback) {
    if (!menus) return question(label + " (" + choices.join("/") + ")", fallback);
    let active = choices.indexOf(fallback);
    const title = "  " + leaf("›") + " " + bold(label) + "   ";
    const render = () => {
      const items = choices.map((value, i) =>
        i === active ? leaf(bold("[" + names[value] + "]")) : " " + names[value] + " ",
      );
      write("\r" + title + items.join("  "));
    };
    const wasRaw = stdin.isRaw;
    emitKeypressEvents(stdin);
    stdin.setRawMode(true);
    let press;
    let cancel;
    try {
      return await new Promise((resolve, reject) => {
        cancel = () => reject(new Cancelled());
        press = (_, key) => {
          if (!key) return;
          if (key.name === "escape" || (key.ctrl && ["c", "d"].includes(key.name))) return cancel();
          if (key.name === "return" || key.name === "enter") return resolve(choices[active]);
          if (["left", "up"].includes(key.name))
            active = (active + choices.length - 1) % choices.length;
          else if (["right", "down", "tab"].includes(key.name))
            active = (active + 1) % choices.length;
          else {
            const match = choices.findIndex((value) => value.startsWith(key.name));
            if (match < 0) return;
            active = match;
          }
          render();
        };
        stdin.on("keypress", press);
        stdin.once("end", cancel);
        stdin.resume();
        render();
      });
    } finally {
      stdin.off("keypress", press);
      stdin.off("end", cancel);
      stdin.setRawMode(wasRaw);
      stdin.pause();
      write("\n");
    }
  }
  function progress(step) {
    write("  " + leaf(plain ? ">" : "›") + " " + step + "\n");
  }
  return { question, select, progress };
}
