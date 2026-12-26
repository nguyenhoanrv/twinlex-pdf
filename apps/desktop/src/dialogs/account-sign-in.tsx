// The sign-in dialog of every account (Claude, ChatGPT...). It shows whatever steps the gateway reports (a page in the browser, a code to enter,
// a box for the address of the last page), so a new account needs no new screen.
import { ChevronDown } from "lucide-react";
import { type FormEvent, useCallback, useEffect, useRef, useState } from "react";
import { DialogBody, DialogBottom, DialogFrame, DialogTop } from "@/components/shared/dialog-parts";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import { Dialog } from "@/components/ui/dialog";
import { Field, FieldDescription, FieldError, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Spinner } from "@/components/ui/spinner";
import {
  type AccountServices,
  type AccountState,
  type SignInEvent,
  type SignInFailure,
  type SignInFailureCode,
  signInFailure,
} from "../translate/accounts";

export type SignInAccount = Pick<AccountState, "id" | "label">;

/** A sign-in as shown in the dialog. */
export interface SignInView {
  account: SignInAccount;
  /** Page the browser was asked to open. */
  url: string | null;
  device: { code: string; url: string; minutes: number | null } | null;
  pasteAllowed: boolean;
  progress: string | null;
  /** The browser could not be opened: the address has to be copied. */
  openFailed: boolean;
  /** The sign-in is over without success. */
  failure: SignInFailure | null;
}

export interface AccountSignIn {
  view: SignInView | null;
  start(account: SignInAccount): Promise<void>;
  /** Closes the dialog; a running sign-in is cancelled. */
  close(): void;
  open(url: string): Promise<void>;
  paste(address: string): Promise<void>;
  copy(text: string): Promise<void>;
}

const started = (account: SignInAccount): SignInView => ({
  account,
  url: null,
  device: null,
  pasteAllowed: false,
  progress: null,
  openFailed: false,
  failure: null,
});

function withEvent(view: SignInView, event: SignInEvent): SignInView {
  switch (event.event) {
    case "auth_url":
      return { ...view, url: event.url };
    case "device_code": {
      const minutes = event.expires_in ? Math.max(1, Math.floor(event.expires_in / 60)) : null;
      return { ...view, device: { code: event.user_code, url: event.url, minutes } };
    }
    case "paste_allowed":
      return { ...view, pasteAllowed: true };
    case "progress":
      return { ...view, progress: event.message };
  }
}

/** Runs one sign-in at a time. `onSettled` is called whenever the accounts may have changed. */
export function useAccountSignIn(services: AccountServices, onSettled: () => void): AccountSignIn {
  const [view, setView] = useState<SignInView | null>(null);
  /** Number of the sign-in shown now; steps and results of an earlier one are ignored. */
  const run = useRef(0);
  const running = useRef(false);
  /** The last cancellation: the next sign-in waits for it, otherwise it could be the one that gets cancelled. */
  const cancelling = useRef<Promise<void>>(Promise.resolve());
  const latest = useRef({ services, onSettled });
  latest.current = { services, onSettled };

  const stop = useCallback(() => {
    run.current++;
    if (!running.current) return;
    running.current = false;
    // It may have succeeded just before: the accounts are read again either way. A failed call has nothing left to cancel.
    cancelling.current = latest.current.services.cancel().then(
      () => latest.current.onSettled(),
      () => latest.current.onSettled(),
    );
  }, []);
  useEffect(() => stop, [stop]);

  const open = useCallback(async (url: string) => {
    const mine = run.current;
    const opened = await latest.current.services.openUrl(url).then(
      () => true,
      () => false,
    );
    if (run.current === mine) setView((v) => v && { ...v, openFailed: !opened });
  }, []);

  const start = async (account: SignInAccount) => {
    stop();
    const mine = run.current;
    setView(started(account));
    await cancelling.current;
    if (run.current !== mine) return;
    running.current = true;
    try {
      await services.signIn(account.id, (event) => {
        if (run.current !== mine) return;
        setView((v) => v && withEvent(v, event));
        if (event.event === "auth_url") void open(event.url);
      });
      if (run.current !== mine) return;
      running.current = false;
      setView(null);
      latest.current.onSettled();
    } catch (error) {
      if (run.current !== mine) return;
      running.current = false;
      const failure = signInFailure(error);
      setView((v) => (failure.code === "cancelled" ? null : v && { ...v, failure }));
    }
  };

  return {
    view,
    start,
    close: () => {
      stop();
      setView(null);
    },
    open,
    paste: (address) => services.paste(address),
    copy: (text) => services.copyText(text),
  };
}

const FAILURE_TITLES: Record<SignInFailureCode, string> = {
  port_busy: "Cổng đăng nhập đang bận",
  timeout: "Hết giờ đăng nhập",
  closed: "Không mở đăng nhập này",
  unknown_account: "Không có tài khoản này",
  cancelled: "Đã hủy đăng nhập",
  failed: "Đăng nhập không thành công",
};

const sentence = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

export function AccountSignInDialog({ signIn }: { signIn: AccountSignIn }) {
  const { view } = signIn;
  return (
    <Dialog open={view !== null} onOpenChange={(next) => !next && signIn.close()}>
      {view && (
        <DialogFrame className="sm:max-w-md">
          <DialogTop
            title={`Đăng nhập ${view.account.label}`}
            description={
              view.failure
                ? "Tài khoản chưa được đăng nhập."
                : view.device
                  ? "Mở trang của nhà cung cấp và nhập mã này. Ứng dụng tự nhận biết khi bạn đồng ý xong."
                  : view.url
                    ? "Trang đăng nhập mở trong trình duyệt. Đồng ý ở đó rồi quay lại đây; ứng dụng tự nhận biết khi xong."
                    : "Đang chuẩn bị trang đăng nhập…"
            }
          />
          <DialogBody>
            {view.failure ? (
              <Alert variant="destructive">
                <AlertTitle>{FAILURE_TITLES[view.failure.code] ?? FAILURE_TITLES.failed}</AlertTitle>
                <AlertDescription>{sentence(view.failure.message)}</AlertDescription>
              </Alert>
            ) : (
              <Steps view={view} signIn={signIn} />
            )}
          </DialogBody>
          <DialogBottom>
            <Button type="button" variant="outline" onClick={signIn.close}>
              {view.failure ? "Đóng" : "Hủy"}
            </Button>
            {view.failure && (
              <Button type="button" onClick={() => void signIn.start(view.account)}>
                Thử lại
              </Button>
            )}
          </DialogBottom>
        </DialogFrame>
      )}
    </Dialog>
  );
}

function Steps({ view, signIn }: { view: SignInView; signIn: AccountSignIn }) {
  const { url, device } = view;
  return (
    <div className="grid gap-4">
      {device && (
        <div className="grid gap-2">
          <output
            aria-label="Mã đăng nhập"
            className="rounded-lg border bg-muted py-3 text-center font-mono text-2xl tracking-widest select-all"
          >
            {device.code}
          </output>
          {device.minutes !== null && <span className="text-xs text-muted-foreground">{`Mã có hạn trong ${device.minutes} phút.`}</span>}
          <div className="flex flex-wrap gap-2">
            <Button type="button" size="sm" onClick={() => void signIn.open(device.url)}>
              Mở trang nhập mã
            </Button>
            <CopyButton label="Sao chép mã" text={device.code} copy={signIn.copy} />
            <CopyButton label="Sao chép địa chỉ" text={device.url} copy={signIn.copy} />
          </div>
        </div>
      )}
      {url && (
        <div className="flex flex-wrap gap-2">
          <Button type="button" variant="outline" size="sm" onClick={() => void signIn.open(url)}>
            Mở lại trình duyệt
          </Button>
          <CopyButton label="Sao chép địa chỉ" text={url} copy={signIn.copy} />
        </div>
      )}
      {view.openFailed && (
        <span className="text-sm text-destructive" role="alert">
          Không mở được trình duyệt: hãy sao chép địa chỉ rồi tự mở trong trình duyệt.
        </span>
      )}
      <span className="flex items-center gap-2 text-xs text-muted-foreground" role="status">
        <Spinner className="size-3.5" />
        {view.progress ?? (url || device ? "Đang chờ bạn đồng ý trong trình duyệt…" : "Đang bắt đầu…")}
      </span>
      {view.pasteAllowed && <PasteAddress paste={signIn.paste} />}
    </div>
  );
}

function CopyButton({ label, text, copy }: { label: string; text: string; copy(text: string): Promise<void> }) {
  const [result, setResult] = useState<"copied" | "failed" | null>(null);
  return (
    <Button
      type="button"
      variant="outline"
      size="sm"
      onClick={() =>
        copy(text).then(
          () => setResult("copied"),
          () => setResult("failed"),
        )
      }
    >
      {result === "copied" ? "Đã sao chép" : result === "failed" ? "Không sao chép được" : label}
    </Button>
  );
}

/** The way out when the browser ends on a page that cannot reach the app. */
function PasteAddress({ paste }: { paste(address: string): Promise<void> }) {
  const [address, setAddress] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [sent, setSent] = useState(false);
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setError(null);
    setSent(true);
    try {
      await paste(address);
      setAddress("");
    } catch (reason) {
      setSent(false);
      setError(signInFailure(reason).message);
    }
  };
  return (
    <Collapsible>
      <CollapsibleTrigger render={<Button type="button" variant="ghost" size="xs" />}>
        <ChevronDown />
        Trình duyệt không quay lại được?
      </CollapsibleTrigger>
      <CollapsibleContent>
        <form className="mt-2" onSubmit={(e) => void submit(e)}>
          <Field data-invalid={!!error || undefined}>
            <FieldLabel htmlFor="sign-in-address">Địa chỉ của trang cuối cùng</FieldLabel>
            <div className="flex gap-2">
              <Input
                id="sign-in-address"
                spellCheck={false}
                autoCorrect="off"
                autoCapitalize="off"
                autoComplete="off"
                value={address}
                disabled={sent}
                aria-invalid={!!error || undefined}
                onChange={(e) => setAddress(e.target.value)}
              />
              <Button type="submit" variant="outline" disabled={sent || !address.trim()}>
                Gửi
              </Button>
            </div>
            {error ? (
              <FieldError>{error}</FieldError>
            ) : (
              <FieldDescription>
                {sent
                  ? "Đã gửi, đang hoàn tất đăng nhập…"
                  : "Sau khi đồng ý, sao chép cả dòng địa chỉ (hoặc mã) mà trình duyệt đang hiện rồi dán vào đây."}
              </FieldDescription>
            )}
          </Field>
        </form>
      </CollapsibleContent>
    </Collapsible>
  );
}
