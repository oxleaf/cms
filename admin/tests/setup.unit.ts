// The environment of the project `unit`: IndexedDB, and minimal stand-ins for `localStorage`,
// `location` and `matchMedia`.

import "fake-indexeddb/auto";

class MemoryStorage {
  #items = new Map<string, string>();
  get length(): number {
    return this.#items.size;
  }
  clear(): void {
    this.#items.clear();
  }
  getItem(key: string): string | null {
    return this.#items.get(key) ?? null;
  }
  key(index: number): string | null {
    return [...this.#items.keys()][index] ?? null;
  }
  removeItem(key: string): void {
    this.#items.delete(key);
  }
  setItem(key: string, value: string): void {
    this.#items.set(key, value);
  }
}

const globals = globalThis as Record<string, unknown>;
globals["localStorage"] ??= new MemoryStorage();
globals["sessionStorage"] ??= new MemoryStorage();
globals["location"] ??= {
  href: "http://localhost:8000/admin",
  origin: "http://localhost:8000",
  pathname: "/admin",
  search: "",
  assign: () => {},
  reload: () => {},
  replace: () => {},
};
globals["matchMedia"] ??= (query: string) => ({
  matches: false,
  media: query,
  addEventListener: () => {},
  removeEventListener: () => {},
});
