// The left half of the Welcome screen: a real page, original and translation, compared by dragging a bar across it.
import { cn } from "cn";
import { ArrowLeftRight } from "lucide-react";
import { type CSSProperties, useState } from "react";
import { CoverImage } from "@/components/shared/book-cover";
import sampleDst from "../assets/welcome/sample-page-dst.webp";
import sampleSrc from "../assets/welcome/sample-page-src.webp";
import { type CoverLoader, WIDE_WIDTH } from "../library/doc-cover";
import { DragStrip } from "../shell/window-chrome";

/** The shape of the sample pages until a rendered page reports its own (width divided by height). */
const PAGE_RATIO = 0.773;

export type Page =
  /** The page shipped with the app, already translated. */
  | { kind: "sample" }
  /** Page 1 of the trial: the original, and its translation once there is one. `progress` (percent) while it runs. */
  | { kind: "trial"; pdf: string; mono: string | null; progress: number | null };

export function WelcomePage({ page, loader, windowButtons }: { page: Page; loader: CoverLoader; windowButtons: boolean }) {
  const both = page.kind === "sample" || page.mono !== null;
  // a finished trial sweeps from the original to the translation
  const [x, setX] = useState(page.kind === "sample" ? 50 : 0);
  const [dragged, setDragged] = useState(false);
  const [ratio, setRatio] = useState(PAGE_RATIO);
  const sheet = (side: "src" | "dst") =>
    page.kind === "sample" ? (
      <img src={side === "src" ? sampleSrc : sampleDst} alt="" draggable={false} className="block size-full select-none" />
    ) : (
      <CoverImage
        pdf={side === "src" ? page.pdf : (page.mono as string)}
        width={WIDE_WIDTH}
        title="Bài mẫu"
        loader={loader}
        onCover={(_, cover) => setRatio((cover.status === "ok" && cover.ratio) || PAGE_RATIO)}
        className="size-full rounded-none shadow-none"
      />
    );
  const progress = page.kind === "trial" ? page.progress : null;

  return (
    <section
      aria-label="Trang mẫu"
      className="relative grid min-h-0 min-w-0 place-items-center overflow-hidden bg-hero px-10 pt-11 pb-5 text-hero-foreground max-[760px]:place-items-start max-[760px]:justify-center max-[760px]:px-6 max-[760px]:pt-10 max-[760px]:pb-0"
    >
      {windowButtons && <DragStrip className="absolute inset-x-0 top-0 h-11" />}
      <div
        className={cn(
          "grid gap-2 max-[760px]:!w-[min(100%,440px)]",
          both && !dragged && "animate-welcome-sweep motion-reduce:animate-none",
        )}
        style={{ "--x": `${x}%`, width: `min(100%, calc((100dvh - 158px) * ${ratio}), 720px)` } as CSSProperties}
      >
        <div className="flex min-h-8 items-center justify-between font-[550] text-hero-muted">
          {both ? (
            (
              [
                ["Bản gốc", 100],
                ["Bản dịch", 0],
              ] as const
            ).map(([label, to]) => <Side key={label} label={label} onClick={() => setX(to)} />)
          ) : (
            <span>Bản gốc</span>
          )}
        </div>
        <div className="relative bg-white shadow-sheet" style={{ aspectRatio: ratio }}>
          <div className="absolute inset-0">{sheet("src")}</div>
          {both && (
            <>
              <div className="absolute inset-0 [clip-path:inset(0_0_0_var(--x))]">{sheet("dst")}</div>
              <input
                type="range"
                min={0}
                max={100}
                value={x}
                onChange={(e) => {
                  setDragged(true);
                  setX(Number(e.target.value));
                }}
                aria-label="Kéo để so bản gốc với bản dịch"
                className="peer absolute inset-0 m-0 size-full cursor-ew-resize touch-pan-y appearance-none opacity-0 [&::-webkit-slider-thumb]:h-full [&::-webkit-slider-thumb]:w-0.5 [&::-webkit-slider-thumb]:appearance-none"
              />
              <i
                aria-hidden
                className="pointer-events-none absolute inset-y-0 left-(--x) -ml-px w-0.5 bg-primary peer-focus-visible:[&>span]:outline-2 peer-focus-visible:[&>span]:outline-white"
              >
                <span className="absolute top-1/2 left-1/2 -translate-1/2 rounded-full bg-primary p-2 text-primary-foreground shadow-sheet">
                  <ArrowLeftRight className="size-[18px]" />
                </span>
              </i>
            </>
          )}
          {progress !== null && (
            <i aria-hidden className="pointer-events-none absolute inset-x-0 top-0 bg-primary/10" style={{ height: `${progress}%` }}>
              <span className="absolute -inset-x-3 bottom-0 h-[3px] rounded-full bg-primary" />
            </i>
          )}
        </div>
        <p className="min-h-5 text-center text-[13px] text-hero-muted max-[760px]:hidden">{both && "Kéo thanh dọc để so hai bản"}</p>
      </div>
    </section>
  );
}

function Side({ label, onClick }: { label: string; onClick(): void }) {
  return (
    <button type="button" onClick={onClick} className="min-h-8 rounded-sm underline-offset-4 hover:text-hero-foreground hover:underline">
      {label}
    </button>
  );
}
