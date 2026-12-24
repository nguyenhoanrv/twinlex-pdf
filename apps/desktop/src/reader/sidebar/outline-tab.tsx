import { cn } from "cn";
import { LayoutGrid } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { Button } from "@/components/ui/button";
import { activeNode, loadReaderOutline, type OutlineNode } from "../../pdf/outline";
import { type PageSet, parseSpec } from "../../pdf/page-set";
import type { Reader } from "../../pdf/reader";
import { useAppState, useDispatch } from "../../state/store";
import { useReaderSnapshot } from "../use-reader";
import { PanelBody, PanelHead, PanelNote } from "./panel";

/** Translated pages of the open translation; null means the whole document (a malformed page string also counts as the whole document). */
function translatedPagesOf(pages: string | null | undefined, numPages: number): PageSet | null {
  if (!pages) return null;
  try {
    return parseSpec(pages, numPages);
  } catch {
    return null;
  }
}

/** Contents tab: the outline embedded in the PDF, or one built from headings; the entry being read is highlighted from the current page. */
export function OutlineTab({ reader }: { reader: Reader | null }) {
  const snap = useReaderSnapshot(reader);
  const { parmap, translation } = useAppState();
  const dispatch = useDispatch();
  const [nodes, setNodes] = useState<OutlineNode[] | null>(null);
  const [generated, setGenerated] = useState(false);
  const map = parmap.map;
  const pagesSpec = translation?.result.pages;
  const ready = snap.pages > 0;

  useEffect(() => {
    if (!reader || !ready) {
      setNodes(null);
      return;
    }
    let current = true;
    const translated = map && reader.left.doc ? translatedPagesOf(pagesSpec, reader.left.doc.numPages) : null;
    loadReaderOutline(reader.right.doc, reader.left.doc, { map, translated })
      .then((o) => {
        if (!current) return;
        setNodes(o.nodes);
        setGenerated(o.generated);
      })
      .catch((error) => {
        console.warn("Không đọc được mục lục:", error);
        if (current) setNodes([]);
      });
    return () => {
      current = false;
    };
  }, [reader, snap.docs, ready, map, pagesSpec]);

  const active = useMemo(() => (nodes ? activeNode(nodes, snap.page) : null), [nodes, snap.page]);
  // jump to an entry: for a heading paragraph (generated entry) highlight and flash that paragraph; otherwise go to the page and flash its border
  const go = (node: OutlineNode) => {
    if (!reader || node.page === null) return;
    if (node.paragraphId && reader.overlay.revealParagraph(node.paragraphId)) return;
    reader.goToPage(node.page);
    reader.overlay.flashPage(node.page);
  };

  return (
    <>
      <PanelHead title="Mục lục" />
      <PanelBody>
        {nodes === null && <PanelNote>Mở một tài liệu để xem mục lục.</PanelNote>}
        {nodes?.length === 0 && (
          <>
            <PanelNote>Không tìm thấy mục lục hay tiêu đề nào trong tài liệu này. Dùng tab Các trang để xem nhanh và nhảy trang.</PanelNote>
            <Button variant="outline" size="sm" className="mt-3" onClick={() => dispatch({ type: "set_sidebar", tab: "pages" })}>
              <LayoutGrid />
              Mở tab Các trang
            </Button>
          </>
        )}
        {nodes && nodes.length > 0 && (
          <>
            {generated && <PanelNote className="mb-2">Mục lục tự tạo từ tiêu đề: tài liệu không có mục lục nhúng sẵn.</PanelNote>}
            {/* biome-ignore lint/a11y/noNoninteractiveElementToInteractiveRole: the nested lists are the tree */}
            <ul className="flex flex-col gap-px" role="tree" aria-label={generated ? "Mục lục tự tạo" : "Mục lục"}>
              <OutlineItems nodes={nodes} active={active} depth={0} onGo={go} />
            </ul>
          </>
        )}
      </PanelBody>
    </>
  );
}

function OutlineItems({
  nodes,
  active,
  depth,
  onGo,
}: {
  nodes: OutlineNode[];
  active: OutlineNode | null;
  depth: number;
  onGo(node: OutlineNode): void;
}) {
  return (
    <>
      {nodes.map((n, i) => (
        // biome-ignore lint/a11y/useFocusableInteractive: the button inside takes the focus
        // biome-ignore lint/suspicious/noArrayIndexKey: titles repeat, and the outline never reorders
        <li key={`${i}-${n.title}`} role="treeitem" aria-selected={n === active}>
          <button
            type="button"
            className={cn(
              "flex w-full items-baseline gap-2 rounded-md px-2 py-1.5 text-left text-sm text-muted-foreground hover:bg-sidebar-accent hover:text-foreground disabled:pointer-events-none disabled:opacity-50",
              depth > 0 && "text-[13px]",
              n === active && "bg-background font-semibold text-foreground shadow-sm",
            )}
            style={depth > 0 ? { paddingLeft: `${8 + depth * 14}px` } : undefined}
            aria-current={n === active ? "true" : undefined}
            disabled={n.page === null}
            onClick={() => onGo(n)}
          >
            <span className="min-w-0 flex-1">{n.title}</span>
            {n.page !== null && <span className="shrink-0 font-mono text-xs text-muted-foreground tabular-nums">{n.page}</span>}
          </button>
          {n.children.length > 0 && (
            <ul className="flex flex-col gap-px" role="group">
              <OutlineItems nodes={n.children} active={active} depth={depth + 1} onGo={onGo} />
            </ul>
          )}
        </li>
      ))}
    </>
  );
}
