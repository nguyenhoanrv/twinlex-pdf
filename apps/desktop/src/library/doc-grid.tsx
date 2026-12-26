import { type DocActions, DocCard } from "./doc-card";
import type { Cover, CoverLoader } from "./doc-cover";
import type { DocView } from "./library-model";

interface Props extends DocActions {
  docs: readonly DocView[];
  loader: CoverLoader;
  authors: ReadonlyMap<string, string>;
  onCover?(pdf: string, cover: Cover): void;
  /** Documents selected for batch translation; with `onSelect` the cards have checkboxes. */
  selected?: ReadonlySet<string>;
  onSelect?(pdf: string, on: boolean): void;
}

/** The shelf: columns adapt to the width; a plank runs under each row, clipped at the edges of the grid. */
export function DocGrid({ docs, selected, authors, ...rest }: Props) {
  return (
    <ul
      className="-mx-10 grid grid-cols-[repeat(auto-fill,minmax(176px,1fr))] gap-x-11 gap-y-10 overflow-x-clip px-10 pt-3 max-[1024px]:-mx-6 max-[1024px]:px-6 max-[760px]:-mx-4 max-[760px]:grid-cols-[repeat(auto-fill,minmax(132px,1fr))] max-[760px]:gap-x-6 max-[760px]:gap-y-6 max-[760px]:px-4"
      aria-label="Tài liệu"
    >
      {docs.map((doc) => (
        <DocCard
          key={doc.recent.pdf}
          doc={doc}
          author={authors.get(doc.recent.pdf) ?? null}
          selected={selected?.has(doc.recent.pdf) ?? false}
          selecting={!!selected?.size}
          {...rest}
        />
      ))}
    </ul>
  );
}
