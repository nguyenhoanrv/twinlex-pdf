import { createContext, type ReactNode, useContext } from "react";
import { UpdateDialog, WhatsNewDialog } from "./update-dialog";
import { type AppUpdate, type UpdateActions, type UpdateDeps, useAppUpdate } from "./use-app-update";

const UpdateContext = createContext<AppUpdate | null>(null);
const UpdateCheckContext = createContext<UpdateActions["check"] | null>(null);

/** Owns the update flow for the whole app and shows its dialogs; Settings and the title bar read the same state through `useAppUpdateContext`. */
export function UpdateProvider({ children, ...deps }: UpdateDeps & { children: ReactNode }) {
  const update = useAppUpdate(deps);
  return (
    <UpdateCheckContext.Provider value={update.check}>
      <UpdateContext.Provider value={update}>
        {children}
        <UpdateDialog update={update} />
        <WhatsNewDialog update={update} />
      </UpdateContext.Provider>
    </UpdateCheckContext.Provider>
  );
}

/** Changes with every step of the download, so only small components may read it. `null` outside an `UpdateProvider` (tests of other parts). */
export const useAppUpdateContext = (): AppUpdate | null => useContext(UpdateContext);

/** Only the check function, which never changes: for the app shell, which must not re-render during a download. */
export const useUpdateCheck = (): UpdateActions["check"] | null => useContext(UpdateCheckContext);
