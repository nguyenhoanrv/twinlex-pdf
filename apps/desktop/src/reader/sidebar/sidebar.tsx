import {
  ChartNoAxesColumn,
  Languages,
  LayoutGrid,
  type LucideIcon,
  MessageCircle,
  PenLine,
  TextAlignStart,
  TextSearch,
} from "lucide-react";
import { useEffect, useMemo, useRef } from "react";
import { Sheet, SheetContent, SheetTitle } from "@/components/ui/sheet";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useMediaQuery } from "@/hooks/use-media-query";
import { keyHint } from "@/lib/platform";
import type { PreselectScope } from "../../dialogs/translate-dialog";
import type { Reader } from "../../pdf/reader";
import type { UserGlossaryStore } from "../../state/edits";
import type { NotesStore } from "../../state/notes";
import { type SidebarTab, useAppState, useDispatch } from "../../state/store";
import type { ExportReport } from "../../translate/client";
import type { ReviewEntry } from "../../translate/sidecar";
import type { ChatThread } from "./chat-runtime";
import { ChatTab } from "./chat-tab";
import { GlossaryTab } from "./glossary-tab";
import { NotesTab, useNotes } from "./notes-tab";
import { OutlineTab } from "./outline-tab";
import { type PageMarks, PagesTab } from "./pages-tab";
import { checkItems, ReportTab, useReview } from "./report-tab";
import { SearchTab } from "./search-tab";

interface TabDef {
  id: SidebarTab;
  label: string;
  hint: string;
  icon: LucideIcon;
}

/** The Reading group and the Working group, separated by a divider. */
const READ_TABS: TabDef[] = [
  { id: "outline", label: "Mục lục", hint: "Mục lục", icon: TextAlignStart },
  { id: "search", label: "Tìm trong tài liệu", hint: `Tìm (${keyHint(["⌘", "F"])})`, icon: TextSearch },
  { id: "pages", label: "Ảnh các trang", hint: "Ảnh các trang", icon: LayoutGrid },
];
const WORK_TABS: TabDef[] = [
  { id: "report", label: "Thông tin bản dịch", hint: "Bản dịch: chi phí, thời gian, chỗ cần kiểm tra", icon: ChartNoAxesColumn },
  { id: "glossary", label: "Thuật ngữ", hint: "Thuật ngữ", icon: Languages },
  { id: "notes", label: "Highlight và ghi chú", hint: "Highlight và ghi chú", icon: PenLine },
  { id: "chat", label: "Hỏi AI", hint: "Hỏi AI về tài liệu", icon: MessageCircle },
];

/** Tabs usable only once a translation exists: an untranslated document on one of these tabs switches to Contents. */
export const NEEDS_TRANSLATION: ReadonlySet<SidebarTab> = new Set(["glossary", "notes", "chat"]);
/** At or below this width the sidebar overlays the page (sheet) instead of pushing the reading area. */
export const OVERLAY_QUERY = "(max-width: 900px)";

const matches = (query: string) => typeof window.matchMedia === "function" && window.matchMedia(query).matches;

export interface SidebarProps {
  reader: Reader | null;
  notes: NotesStore | null;
  chat: ChatThread | null;
  glossary: UserGlossaryStore | null;
  /** Paragraph edits rejected by the core (paragraph id → reason). */
  rejected: ReadonlyMap<string, string>;
  /** Paragraphs with edits not yet rebuilt. */
  edited: readonly string[];
  /** The pane the Pages tab renders thumbnails from. */
  pagesSide: "left" | "right";
  /** Focus mode: hides the sidebar (its state is kept). */
  hidden: boolean;
  onExport(side: "src" | "dst"): Promise<ExportReport | null>;
  onOpenExported(path: string): Promise<void>;
  /** Opens the Translate dialog. */
  onTranslate(): void;
  /** Opens the Translate dialog on the chapter of `page` (a citation of an untranslated page in Ask AI), or on `page` alone (`scope` "page": the Pages tab menu). */
  onTranslatePage(page: number, scope?: PreselectScope): void;
  onRetry(jobId: string): void;
  /** Opens the floating Note card of a highlight. */
  onEditNote(id: string): void;
  /** Opens the dialog of review-pass fixes. */
  onOpenReview?(): void;
  /** Reads `review.jsonl` (tests substitute a fake). */
  loadReview?(outDir: string): Promise<ReviewEntry[]>;
}

/**
 * Reader sidebar: a 48px icon column (vertical tabs, tooltips, arrows that switch tabs) and the panel of the selected tab, closed
 * until a tab is pressed; at ≤900px it opens as a sheet over the page.
 */
export function Sidebar(props: SidebarProps) {
  const { reader, notes, rejected, edited, hidden } = props;
  const state = useAppState();
  const dispatch = useDispatch();
  const { sidebar, translation, parmap } = state;
  const docPath = state.doc?.path ?? null;
  const overlay = useMediaQuery(OVERLAY_QUERY);
  const notesSnap = useNotes(notes);
  const review = useReview(translation?.result ?? null, props.loadReview);
  const map = parmap.map;

  // the panel starts closed and stays as the user left it; over a narrow page it would cover the new document
  useEffect(() => {
    if (docPath && matches(OVERLAY_QUERY)) dispatch({ type: "set_sidebar", open: false });
  }, [docPath, dispatch]);
  // untranslated document on a tab that needs a translation: go back to Contents
  const untranslated = !translation;
  // biome-ignore lint/correctness/useExhaustiveDependencies: only checked when the document or translation changes, so the user can still click that tab to read the explanation
  useEffect(() => {
    if (docPath && untranslated && NEEDS_TRANSLATION.has(sidebar.tab)) dispatch({ type: "set_sidebar", tab: "outline" });
  }, [docPath, untranslated, dispatch]);

  const marks = useMemo((): PageMarks => {
    const pageOf = (id: string) => map?.byId(id)?.page;
    const pages = (ids: Iterable<string>) => new Set([...ids].map(pageOf).filter((p): p is number => typeof p === "number"));
    const check = checkItems(map, rejected, review);
    return {
      highlights: notesSnap.items,
      editedPages: pages(edited),
      rejectedPages: pages(rejected.keys()),
      checkPages: new Set(check.map((c) => c.page).filter((p): p is number => p !== null)),
    };
  }, [map, rejected, review, edited, notesSnap.items]);

  if (hidden) return null;

  // pressing the open tab again closes the panel
  const isOpen = (tab: SidebarTab) => sidebar.open && sidebar.tab === tab;
  const press = (tab: SidebarTab, wasOpen = isOpen(tab)) => {
    if (wasOpen) dispatch({ type: "set_sidebar", open: false });
  };

  const panel = (
    <div className="flex w-[300px] min-w-0 flex-col max-[1180px]:w-[248px]">
      <TabsContent value="outline" className="flex min-h-0 flex-col">
        <OutlineTab reader={reader} />
      </TabsContent>
      <TabsContent value="search" className="flex min-h-0 flex-col">
        <SearchTab reader={reader} />
      </TabsContent>
      <TabsContent value="pages" className="flex min-h-0 flex-col">
        <PagesTab reader={reader} side={props.pagesSide} marks={marks} onTranslatePage={(page) => props.onTranslatePage(page, "page")} />
      </TabsContent>
      <TabsContent value="report" className="flex min-h-0 flex-col">
        <ReportTab
          reader={reader}
          map={map}
          rejected={rejected}
          review={review}
          onTranslate={props.onTranslate}
          onRetry={props.onRetry}
          onOpenReview={props.onOpenReview}
        />
      </TabsContent>
      <TabsContent value="glossary" className="flex min-h-0 flex-col">
        <GlossaryTab store={props.glossary} />
      </TabsContent>
      <TabsContent value="notes" className="flex min-h-0 flex-col">
        <NotesTab
          store={notes}
          reader={reader}
          onEditNote={props.onEditNote}
          onExport={props.onExport}
          onOpenExported={props.onOpenExported}
        />
      </TabsContent>
      <TabsContent value="chat" className="flex min-h-0 flex-col">
        <ChatTab chat={props.chat} reader={reader} onTranslatePage={props.onTranslatePage} />
      </TabsContent>
    </div>
  );

  return (
    <aside className="flex min-h-0 shrink-0" aria-label="Thanh bên">
      <Tabs
        orientation="vertical"
        value={sidebar.open ? sidebar.tab : null}
        onValueChange={(tab) => dispatch({ type: "set_sidebar", open: true, tab: tab as SidebarTab })}
        className="flex h-full min-h-0 flex-row gap-0 bg-sidebar text-sidebar-foreground"
      >
        <TabsList
          variant="line"
          // with the panel closed, moving focus along the column must not open it
          activateOnFocus={sidebar.open}
          aria-label="Công cụ"
          className="h-full! w-12 shrink-0 justify-start gap-1 rounded-none px-0 py-2"
        >
          {READ_TABS.map((t) => (
            <RailTab key={t.id} tab={t} isOpen={() => isOpen(t.id)} onPress={(wasOpen) => press(t.id, wasOpen)} />
          ))}
          <span className="my-1.5 h-px w-6 bg-border" aria-hidden />
          {WORK_TABS.map((t) => (
            <RailTab
              key={t.id}
              tab={t}
              count={t.id === "notes" ? notesSnap.items.length : 0}
              isOpen={() => isOpen(t.id)}
              onPress={(wasOpen) => press(t.id, wasOpen)}
            />
          ))}
        </TabsList>
        {sidebar.open &&
          (overlay ? (
            <Sheet open onOpenChange={(open) => !open && dispatch({ type: "set_sidebar", open: false })}>
              <SheetContent
                side="left"
                showCloseButton={false}
                className="w-auto max-w-[calc(100vw-24px)] flex-row gap-0 bg-sidebar p-0 sm:max-w-none"
                aria-label="Bảng bên"
              >
                <SheetTitle className="sr-only">Bảng bên</SheetTitle>
                {panel}
              </SheetContent>
            </Sheet>
          ) : (
            <div className="flex min-h-0 pb-2">
              <div className="flex overflow-hidden rounded-lg border bg-background">{panel}</div>
            </div>
          ))}
      </Tabs>
    </aside>
  );
}

function RailTab({
  tab,
  count = 0,
  isOpen,
  onPress,
}: {
  tab: TabDef;
  /** Items of the tab: named in the label only, the icons stay bare. */
  count?: number;
  isOpen(): boolean;
  onPress(wasOpen?: boolean): void;
}) {
  const Icon = tab.icon;
  // Where a click focuses the button (WebView2), the focus selects the tab before the click arrives: judge by the state at the press.
  const atPress = useRef<boolean | undefined>(undefined);
  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <TabsTrigger
            value={tab.id}
            onPointerDown={() => {
              atPress.current = isOpen();
            }}
            onClick={() => {
              onPress(atPress.current);
              atPress.current = undefined;
            }}
            aria-label={count ? `${tab.label}, ${count} mục` : tab.label}
            className="size-8 flex-none justify-center! rounded-md p-0 text-muted-foreground after:hidden hover:bg-accent hover:text-accent-foreground group-data-[variant=line]/tabs-list:data-active:bg-accent data-active:text-accent-foreground dark:group-data-[variant=line]/tabs-list:data-active:bg-accent dark:data-active:text-accent-foreground data-active:shadow-none [&_svg:not([class*='size-'])]:size-[18px]"
          />
        }
      >
        <Icon aria-hidden />
      </TooltipTrigger>
      <TooltipContent side="right">{tab.hint}</TooltipContent>
    </Tooltip>
  );
}
