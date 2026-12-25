// Settings block "Tài khoản": the accounts the gateway can sign in to, with sign-in and sign-out. Both take effect at once, without "Lưu cài đặt".
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { Spinner } from "@/components/ui/spinner";
import logoBlack from "../assets/chatgpt-logo-black.svg";
import logoWhite from "../assets/chatgpt-logo-white.svg";
import claudeLogo from "../assets/claude-logo.svg";
import type { AccountState } from "../translate/accounts";
import { ExternalLink } from "./external-link";
import type { Accounts } from "./use-accounts";

const BRANDED = "bg-black text-white hover:bg-black/85 dark:bg-white dark:text-black dark:hover:bg-white/85";

function SignInButton({ account, disabled, onClick }: { account: AccountState; disabled: boolean; onClick(): void }) {
  // The label, the colours and the logo files are OpenAI's approved formats (developers.openai.com/siwc/website): black, and white on a dark screen
  if (account.id === "chatgpt")
    return (
      <Button type="button" size="sm" className={BRANDED} disabled={disabled} onClick={onClick}>
        <img src={logoWhite} alt="" className="size-4 dark:hidden" />
        <img src={logoBlack} alt="" className="hidden size-4 dark:block" />
        Continue with ChatGPT
      </Button>
    );
  // Looks like ChatGPT's, so the two plans most people have stand side by side as equals
  if (account.id === "claude")
    return (
      <Button type="button" size="sm" className={BRANDED} disabled={disabled} onClick={onClick}>
        <img src={claudeLogo} alt="" className="size-4" />
        Continue with Claude
      </Button>
    );
  return (
    <Button type="button" variant="outline" size="sm" disabled={disabled} onClick={onClick}>
      {account.expired ? "Đăng nhập lại" : "Đăng nhập"}
    </Button>
  );
}

/** What came of the last sign-out, with the way to take back the access itself. */
export function AccountNote({ note }: { note: Accounts["note"] }) {
  if (!note) return null;
  return (
    <span className={note.error ? "text-sm text-destructive" : "text-xs text-muted-foreground"} role={note.error ? "alert" : "status"}>
      {note.text}
      {note.link && (
        <>
          {" "}
          <ExternalLink url={note.link.url}>{note.link.text}</ExternalLink>
        </>
      )}
    </span>
  );
}

function AccountsError({ error, onRetry }: { error: string; onRetry(): void }) {
  return (
    <div className="flex flex-wrap items-center gap-2 rounded-lg border px-3 py-2.5">
      <span className="min-w-0 flex-1 basis-48 text-sm text-destructive" role="alert">
        {`Không tải được danh sách tài khoản: ${error}`}
      </span>
      <Button type="button" variant="outline" size="sm" onClick={onRetry}>
        Thử lại
      </Button>
    </div>
  );
}

interface Props {
  accounts: Accounts;
  /** Only this account (the model form, whose screen shows `AccountNote` once itself); default: all of them. */
  only?: string;
}

/** The caller shows `AccountSignInDialog` for `accounts.signIn`. */
export function AccountList({ accounts, only }: Props) {
  const { list, note, signingOut } = accounts;
  if (list.status === "failed") return <AccountsError error={list.error} onRetry={accounts.retry} />;
  if (list.status !== "ready")
    return (
      <div role="status" aria-label="Đang tải danh sách tài khoản">
        <Skeleton className="h-10 w-full" />
      </div>
    );
  return (
    <>
      <ul className="divide-y rounded-lg border">
        {list.value
          .filter((account) => !only || account.id === only)
          .map((account) => (
            <li key={account.id} className="flex flex-wrap items-center gap-x-3 gap-y-2 px-3 py-2.5" aria-label={account.label}>
              <span className="grid min-w-0 flex-1 basis-40">
                <b className="font-medium">{account.label}</b>
                {account.billing === "api" && (
                  <span className="text-xs text-muted-foreground">
                    Đăng nhập tạo một key lâu dài, trả tiền theo mức dùng, không phải gói.
                  </span>
                )}
              </span>
              {account.signed_in && <Badge variant="secondary">Đã đăng nhập</Badge>}
              {account.expired && <Badge variant="destructive">Đã hết phiên</Badge>}
              {account.signed_in ? (
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={signingOut !== null}
                  onClick={() => void accounts.signOut(account)}
                >
                  {signingOut === account.id && <Spinner />}
                  Đăng xuất
                </Button>
              ) : (
                <SignInButton account={account} disabled={signingOut !== null} onClick={() => accounts.startSignIn(account)} />
              )}
            </li>
          ))}
      </ul>
      {!only && <AccountNote note={note} />}
    </>
  );
}
