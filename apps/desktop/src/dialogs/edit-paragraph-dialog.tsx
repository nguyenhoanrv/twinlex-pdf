import { zodResolver } from "@hookform/resolvers/zod";
import { CircleAlert, RotateCcw, TriangleAlert } from "lucide-react";
import { useMemo, useRef } from "react";
import { Controller, useForm, useWatch } from "react-hook-form";
import { z } from "zod";
import { DialogBody, DialogBottom, DialogFrame, DialogTop } from "@/components/shared/dialog-parts";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Field, FieldDescription, FieldError, FieldLabel } from "@/components/ui/field";
import {
  editProblem,
  numberDiff,
  type OverrideEntry,
  REASON_EMPTY,
  REASON_NUMBERS,
  REASON_TOKENS,
  tokenDiff,
  tokensOf,
} from "../state/edits";
import type { ParagraphRecord, UserTerm } from "../translate/sidecar";
import { TokenEditor, type TokenEditorHandle, tokenLabel } from "./token-editor";

interface Props {
  paragraph: ParagraphRecord;
  /** "Trang 3 · đoạn 2" (`paragraphLabel`). */
  label: string;
  /** The paragraph's current edit (overrides.json), null if the paragraph uses the machine translation. */
  current: OverrideEntry | null;
  /** Why the core rejected this edit on the most recent run. */
  rejected: string | null;
  /** Why editing is currently locked (the core is running on this document), or null. */
  locked: string | null;
  /** Number of other paragraphs with the same source text (`sameSourceCount`): edits are keyed by source text, so they change too. */
  sameSource?: number;
  /** Glossary terms found in this paragraph. */
  terms?: readonly UserTerm[];
  /** Save; returns the reason if it could not be saved. */
  onSave(translation: string): string | null;
  /** Saved via "Lưu chỗ sửa" (no immediate rebuild). */
  onSaved?(): void;
  onRestore(): void;
  onClose(): void;
  /** When present, shows the "Lưu và dựng lại" button: after saving, this is called to rebuild the PDF right away. */
  onRebuild?: () => void;
}

const list = (xs: string[]) => xs.join(", ");

/** Reader-facing explanation of the guard's reason, with the placeholders/tags and digits that are missing or extra. */
export function explainProblem(
  problem: string,
  tokens: { missing: string[]; extra: string[] },
  numbers: { missing: string[]; extra: string[] } = { missing: [], extra: [] },
): string {
  if (problem === REASON_EMPTY) return "Bản dịch đang trống. Gõ nội dung hoặc bấm Hủy để giữ bản cũ.";
  if (problem === REASON_TOKENS) {
    const parts: string[] = [];
    if (tokens.missing.length) parts.push(`đang thiếu ${list(tokens.missing)}`);
    if (tokens.extra.length) parts.push(`có thêm ${list(tokens.extra)} không có trong chữ gốc`);
    return `Placeholder và thẻ phải giữ đúng như chữ gốc: ${parts.join("; ") || "đã bị đổi"}. BabelDOC dùng chúng để dựng lại công thức và kiểu chữ, nên chưa lưu được.`;
  }
  if (problem === REASON_NUMBERS) {
    const parts: string[] = [];
    if (numbers.missing.length)
      parts.push(`Thiếu ${numbers.missing.length > 1 ? "các số" : "số"} ${list(numbers.missing)} có trong bản gốc`);
    if (numbers.extra.length)
      parts.push(
        `${parts.length ? "có" : "Có"} thêm ${numbers.extra.length > 1 ? "các số" : "số"} ${list(numbers.extra)} không có trong bản gốc`,
      );
    return `${parts.join("; ") || "Các chữ số khác bản gốc"}. Giữ nguyên các con số để lõi nhận chỗ sửa (đổi dấu thập phân hay dấu hàng nghìn, như 3.5 thành 3,5, thì được).`;
  }
  return problem;
}

const textSchema = z.object({ text: z.string() });

/**
 * Edit translation dialog: read-only source text on the left, edit box for the raw translated text on the right (placeholders and tags are chips, a row of buttons re-inserts deleted tags).
 * Checks while typing with exactly the core's guard; Save edit, Save and rebuild, Revert to machine translation, Cancel.
 */
export function EditParagraphDialog({
  paragraph,
  label,
  current,
  rejected,
  locked,
  sameSource = 0,
  terms = [],
  onSave,
  onSaved,
  onRestore,
  onClose,
  onRebuild,
}: Props) {
  // CodeMirror normalizes line breaks to \n; compare "unchanged" on the same normalized form.
  const initial = (current?.translation ?? paragraph.dst_raw).replace(/\r\n?/g, "\n");
  const { control, handleSubmit, setError, clearErrors, formState } = useForm({
    resolver: zodResolver(textSchema),
    defaultValues: { text: initial },
  });
  const text = useWatch({ control, name: "text" });
  const editor = useRef<TokenEditorHandle>(null);
  const problem = editProblem(paragraph.src_raw, text);
  const tokens = useMemo(() => tokenDiff(paragraph.src_raw, text), [paragraph.src_raw, text]);
  const numbers = useMemo(() => numberDiff(paragraph.src_raw, text), [paragraph.src_raw, text]);
  const required = useMemo(() => [...new Set(tokensOf(paragraph.src_raw))], [paragraph.src_raw]);
  const unchanged = text === initial;
  const canSave = !locked && !problem && !unchanged;
  const saveError = formState.errors.root?.message ?? null;
  const why = unchanged ? "Chưa có thay đổi" : undefined;

  // Insert at the edit box's cursor; the box reports changes through `onChange`, so the form value updates by itself.
  const insert = (token: string) => {
    clearErrors("root");
    editor.current?.insert(token);
  };

  // `rebuild`: rebuild the PDF right after saving. A reason from the store is shown as the `root` error, and the dialog stays open.
  const save = (rebuild: boolean) =>
    handleSubmit((v) => {
      if (!canSave) return;
      const error = onSave(v.text);
      if (error) {
        setError("root", { message: error });
        return;
      }
      onClose();
      if (rebuild) onRebuild?.();
      else onSaved?.();
    });

  return (
    <Dialog open onOpenChange={(next) => !next && onClose()}>
      <DialogFrame
        className="sm:max-w-4xl"
        onKeyDown={(e) => {
          if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
            e.preventDefault();
            void save(!!onRebuild)();
          }
        }}
      >
        <DialogTop
          title={
            <span className="flex items-center gap-2">
              Sửa bản dịch
              {current && <Badge variant="secondary">Đã sửa tay</Badge>}
            </span>
          }
          description={label}
        />

        <form className="contents" onSubmit={save(!!onRebuild)}>
          <DialogBody>
            <div className="grid gap-4 *:min-w-0 md:grid-cols-2">
              <section className="flex min-w-0 flex-col gap-2">
                <h3 className="text-sm font-medium">Bản gốc</h3>
                <p
                  className="max-h-72 overflow-auto rounded-md bg-muted/50 p-3 font-serif text-[15px] leading-relaxed whitespace-pre-wrap"
                  role="group"
                  aria-label="Chữ gốc (chỉ đọc)"
                >
                  {paragraph.src_text || "(không có chữ gốc)"}
                </p>
                {terms.length > 0 && (
                  <ul className="flex flex-wrap gap-2" aria-label="Thuật ngữ trong đoạn">
                    {terms.map((t) => (
                      <li key={t.source} className="flex items-baseline gap-1.5 rounded-md border px-2 py-1">
                        <b className="text-sm font-medium">{t.target}</b>
                        <span className="text-xs text-muted-foreground">{t.source}</span>
                      </li>
                    ))}
                  </ul>
                )}
              </section>
              <Controller
                name="text"
                control={control}
                render={({ field }) => (
                  <Field data-invalid={!!problem} className="min-w-0">
                    <FieldLabel id="edit-dst-label" onClick={() => editor.current?.focus()}>
                      Bản dịch
                    </FieldLabel>
                    {required.length > 0 && (
                      <div className="flex flex-wrap items-center gap-1" role="group" aria-label="Placeholder và thẻ phải giữ">
                        <span className="text-xs text-muted-foreground">Giữ nguyên:</span>
                        {required.map((t) =>
                          tokens.missing.includes(t) ? (
                            <Button
                              key={t}
                              type="button"
                              variant="destructive"
                              size="xs"
                              onClick={() => insert(t)}
                              disabled={!!locked}
                              aria-label={`${t} +`}
                              title={`Đã bị xóa. Bấm để chèn lại ${t} vào chỗ con trỏ.`}
                            >
                              {tokenLabel(t)} +
                            </Button>
                          ) : (
                            <code key={t} className="rounded bg-muted px-1 font-mono text-xs" title={`${t} (còn đủ)`}>
                              {tokenLabel(t)}
                            </code>
                          ),
                        )}
                      </div>
                    )}
                    <TokenEditor
                      ref={editor}
                      value={field.value}
                      labelledBy="edit-dst-label"
                      invalid={!!problem}
                      known={required}
                      autoFocus
                      onChange={(next) => {
                        field.onChange(next);
                        clearErrors("root");
                      }}
                    />
                    <FieldDescription>
                      Giữ nguyên các con số và ký hiệu như bản gốc, nếu không lõi dịch sẽ từ chối chỗ sửa. Lưu xong, chữ mới hiện ngay trên
                      trang.
                    </FieldDescription>
                    {problem && <FieldError>{explainProblem(problem, tokens, numbers)}</FieldError>}
                    {saveError && !problem && <FieldError>{saveError}</FieldError>}
                  </Field>
                )}
              />
            </div>

            <div className="flex flex-col gap-2 empty:hidden">
              {rejected && (
                <p className="flex items-start gap-2 rounded-md bg-destructive/10 p-2 text-sm text-destructive" role="alert">
                  <CircleAlert className="mt-0.5 size-4 shrink-0" aria-hidden />
                  Lần sửa trước bị từ chối: {rejected}. Trang đang hiện bản máy dịch; sửa lại cho đúng rồi lưu.
                </p>
              )}
              {sameSource > 0 && (
                <p className="flex items-start gap-2 rounded-md bg-warning/10 p-2 text-sm" role="note">
                  <TriangleAlert className="mt-0.5 size-4 shrink-0 text-warning" aria-hidden />
                  Có {sameSource} đoạn khác có chữ gốc giống hệt. Chúng cũng đổi theo.
                </p>
              )}
              {locked && (
                <p className="text-sm text-destructive" role="status">
                  {locked}
                </p>
              )}
            </div>
          </DialogBody>

          <DialogBottom>
            {current && (
              <Button
                type="button"
                variant="ghost"
                className="mr-auto"
                onClick={() => {
                  onRestore();
                  onClose();
                }}
                disabled={!!locked}
                title="Bỏ bản sửa tay, dùng lại bản dịch của máy ở lần dựng lại sau"
              >
                <RotateCcw />
                Về bản máy dịch
              </Button>
            )}
            <Button type="button" variant="outline" onClick={onClose}>
              Hủy
            </Button>
            <Button
              type="button"
              variant={onRebuild ? "outline" : "default"}
              onClick={() => void save(false)()}
              disabled={!canSave}
              title={why ?? "Lưu, để sửa thêm đoạn khác rồi dựng lại một lần"}
            >
              Lưu chỗ sửa
            </Button>
            {onRebuild && (
              <Button
                type="button"
                onClick={() => void save(true)()}
                disabled={!canSave}
                title={why ?? "Chữ mới hiện ngay trên trang, file PDF được dựng lại ngầm (Cmd+Enter)"}
              >
                Lưu và dựng lại
              </Button>
            )}
          </DialogBottom>
        </form>
      </DialogFrame>
    </Dialog>
  );
}
