import { createContext, useContext } from "react";
import type { AdminData } from "./client";

export const DataContext = createContext<AdminData | null>(null);

/** The data client of the app. */
export function useData(): AdminData {
  const data = useContext(DataContext);
  if (data === null) throw new Error("No data client is provided.");
  return data;
}
