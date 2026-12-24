import { DocCard } from "./doc-card";
import type { Cover, CoverLoader } from "./doc-cover";
import type { DocView } from "./library-model";

interface Props {
  docs: readonly DocView[];
  loader: CoverLoader;
  onOpen(pdf: string): void;
  onTranslate(pdf: string): void;
  onForget(doc: DocView): void;
  onCover?(pdf: string, cover: Cover): void;
  /** Documents selected for batch translation; with `onSelect` the cards have checkboxes. */
  selected?: ReadonlySet<string>;
  onSelect?(pdf: string, on: boolean): void;
}

/** Grid of document cards: columns adapt to the width, two columns in narrow windows. */
export function DocGrid({ docs, selected, ...rest }: Props) {
  return (
    <ul
      className="grid grid-cols-[repeat(auto-fill,minmax(176px,1fr))] gap-x-5 gap-y-6 max-[900px]:grid-cols-[repeat(auto-fill,minmax(140px,1fr))] max-[900px]:gap-x-3 max-[900px]:gap-y-5 max-[560px]:grid-cols-2"
      aria-label="Tài liệu"
    >
      {docs.map((doc) => (
        <DocCard key={doc.recent.pdf} doc={doc} selected={selected?.has(doc.recent.pdf) ?? false} selecting={!!selected?.size} {...rest} />
      ))}
    </ul>
  );
}
