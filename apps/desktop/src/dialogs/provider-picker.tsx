// The provider field: every provider and account of the catalog (about 45), searchable, in three groups.
import type { ProviderInfo } from "@twinlex/contracts/model-catalog";
import {
  Combobox,
  ComboboxCollection,
  ComboboxContent,
  ComboboxEmpty,
  ComboboxGroup,
  ComboboxInput,
  ComboboxItem,
  ComboboxLabel,
  ComboboxList,
} from "@/components/ui/combobox";

interface Item {
  value: string;
  label: string;
}
interface Group {
  label: string;
  items: Item[];
}

/** The groups in display order, each in the catalog's order; empty ones are left out. */
export function providerGroups(providers: readonly ProviderInfo[]): Group[] {
  const label = (p: ProviderInfo) => {
    const twin = p.auth === "account" && providers.some((o) => o !== p && o.label === p.label); // OpenRouter: by key and by sign-in
    return twin ? `${p.label} (đăng nhập)` : p.label;
  };
  const group = (name: string, wanted: (p: ProviderInfo) => boolean): Group => ({
    label: name,
    items: providers.filter(wanted).map((p) => ({ value: p.id, label: label(p) })),
  });
  return [
    group("Gói đang có", (p) => p.billing === "plan"),
    group("API key", (p) => p.billing !== "plan" && !p.needs_base_url),
    group("Khác", (p) => p.billing !== "plan" && p.needs_base_url),
  ].filter((g) => g.items.length > 0);
}

interface Props {
  id: string;
  providers: readonly ProviderInfo[];
  value: string | null;
  disabled: boolean;
  onChange(id: string): void;
}

export function ProviderPicker({ id, providers, value, disabled, onChange }: Props) {
  const groups = providerGroups(providers);
  const selected = groups.flatMap((g) => g.items).find((i) => i.value === value) ?? null;
  return (
    <Combobox
      items={groups}
      value={selected}
      isItemEqualToValue={(a: Item, b: Item) => a.value === b.value}
      onValueChange={(item: Item | null) => item && onChange(item.value)}
    >
      <ComboboxInput
        id={id}
        placeholder="Tìm và chọn nhà cung cấp"
        spellCheck={false}
        autoCorrect="off"
        autoCapitalize="off"
        disabled={disabled}
        triggerLabel="Mở danh sách nhà cung cấp"
      />
      <ComboboxContent>
        <ComboboxEmpty>Không có nhà cung cấp nào khớp.</ComboboxEmpty>
        <ComboboxList>
          {(group: Group) => (
            <ComboboxGroup key={group.label} items={group.items}>
              <ComboboxLabel>{group.label}</ComboboxLabel>
              <ComboboxCollection>
                {(item: Item) => (
                  <ComboboxItem key={item.value} value={item}>
                    {item.label}
                  </ComboboxItem>
                )}
              </ComboboxCollection>
            </ComboboxGroup>
          )}
        </ComboboxList>
      </ComboboxContent>
    </Combobox>
  );
}
