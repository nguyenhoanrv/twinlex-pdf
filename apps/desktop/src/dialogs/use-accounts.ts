// The model accounts as the Settings and Welcome screens show them: the list, one sign-in at a time, sign-out. Shared by the "Tài khoản" block and the
// model form, so signing in from either place shows in both.
import { useCallback, useEffect, useRef, useState } from "react";
import type { AccountServices, AccountState } from "../translate/accounts";
import { PLANS } from "../translate/plans";
import { type AccountSignIn, type SignInAccount, useAccountSignIn } from "./account-sign-in";
import { errorMessage, type Load } from "./use-model-catalog";

export interface Accounts {
  list: Load<AccountState[]>;
  signIn: AccountSignIn;
  /** Account being signed out. */
  signingOut: string | null;
  /** What came of the last sign-out. */
  note: { text: string; error: boolean; link?: { text: string; url: string } } | null;
  retry(): void;
  startSignIn(account: SignInAccount): void;
  signOut(account: AccountState): Promise<void>;
}

/** `active`: the screen is shown; hiding it cancels a running sign-in. `onChanged` is called once a sign-in or sign-out shows in `list`. */
export function useAccounts(services: AccountServices, active: boolean, onChanged?: () => void): Accounts {
  const [list, setList] = useState<Load<AccountState[]>>({ status: "loading" });
  const [signingOut, setSigningOut] = useState<string | null>(null);
  const [note, setNote] = useState<Accounts["note"]>(null);
  /** Only the newest reading counts: an older one may still show the account as it was. */
  const reading = useRef(0);
  const changed = useRef(onChanged);
  changed.current = onChanged;

  const load = useCallback(
    (tell: boolean) => {
      const mine = ++reading.current;
      services.list().then(
        (value) => {
          if (reading.current !== mine) return;
          setList({ status: "ready", value });
          if (tell) changed.current?.();
        },
        (error: unknown) => reading.current === mine && setList({ status: "failed", error: errorMessage(error) }),
      );
    },
    [services],
  );
  const signIn = useAccountSignIn(
    services,
    useCallback(() => load(true), [load]),
  );
  const close = useRef(signIn.close);
  close.current = signIn.close;

  useEffect(() => {
    if (!active) return;
    setNote(null);
    load(false);
    return () => {
      reading.current++;
      close.current();
    };
  }, [active, load]);

  return {
    list,
    signIn,
    signingOut,
    note,
    retry: () => {
      setList({ status: "loading" });
      load(false);
    },
    startSignIn: (account) => {
      setNote(null);
      void signIn.start(account);
    },
    signOut: async (account) => {
      setSigningOut(account.id);
      setNote(null);
      try {
        await services.signOut(account.id);
        const done = `Đã đăng xuất ${account.label} trên máy này. Muốn gỡ hẳn quyền truy cập, hãy gỡ Twinlex trong`;
        const chatgpt = account.id === "chatgpt" ? PLANS.chatgpt.usageUrl : undefined;
        setNote(
          chatgpt
            ? { text: `${done} phần cài đặt của ChatGPT.`, error: false, link: { text: "Mở cài đặt ChatGPT", url: chatgpt } }
            : { text: `${done} phần cài đặt tài khoản của nhà cung cấp.`, error: false },
        );
      } catch (error) {
        setNote({ text: `Không đăng xuất được ${account.label}: ${errorMessage(error)}`, error: true });
      }
      setSigningOut(null);
      load(true);
    },
  };
}
