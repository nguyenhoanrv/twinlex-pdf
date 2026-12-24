import { createContext, type ReactNode, useContext } from "react";
import { UpdateDialog } from "./update-dialog";
import { type AppUpdate, type UpdateDeps, useAppUpdate } from "./use-app-update";

const UpdateContext = createContext<AppUpdate | null>(null);

/** Owns the update flow for the whole app and shows its dialog; Settings reads the same state through `useAppUpdateContext`. */
export function UpdateProvider({ children, ...deps }: UpdateDeps & { children: ReactNode }) {
  const update = useAppUpdate(deps);
  return (
    <UpdateContext.Provider value={update}>
      {children}
      <UpdateDialog update={update} />
    </UpdateContext.Provider>
  );
}

/** `null` outside an `UpdateProvider` (tests of other dialogs). */
export const useAppUpdateContext = (): AppUpdate | null => useContext(UpdateContext);
