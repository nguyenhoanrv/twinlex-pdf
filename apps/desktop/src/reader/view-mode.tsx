import { Segmented } from "@/components/shared/segmented";
import type { NarrowPane } from "../shell/title-bar";
import type { Solo } from "./split-view";

type Mode = NarrowPane | "both";

/** Original, both or translation. A narrow window only fits one pane, so "both" is not offered there. */
export function ViewMode({
  narrow,
  pane,
  onPane,
  solo,
  onSolo,
}: {
  narrow: boolean;
  pane: NarrowPane;
  onPane(pane: NarrowPane): void;
  solo: Solo;
  onSolo(solo: Solo): void;
}) {
  const sides = [
    { value: "src" as const, label: "Gốc" },
    { value: "dst" as const, label: "Dịch" },
  ];
  return (
    <Segmented<Mode>
      label="Cách xem"
      value={narrow ? pane : (solo ?? "both")}
      onChange={(mode) => {
        if (narrow) {
          if (mode !== "both") onPane(mode);
        } else onSolo(mode === "both" ? null : mode);
      }}
      items={narrow ? sides : [sides[0], { value: "both", label: "Song song" }, sides[1]]}
      className="flex-none"
    />
  );
}
