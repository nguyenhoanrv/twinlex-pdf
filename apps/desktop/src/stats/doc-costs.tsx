import { docTitle } from "../library/library-model";
import type { RecentView } from "../translate/client";
import { baseName } from "../translate/client";
import { PASS_CONFIG, PASS_LABELS } from "./cost-by-stage-chart";
import { type DocRow, usdPerPage } from "./stats-data";

/** Three decimals: one document often costs less than a cent. */
const price = usdPerPage;

/** What each document cost, as a bar split by pass; the widest bar is the most expensive one. */
export function DocCosts({ rows, recents }: { rows: readonly DocRow[]; recents: readonly RecentView[] }) {
  const max = Math.max(0, ...rows.map((r) => r.usd));
  const titleOf = (pdf: string) => {
    const r = recents.find((x) => x.pdf === pdf);
    return r ? docTitle(r) : baseName(pdf);
  };
  return (
    <ul className="mt-3 grid gap-3" aria-label="Chi phí từng bài">
      {rows.map((row) => (
        <li
          key={row.pdf}
          className="grid grid-cols-[minmax(0,18rem)_minmax(0,1fr)_minmax(6rem,auto)] items-center gap-4 text-sm max-[760px]:grid-cols-[minmax(0,1fr)_auto]"
        >
          <span className="line-clamp-2 break-words">{titleOf(row.pdf)}</span>
          <span
            className="flex h-3 gap-px max-[760px]:order-3 max-[760px]:col-span-2"
            role="img"
            aria-label={row.passes.map((p) => `${PASS_LABELS[p.pass]} ${price(p.usd)}`).join(", ")}
          >
            {row.passes.map(
              (p) =>
                p.usd > 0 && (
                  <i
                    key={p.pass}
                    title={`${PASS_LABELS[p.pass]}: ${price(p.usd)}`}
                    className="block rounded-[2px]"
                    style={{ width: `${(p.usd / max) * 100}%`, background: PASS_CONFIG[p.pass].color }}
                  />
                ),
            )}
          </span>
          <span className="text-right font-mono">
            {row.usd === 0 && row.planRuns > 0 ? "theo gói" : row.usd === 0 && row.unpricedRuns > 0 ? "không biết giá" : price(row.usd)}
          </span>
        </li>
      ))}
    </ul>
  );
}
