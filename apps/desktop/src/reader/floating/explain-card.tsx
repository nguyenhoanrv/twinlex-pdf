import { Check, Copy, MessageSquarePlus, NotebookPen, Sparkles, Square } from "lucide-react";
import { useEffect, useReducer, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { Spinner } from "@/components/ui/spinner";
import { answerReducer, initialAnswer, isActive, pump } from "../../state/answer";
import { MAX_SELECTION } from "../../state/chat";
import { formatUsd } from "../../state/run-cost";
import { type AskHandle, type AskRequest, ask as realAsk, type Side } from "../../translate/assist";
import { planOf, planText } from "../../translate/plans";
import type { ParagraphRecord } from "../../translate/sidecar";
import { SafeMarkdown } from "../safe-markdown";
import type { AnchorRect } from "./anchor";
import { FloatingCard } from "./floating";

export type AskFn = (request: AskRequest) => AskHandle;

/** What is being explained: the text, its side and containing paragraph (if there is a paragraph map), and the on-screen anchor. */
export interface ExplainTarget {
  text: string;
  side: Side | null;
  paragraph: ParagraphRecord | null;
  anchor: AnchorRect;
}

interface Props {
  target: ExplainTarget;
  outDir: string;
  model: string;
  /** The assistant process died for good (Rust reports `failed`): a pending answer turns into an error. */
  assistDown: string | null;
  onClose(): void;
  /** Saves the explanation as a note; returns false if it could not be saved. */
  onSaveNote(explanation: string): Promise<boolean>;
  onFollowUp(explanation: string): void;
  ask?: AskFn;
}

/** An excerpt longer than this many characters is truncated with "Xem thêm" (show more). */
const LONG_QUOTE = 160;

/** The selection when expanded: only the part sent to the assistant (the core truncates at the same length). */
export const clipQuote = (text: string): string => (text.length > MAX_SELECTION ? `${text.slice(0, MAX_SELECTION)} […]` : text);

/** Displayed model name: with an empty model the core uses the model from the config file. */
const modelLabel = (model: string): string => model.trim() || "model trong file cấu hình";

/** The Explain card: the body below in a floating card of its own (from the selection bar). */
export function ExplainCard(props: Props) {
  const [finished, setFinished] = useState(false);
  return (
    <FloatingCard
      anchor={props.target.anchor}
      label="Giải thích"
      title={
        <>
          <Sparkles className="size-4" />
          Giải thích
        </>
      }
      layoutKey={finished}
      onClose={props.onClose}
      estimatedHeight={360}
    >
      <ExplainBody {...props} onFinished={() => setFinished(true)} />
    </FloatingCard>
  );
}

/**
 * Explains the selection in context, with the answer streaming in. Give it a new `key` on every open: unmounting the
 * old card cancels the old request (only one card at a time). Closes with ✕ or Esc; clicking outside does not close it, so a
 * streaming answer is not lost.
 */
export function ExplainBody({
  target,
  outDir,
  model,
  assistDown,
  onSaveNote,
  onFollowUp,
  onFinished,
  ask = realAsk,
}: Omit<Props, "onClose"> & { onFinished?(): void }) {
  const [answer, dispatch] = useReducer(answerReducer, initialAnswer);
  const [expanded, setExpanded] = useState(false);
  const [saved, setSaved] = useState<"idle" | "saving" | "saved" | "failed">("idle");
  const [copied, setCopied] = useState(false);
  const handle = useRef<AskHandle | null>(null);
  const saveButton = useRef<HTMLButtonElement | null>(null);

  // biome-ignore lint/correctness/useExhaustiveDependencies: one card = one request; a new card has a new key
  useEffect(() => {
    // The model is always set once configured in the app; an empty one leaves the choice to the core, which reports a clear error.
    const h = ask({
      mode: "explain",
      scope: "passage",
      model: model.trim(),
      outDir,
      selection: target.text.slice(0, MAX_SELECTION),
      ...(target.paragraph ? { paragraphId: target.paragraph.id } : {}),
      ...(target.side ? { side: target.side } : {}),
    });
    handle.current = h;
    let alive = true;
    void pump(h, dispatch, () => alive);
    return () => {
      alive = false;
      h.cancel();
      handle.current = null;
    };
  }, []);

  useEffect(() => {
    if (assistDown && isActive(answer.status)) {
      handle.current?.cancel();
      dispatch({ type: "fail", message: assistDown });
    }
  }, [assistDown, answer.status]);

  const finished = answer.status === "done" || (answer.status === "stopped" && answer.text.trim() !== "");

  // Answer finished: move focus to the save button without scrolling (a plain focus scrolls the card and hides the start of the answer);
  // the position is recomputed for the card's new size via `layoutKey`.
  // biome-ignore lint/correctness/useExhaustiveDependencies: only the moment the answer finishes matters, not a new callback
  useEffect(() => {
    if (!finished) return;
    onFinished?.();
    saveButton.current?.focus({ preventScroll: true });
  }, [finished]);

  const stop = () => {
    handle.current?.cancel();
    dispatch({ type: "stop" });
  };

  const save = () => {
    setSaved("saving");
    void onSaveNote(answer.text).then(
      (ok) => setSaved(ok ? "saved" : "failed"),
      () => setSaved("failed"),
    );
  };

  const copy = () =>
    void navigator.clipboard.writeText(answer.text).then(
      () => setCopied(true),
      () => setCopied(false),
    );

  const long = target.text.length > LONG_QUOTE;
  const usage = answer.usage;
  const meta = isActive(answer.status)
    ? `Đang hỏi ${modelLabel(model)}…`
    : answer.status === "done"
      ? `${modelLabel(model)} · ${usage?.cost_usd != null ? formatUsd(usage.cost_usd) : planOf(model) ? `dùng ${planText(model)}` : "chưa rõ giá"}`
      : modelLabel(model);

  return (
    <div className="flex flex-col gap-2.5" data-status={answer.status}>
      <div className="rounded-md bg-muted/60 px-2 py-1.5 text-xs text-muted-foreground">
        <p className={expanded ? "whitespace-pre-wrap" : "line-clamp-2"}>
          “{expanded ? clipQuote(target.text) : target.text.slice(0, 400)}”
        </p>
        {long && (
          <Button variant="link" size="xs" className="h-auto px-0" onClick={() => setExpanded(!expanded)} aria-expanded={expanded}>
            {expanded ? "Thu gọn" : "Xem thêm"}
          </Button>
        )}
      </div>
      {/* keeps its full height (flex items shrink by default): a long answer makes the whole card scroll instead of running over the lines below */}
      <div className="shrink-0 text-sm" aria-live="polite">
        {answer.status === "waiting" && !answer.text && <Spinner aria-label="Đang chờ trả lời" />}
        {answer.text && <SafeMarkdown text={answer.text} />}
        {answer.status === "error" && (
          <p className="text-destructive" role="alert">
            {answer.error}
          </p>
        )}
        {answer.status === "stopped" && <p className="text-xs text-muted-foreground">Đã dừng.</p>}
      </div>
      <p className="text-xs text-muted-foreground">{meta}</p>
      <footer className="flex flex-wrap justify-end gap-2">
        {isActive(answer.status) && (
          <Button variant="outline" size="xs" onClick={stop} disabled={answer.status === "stopping"}>
            <Square />
            {answer.status === "stopping" ? "Đang dừng…" : "Stop"}
          </Button>
        )}
        {finished && (
          <>
            <Button variant="outline" size="xs" onClick={copy}>
              {copied ? <Check /> : <Copy />}
              {copied ? "Đã chép" : "Sao chép"}
            </Button>
            <Button
              variant="outline"
              size="xs"
              onClick={() => onFollowUp(answer.text)}
              title="Mở tab Hỏi AI với phần đã chọn và lời giải thích này"
            >
              <MessageSquarePlus />
              Hỏi tiếp
            </Button>
            <Button
              ref={saveButton}
              size="xs"
              onClick={save}
              disabled={saved === "saving" || saved === "saved"}
              title="Highlight phần đã chọn và lưu lời giải thích làm ghi chú"
            >
              <NotebookPen />
              {saved === "saved" ? "Đã lưu" : saved === "failed" ? "Thử lưu lại" : "Lưu thành ghi chú"}
            </Button>
          </>
        )}
      </footer>
    </div>
  );
}
