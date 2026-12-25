// What the update flow must remember across a restart, in its own store file (`update.json`). Every write is flushed to disk before it resolves:
// on Windows the installer ends the process at once.
import { load, type Store } from "@tauri-apps/plugin-store";
import { z } from "zod";

const pendingSchema = z.object({
  /** Version that started the update. */
  from: z.string(),
  /** Version being installed. */
  version: z.string(),
  notes: z.string().nullable(),
  /** The document open at that moment, reopened after the restart. */
  doc: z.string().nullable(),
});
export type PendingUpdate = z.infer<typeof pendingSchema>;

export interface UpdateStorage {
  /** The version the user was last told about by a toast. */
  announced(): Promise<string | null>;
  setAnnounced(version: string): Promise<void>;
  setPending(pending: PendingUpdate): Promise<void>;
  clearPending(): Promise<void>;
  /** Read the pending update once: it is removed as it is read. */
  takePending(): Promise<PendingUpdate | null>;
}

let storePromise: Promise<Store> | null = null;
const store = () => (storePromise ??= load("update.json", { defaults: {}, autoSave: false }));

export const appUpdateStorage: UpdateStorage = {
  async announced() {
    const value = await (await store()).get("announced");
    return typeof value === "string" ? value : null;
  },
  async setAnnounced(version) {
    const s = await store();
    await s.set("announced", version);
    await s.save();
  },
  async setPending(pending) {
    const s = await store();
    await s.set("pending", pending);
    await s.save();
  },
  async clearPending() {
    const s = await store();
    await s.delete("pending");
    await s.save();
  },
  async takePending() {
    const s = await store();
    const raw = await s.get("pending");
    if (raw === undefined || raw === null) return null;
    await s.delete("pending");
    await s.save();
    const parsed = pendingSchema.safeParse(raw);
    return parsed.success ? parsed.data : null;
  },
};
