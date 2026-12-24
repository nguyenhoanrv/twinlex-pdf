// What a provider needs besides the model: its variables, as the catalog lists them (one key for most, several boxes for Azure, Bedrock, Vertex and
// Cloudflare), and a hint where to get them. A saved value never comes back from Rust, only the names of the variables that have one.

import type { ProviderField, ProviderInfo } from "@twinlex/contracts/model-catalog";
import type { ReactNode } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Field, FieldDescription, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { PLANS } from "../translate/plans";
import { ExternalLink } from "./external-link";
import type { ModelForm } from "./model-settings";

/** Subscriptions whose owner also gets credits for this provider's API every month. */
const CREDITS: Readonly<Record<string, { text: string; url: string }>> = {
  anthropic: {
    text: "Gói Claude Max, Ultra và Team có kèm tiền dùng API hằng tháng, phải tự nhận một lần.",
    url: "https://platform.claude.com/docs/en/about-claude/api-credits-for-subscribers",
  },
  gemini: {
    text: "Gói Google AI Pro và Ultra có kèm tiền dùng Gemini API hằng tháng, phải tự nhận trong AI Studio.",
    url: "https://aistudio.google.com/billing",
  },
};

/** Where to get the key when the ordinary one is not the right one, or when the user may already have paid for it. */
function KeyHint({ provider }: { provider: ProviderInfo }) {
  const plan = provider.auth === "api_key" ? PLANS[provider.prefix] : undefined;
  const credit = CREDITS[provider.id];
  if (plan?.keyUrl)
    return (
      <FieldDescription>
        {`Phải dùng key riêng của gói ${plan.name}; key API thường của hãng không tính vào gói. `}
        <ExternalLink url={plan.keyUrl}>Lấy key của gói</ExternalLink>
      </FieldDescription>
    );
  if (credit)
    return (
      <FieldDescription>
        {`${credit.text} `}
        <ExternalLink url={credit.url}>Cách nhận</ExternalLink>
      </FieldDescription>
    );
  return null;
}

/** Which boxes to fill, in the words of the boxes: "Bedrock API key; hoặc Access key ID và Secret access key". */
function neededText(provider: ProviderInfo): string {
  const label = (name: string) => provider.fields.find((f) => f.name === name)?.label ?? name;
  return provider.required_sets.map((set) => set.map(label).join(" và ")).join("; hoặc ");
}

interface BoxProps {
  form: ModelForm;
  field: ProviderField;
  id: string;
  label: string;
  /** The only box of its provider: worded as "the key". */
  single: boolean;
  placeholder: string;
  children?: ReactNode;
}

function Box({ form, field, id, label, single, placeholder, children }: BoxProps) {
  const busy = form.busy !== null;
  const saved = form.saved.includes(field.name);
  return (
    <Field>
      <div className="flex flex-wrap items-center gap-2">
        <FieldLabel htmlFor={id}>{label}</FieldLabel>
        {saved && <Badge variant="secondary">{single ? "Đã lưu key" : "Đã lưu"}</Badge>}
        <span className="flex-1" />
        {saved && (
          <Button
            type="button"
            variant="ghost"
            size="sm"
            aria-label={single ? undefined : `Xóa ${label}`}
            disabled={busy}
            onClick={() => void form.clearField(field.name)}
          >
            {single ? "Xóa key" : "Xóa"}
          </Button>
        )}
      </div>
      <Input
        id={id}
        type={field.secret ? "password" : "text"}
        spellCheck={false}
        autoCorrect="off"
        autoCapitalize="off"
        autoComplete={field.secret ? "new-password" : "off"}
        placeholder={saved ? (single ? "Để trống để giữ key đã lưu" : "Để trống để giữ giá trị đã lưu") : placeholder}
        value={form.typed[field.name] ?? ""}
        disabled={busy}
        onChange={(e) => form.setField(field.name, e.target.value)}
      />
      {children}
    </Field>
  );
}

const KEPT = "được lưu vào file riêng của ứng dụng trên máy này (chỉ tài khoản của bạn đọc được) và không bao giờ hiện lại ở đây.";

export function ProviderFields({ form, provider }: { form: ModelForm; provider: ProviderInfo }) {
  const { fields } = provider;
  const optional = provider.required_sets.length === 0;
  if (fields.length === 1)
    return (
      <Box
        form={form}
        field={fields[0]}
        id="model-key"
        label={optional ? "Key (không bắt buộc)" : "Key"}
        single
        placeholder={optional ? "Để trống nếu máy chủ không cần key" : "Dán key của nhà cung cấp"}
      >
        <KeyHint provider={provider} />
        <FieldDescription>
          {optional ? "Ollama, LM Studio thường không cần key. " : ""}
          {`Key ${KEPT}`}
        </FieldDescription>
      </Box>
    );
  return (
    <div className="grid gap-3" role="group" aria-label={`Thông tin kết nối ${provider.label}`}>
      <FieldDescription>{`Cần điền: ${neededText(provider)}. Các ô khác không bắt buộc.`}</FieldDescription>
      {fields.map((field) => (
        <Box
          key={field.name}
          form={form}
          field={field}
          id={`model-field-${field.name}`}
          label={field.label}
          single={false}
          placeholder=""
        />
      ))}
      <KeyHint provider={provider} />
      <FieldDescription>{`Các giá trị này ${KEPT}`}</FieldDescription>
    </div>
  );
}
