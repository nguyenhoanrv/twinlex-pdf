import { zodResolver } from "@hookform/resolvers/zod";
import { save as saveDialog } from "@tauri-apps/plugin-dialog";
import { readTextFile } from "@tauri-apps/plugin-fs";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { FileSpreadsheet, RotateCcw } from "lucide-react";
import { useEffect, useMemo, useState, useSyncExternalStore } from "react";
import { Controller, useForm, useWatch } from "react-hook-form";
import { z } from "zod";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Field, FieldError, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Table, TableBody, TableCell, TableRow } from "@/components/ui/table";
import { revealLabel } from "../../palette/commands";
import { type GlossaryRow, parseGlossary } from "../../pdf/glossary-csv";
import { type MergedTerm, mergeGlossary, normTerm, pyStrip, type UserGlossaryStore } from "../../state/edits";
import { editsLocked, useAppState } from "../../state/store";
import { toasts } from "../../state/toasts";
import { baseName } from "../../translate/client";
import { saveGlossaryCsv } from "../../translate/library-api";
import { PanelBody, PanelHead, PanelNote } from "./panel";

const NO_TERMS = { status: "loading" as const, items: [], error: null };
const noSub = () => () => undefined;

/**
 * Glossary tab: merged table = the pass-0 table (`<name>.glossary.csv`) with the user's edits layered on top. The translation
 * column is edited in place (Enter saves, Esc cancels); only edited or added rows are written to `glossary-user.csv`. Removing
 * an edit reverts the row to the pass-0 version.
 */
export function GlossaryTab({ store }: { store: UserGlossaryStore | null }) {
  const state = useAppState();
  const { translation } = state;
  const locked = editsLocked(state);
  const path = translation?.result.glossary ?? null;
  const [base, setBase] = useState<GlossaryRow[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [editing, setEditing] = useState<string | null>(null);
  const { control: filterControl } = useForm({ defaultValues: { filter: "" } });
  const filter = useWatch({ control: filterControl, name: "filter" });
  const user = useSyncExternalStore(store?.subscribe ?? noSub, store?.getSnapshot ?? (() => NO_TERMS));

  useEffect(() => {
    setBase(null);
    setError(null);
    if (!path) return;
    let current = true;
    readTextFile(path)
      .then((text) => current && setBase(parseGlossary(text)))
      .catch((e) => current && setError(`Không đọc được bảng thuật ngữ: ${String(e)}`));
    return () => {
      current = false;
    };
  }, [path]);

  const rows = useMemo(() => (base ? mergeGlossary(base, user.items) : []), [base, user.items]);
  const shown = useMemo(() => {
    const q = filter.trim().toLowerCase();
    return q ? rows.filter((r) => r.source.toLowerCase().includes(q) || r.target.toLowerCase().includes(q)) : rows;
  }, [rows, filter]);

  const head = (
    <PanelHead title="Thuật ngữ">
      {base && (
        <span className="text-xs text-muted-foreground" role="status">
          {filter ? `${shown.length}/${rows.length}` : rows.length} thuật ngữ{user.items.length ? ` · ${user.items.length} đã sửa` : ""}
        </span>
      )}
    </PanelHead>
  );
  if (!path)
    return (
      <>
        {head}
        <PanelBody>
          <PanelNote>Dịch tài liệu để có bảng thuật ngữ. Bảng được rút tự động ở bước đầu, bạn sửa được rồi dựng lại.</PanelNote>
        </PanelBody>
      </>
    );
  if (error || !base)
    return (
      <>
        {head}
        <PanelBody>
          <PanelNote className={error ? "text-destructive" : undefined}>{error ?? "Đang đọc…"}</PanelNote>
        </PanelBody>
      </>
    );
  const editable = !!store && user.status === "ready" && !locked;
  const commit = (source: string, target: string) => {
    if (store?.setTarget(base, source, target)) setEditing(null);
  };
  // the effective table (pass 0 merged with applied edits) once the core has written it; otherwise the pass-0 table
  const csv = translation?.result.glossary_effective ?? path;
  const exportCsv = async () => {
    if (!translation) return;
    try {
      const dest = await saveDialog({ defaultPath: baseName(csv), filters: [{ name: "CSV", extensions: ["csv"] }] });
      if (!dest) return;
      const written = await saveGlossaryCsv(translation.result.out_dir, dest, await readTextFile(csv));
      toasts.show(`Đã lưu ${baseName(written)}`, {
        action: { label: revealLabel, onClick: () => void revealItemInDir(written).catch(() => undefined) },
      });
    } catch (e) {
      toasts.error("Không xuất được bảng thuật ngữ", { description: String(e) });
    }
  };
  return (
    <>
      {head}
      <PanelBody className="flex flex-col gap-2">
        <Controller
          name="filter"
          control={filterControl}
          render={({ field }) => <Input type="search" placeholder="Lọc thuật ngữ" aria-label="Lọc thuật ngữ" {...field} />}
        />
        {user.status === "broken" && (
          <p className="text-xs text-destructive" role="alert">
            {user.error ?? "Không đọc được glossary-user.csv."}
          </p>
        )}
        <PanelNote className="px-0">
          {locked
            ? "Đang dịch hoặc dựng lại tài liệu này; chờ xong rồi sửa thuật ngữ."
            : "Bấm vào bản dịch để sửa (Enter lưu, Esc hủy), rồi bấm Dựng lại: chỉ các đoạn chứa thuật ngữ đã sửa được dịch lại."}
        </PanelNote>
        {shown.length === 0 && filter ? (
          <PanelNote className="px-0">Không có thuật ngữ nào khớp “{filter.trim()}”.</PanelNote>
        ) : (
          <Table>
            <TableBody>
              {shown.map((r) => (
                <TermRow
                  key={r.source.toLowerCase()}
                  row={r}
                  editable={editable}
                  editing={editing === r.source}
                  onEdit={() => setEditing(r.source)}
                  onCancel={() => setEditing(null)}
                  onCommit={(target) => commit(r.source, target)}
                  onReset={() => store?.remove(r.source)}
                />
              ))}
            </TableBody>
          </Table>
        )}
        {editable && (
          <AddTerm
            exists={(s) => rows.some((r) => normTerm(r.source) === normTerm(s))}
            onAdd={(s, t) => store?.setTarget(base, s, t) ?? false}
          />
        )}
        <Button
          variant="outline"
          size="sm"
          className="self-start"
          onClick={() => void exportCsv()}
          title="Lưu bảng thuật ngữ thành file CSV"
        >
          <FileSpreadsheet />
          Xuất CSV
        </Button>
      </PanelBody>
    </>
  );
}

/** A term's translation field: must not be empty after trimming whitespace the way the core does (`pyStrip`). */
const termTargetSchema = z.object({ target: z.string().refine((v) => pyStrip(v) !== "", "Bản dịch không được để trống") });

/** In-place edit: Enter saves, Esc cancels, leaving the field saves if changed. */
function TermEditor({ row, onCancel, onCommit }: { row: MergedTerm; onCancel(): void; onCommit(target: string): void }) {
  const { control, handleSubmit, getValues, reset } = useForm({
    resolver: zodResolver(termTargetSchema),
    defaultValues: { target: row.target },
  });
  const save = handleSubmit((v) => onCommit(v.target));
  return (
    <Controller
      name="target"
      control={control}
      render={({ field, fieldState }) => (
        <Input
          autoFocus
          className="h-7"
          aria-label={`Bản dịch của ${row.source}`}
          aria-invalid={fieldState.invalid}
          {...field}
          onBlur={() => {
            const draft = getValues("target");
            if (draft.trim() && draft.trim() !== row.target) void save();
            else onCancel();
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter") void save();
            if (e.key === "Escape") {
              e.stopPropagation();
              reset({ target: row.target });
              onCancel();
            }
          }}
        />
      )}
    />
  );
}

function TermRow({
  row,
  editable,
  editing,
  onEdit,
  onCancel,
  onCommit,
  onReset,
}: {
  row: MergedTerm;
  editable: boolean;
  editing: boolean;
  onEdit(): void;
  onCancel(): void;
  onCommit(target: string): void;
  onReset(): void;
}) {
  return (
    <TableRow className={row.edited ? "bg-muted/50" : undefined}>
      <TableCell className="align-top whitespace-normal">{row.source}</TableCell>
      <TableCell className="whitespace-normal">
        {editing ? (
          <TermEditor row={row} onCancel={onCancel} onCommit={onCommit} />
        ) : (
          <Button
            variant="ghost"
            size="sm"
            className="h-auto justify-start py-0.5 text-left whitespace-normal"
            disabled={!editable}
            onClick={onEdit}
            title={editable ? "Bấm để sửa bản dịch" : undefined}
          >
            {row.target}
          </Button>
        )}
        {row.edited && !editing && (
          <span className="ml-1 inline-flex items-center gap-1">
            <Badge variant="secondary" title={row.base ? `Bản của lượt 0: ${row.base}` : "Thuật ngữ bạn thêm"}>
              {row.base ? "đã sửa" : "đã thêm"}
            </Badge>
            {editable && (
              <Button
                variant="ghost"
                size="icon-xs"
                onClick={onReset}
                aria-label={`Bỏ chỗ sửa của ${row.source}`}
                title={row.base ? `Quay về bản của lượt 0: ${row.base}` : "Xóa thuật ngữ đã thêm"}
              >
                <RotateCcw />
              </Button>
            )}
          </span>
        )}
      </TableCell>
    </TableRow>
  );
}

/** Add term: both fields must be non-empty after trimming whitespace. */
const addTermSchema = z.object({
  source: z.string().refine((v) => pyStrip(v) !== ""),
  target: z.string().refine((v) => pyStrip(v) !== ""),
});

/** Add a term; if the source term is already in the table (ignoring case and whitespace), report a duplicate and do not add it. */
function AddTerm({ exists, onAdd }: { exists(source: string): boolean; onAdd(source: string, target: string): boolean }) {
  const { control, handleSubmit, reset, setError } = useForm({
    resolver: zodResolver(addTermSchema),
    defaultValues: { source: "", target: "" },
  });
  const [source, target] = useWatch({ control, name: ["source", "target"] });
  return (
    <form
      className="flex flex-col gap-2 border-t pt-2"
      aria-label="Thêm thuật ngữ"
      onSubmit={handleSubmit((v) => {
        if (exists(v.source)) {
          setError("source", { message: "Thuật ngữ này đã có trong bảng; bấm vào bản dịch của nó để sửa." });
          return;
        }
        if (onAdd(v.source, v.target)) reset();
      })}
    >
      <Controller
        name="source"
        control={control}
        render={({ field, fieldState }) => (
          <Field data-invalid={fieldState.invalid}>
            <FieldLabel htmlFor="new-term-source" className="sr-only">
              Thuật ngữ gốc mới
            </FieldLabel>
            <Input id="new-term-source" placeholder="Thuật ngữ gốc" aria-invalid={fieldState.invalid} {...field} />
            <FieldError errors={[fieldState.error]} />
          </Field>
        )}
      />
      <Controller
        name="target"
        control={control}
        render={({ field, fieldState }) => (
          <Field data-invalid={fieldState.invalid}>
            <FieldLabel htmlFor="new-term-target" className="sr-only">
              Bản dịch của thuật ngữ mới
            </FieldLabel>
            <Input id="new-term-target" placeholder="Bản dịch" aria-invalid={fieldState.invalid} {...field} />
            <FieldError errors={[fieldState.error]} />
          </Field>
        )}
      />
      <Button type="submit" size="sm" className="self-start" disabled={!source.trim() || !target.trim()}>
        Thêm
      </Button>
    </form>
  );
}
