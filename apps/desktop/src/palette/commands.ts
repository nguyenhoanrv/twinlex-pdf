import {
  BookOpen,
  ChartColumn,
  FolderOpen,
  Keyboard,
  Languages,
  Layers,
  type LucideIcon,
  Maximize,
  MessageSquare,
  Moon,
  PenLine,
  Plus,
  Save,
  Search,
  Settings,
  Sparkles,
  Sun,
} from "lucide-react";
import { IS_MAC } from "@/lib/platform";
import type { View } from "../shell/app-sidebar";

export interface Command {
  id: string;
  group: "Đi tới" | "Lệnh";
  title: string;
  icon: LucideIcon;
  run(): void;
}

export interface CommandContext {
  dark: boolean;
  go(view: View): void;
  openPdf(): void;
  settings(tab: "ai" | "app"): void;
  theme(theme: "light" | "dark"): void;
  shortcuts(): void;
  /** Present in the Reader. */
  reader: {
    translate(): void;
    find(): void;
    focus(): void;
    chat(): void;
    /** Absent while the document has no translation. */
    save: (() => void) | null;
    reveal: (() => void) | null;
  } | null;
}

export const revealLabel = IS_MAC ? "Hiện trong Finder" : "Hiện trong thư mục";

export function commandsOf(ctx: CommandContext): Command[] {
  const goTo = (view: View, title: string, icon: LucideIcon): Command => ({
    id: `go-${view}`,
    group: "Đi tới",
    title,
    icon,
    run: () => ctx.go(view),
  });
  const command = (id: string, title: string, icon: LucideIcon, run: () => void): Command => ({ id, group: "Lệnh", title, icon, run });
  const r = ctx.reader;
  return [
    goTo("library", "Thư viện", BookOpen),
    goTo("notes", "Sổ tay", PenLine),
    goTo("queue", "Hàng đợi", Layers),
    goTo("stats", "Thống kê", ChartColumn),
    ...(r
      ? [
          command("translate", "Dịch bài này", Languages, r.translate),
          command("find", "Tìm trong bài", Search, r.find),
          command("focus", "Chế độ tập trung", Maximize, r.focus),
          command("chat", "Hỏi AI về bài này", MessageSquare, r.chat),
          ...(r.save ? [command("save", "Lưu bản dịch", Save, r.save)] : []),
          ...(r.reveal ? [command("reveal", revealLabel.replace("Hiện", "Hiện bản dịch"), FolderOpen, r.reveal)] : []),
        ]
      : []),
    command("open", "Mở PDF", Plus, ctx.openPdf),
    command("model", "Đổi model dịch", Sparkles, () => ctx.settings("ai")),
    command("settings", "Cài đặt ứng dụng", Settings, () => ctx.settings("app")),
    command("theme", ctx.dark ? "Chuyển sang giao diện sáng" : "Chuyển sang giao diện tối", ctx.dark ? Sun : Moon, () =>
      ctx.theme(ctx.dark ? "light" : "dark"),
    ),
    command("keys", "Xem phím tắt", Keyboard, ctx.shortcuts),
  ];
}
