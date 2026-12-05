import type { ContextMode, ModelType, PopupOptions } from "../../shared/api";
import { Switch } from "../../shared/ui/Switch";
import { Select } from "../../shared/ui/Select";
import styles from "./PopupOptionsEditor.module.scss";

const DEFAULT_MAX_OUTPUT_TOKENS = [4_096, 8_192, 16_384, 32_768];

const ALL_EFFORTS: { value: string; label: string }[] = [
  { value: "low", label: "Low" },
  { value: "medium", label: "Medium" },
  { value: "high", label: "High" },
  { value: "xhigh", label: "Extra High" },
  { value: "max", label: "Max" },
];

export function defaultPopupOptions(type: ModelType): PopupOptions {
  return {
    context_enabled: true,
    context_mode: "select",
    contexts: [200_000, 356_000, 500_000, 800_000, 1_000_000],
    effort_enabled: true,
    efforts: ALL_EFFORTS.map((effort) => effort.value),
    fast_enabled: true,
    fast_value: "fast",
    verbose_variant_names: true,
    // Anthropic Messages has no temperature field; the server drops it, and the
    // UI hides it for the same reason.
    temperature_enabled: false,
    temperature_default: null,
    temperature_options: [0, 0.35, 0.7, 1],
    max_output_tokens_enabled: false,
    max_output_tokens_default: null,
    max_output_token_options: [],
    reasoning_enabled: type !== "openai",
    reasoning_default: type !== "openai",
    input_per_million: null,
    output_per_million: null,
  };
}

export function formatTokens(tokens: number): string {
  if (tokens >= 1_000_000 && tokens % 1_000_000 === 0) return `${tokens / 1_000_000}M`;
  if (tokens >= 1_000 && tokens % 1_000 === 0) return `${tokens / 1_000}K`;
  return String(tokens);
}

/** Parses `200k`, `1.5m`, or a plain count. Returns null when invalid. */
export function parseTokens(value: string): number | null {
  const match = /^(\d+(?:\.\d+)?)\s*([km])?$/i.exec(value.trim());
  if (!match) return null;
  const base = Number(match[1]);
  if (!Number.isFinite(base) || base <= 0) return null;
  const multiplier = match[2]?.toLowerCase() === "m" ? 1_000_000 : match[2]?.toLowerCase() === "k" ? 1_000 : 1;
  const tokens = Math.round(base * multiplier);
  return Number.isSafeInteger(tokens) ? tokens : null;
}

export function PopupOptionsEditor({ type, options, onChange }: {
  type: ModelType;
  options: PopupOptions;
  onChange: (options: PopupOptions) => void;
}) {
  const set = (patch: Partial<PopupOptions>) => onChange({ ...options, ...patch });
  const supportsTemperature = type === "openai";

  return <div className={styles.root}>
    <OptionRow
      name={t("上下文")}
      description={t("上下文窗口档位，用于触发对话压缩。")}
      enabled={options.context_enabled}
      onEnabledChange={(context_enabled) => set({
        context_enabled,
        ...(context_enabled && options.contexts.length === 0
          ? { contexts: defaultPopupOptions(type).contexts }
          : {}),
      })}
    >
      <div className={styles.modeRow}>
        <Select
          ariaLabel={t("上下文模式")}
          value={options.context_mode}
          options={[
            { value: "select", label: t("可选择多个档位") },
            { value: "single", label: t("固定单一档位") },
          ]}
          onChange={(value) => set({ context_mode: value as ContextMode })}
        />
      </div>
      <TokenList
        label={t("档位")}
        values={options.contexts}
        format={formatTokens}
        parse={parseTokens}
        onChange={(contexts) => set({ contexts })}
      />
    </OptionRow>

    <OptionRow
      name={t("推理强度")}
      description={t("模型投入的推理强度，作为枚举发送。")}
      enabled={options.effort_enabled}
      onEnabledChange={(effort_enabled) => set({
        effort_enabled,
        ...(effort_enabled && options.efforts.length === 0
          ? { efforts: ALL_EFFORTS.map((effort) => effort.value) }
          : {}),
      })}
    >
      <div className={styles.chipRow} role="group" aria-label={t("推理强度档位")}>
        {ALL_EFFORTS.map((effort) => {
          const active = options.efforts.includes(effort.value);
          return <button
            key={effort.value}
            type="button"
            aria-pressed={active}
            className={styles.chip}
            onClick={() => set({
              // Keep the chosen level in catalog order rather than click order.
              efforts: active
                ? options.efforts.filter((value) => value !== effort.value)
                : ALL_EFFORTS.map((item) => item.value).filter((value) => value === effort.value || options.efforts.includes(value)),
            })}
          >{effort.label}</button>;
        })}
        <input
          className={styles.addInput}
          aria-label={t("添加自定义强度")}
          placeholder={t("自定义…")}
          onKeyDown={(event) => {
            if (event.key !== "Enter") return;
            event.preventDefault();
            const value = event.currentTarget.value.trim().toLowerCase();
            if (!value || !/^[a-z0-9._-]+$/.test(value) || options.efforts.includes(value)) return;
            set({ efforts: [...options.efforts, value] });
            event.currentTarget.value = "";
          }}
        />
      </div>
    </OptionRow>

    <OptionRow
      name={t("快速模式")}
      description={t("开启后以 service_tier=fast 发送，速度更快。")}
      enabled={options.fast_enabled}
      onEnabledChange={(fast_enabled) => set({ fast_enabled })}
    >
      <label className={styles.inlineField}>
        <span>{t("发送值")}</span>
        <input
          className={styles.addInput}
          aria-label={t("快速模式发送值")}
          placeholder="fast"
          value={options.fast_value}
          onChange={(event) => set({ fast_value: event.target.value })}
        />
        <span className={styles.fieldHint}>{t("例如 fast、priority、flex")}</span>
      </label>
    </OptionRow>

    <OptionRow
      name={t("模型价格")}
      description={t("用于成本估算（每百万 Token，美元）。留空则使用系统设置中的全局价格。")}
      enabled={options.input_per_million !== null || options.output_per_million !== null}
      onEnabledChange={(enabled) => set(enabled
        ? { input_per_million: 0, output_per_million: 0 }
        : { input_per_million: null, output_per_million: null })}
    >
      <div className={styles.inlineField}>
        <span>{t("输入")}</span>
        <input
          className={styles.addInput}
          aria-label={t("输入价格")}
          type="number"
          min={0}
          step="0.01"
          value={options.input_per_million ?? 0}
          onChange={(event) => set({ input_per_million: event.target.value === "" ? null : Number(event.target.value) })}
        />
        <span>{t("输出")}</span>
        <input
          className={styles.addInput}
          aria-label={t("输出价格")}
          type="number"
          min={0}
          step="0.01"
          value={options.output_per_million ?? 0}
          onChange={(event) => set({ output_per_million: event.target.value === "" ? null : Number(event.target.value) })}
        />
        <span className={styles.fieldHint}>{t("美元 / 1M Token")}</span>
      </div>
    </OptionRow>

    <OptionRow
      name={t("完整名称")}
      description={t("开启时模型名会带上档位（如 Fable 高强度）；关闭后只显示模型名。")}
      enabled={options.verbose_variant_names}
      onEnabledChange={(verbose_variant_names) => set({ verbose_variant_names })}
    />

    {supportsTemperature && <OptionRow
      name={t("温度")}
      description={t("采样温度，随请求发送。Anthropic 协议不支持，因此仅 OpenAI 可用。")}
      enabled={options.temperature_enabled}
      onEnabledChange={(temperature_enabled) => set({
        temperature_enabled,
        ...(temperature_enabled && options.temperature_options.length === 0
          ? { temperature_options: [0, 0.35, 0.7, 1], temperature_default: options.temperature_default ?? 0.7 }
          : {}),
      })}
    >
      <NumberList
        decimals
        label={t("可选值")}
        values={options.temperature_options}
        defaultValue={options.temperature_default}
        onChange={(temperature_options) => set({ temperature_options })}
        onDefaultChange={(temperature_default) => set({ temperature_default })}
      />
    </OptionRow>}

    <OptionRow
      name={t("最大输出 Token")}
      description={t("输出 token 上限，作为枚举随请求发送。")}
      enabled={options.max_output_tokens_enabled}
      onEnabledChange={(max_output_tokens_enabled) => set({
        max_output_tokens_enabled,
        // Enabling with no values would leave a control that cannot be saved.
        ...(max_output_tokens_enabled && options.max_output_token_options.length === 0
          ? {
              max_output_token_options: DEFAULT_MAX_OUTPUT_TOKENS,
              max_output_tokens_default: options.max_output_tokens_default ?? DEFAULT_MAX_OUTPUT_TOKENS[0],
            }
          : {}),
      })}
    >
      <NumberList
        label={t("可选值")}
        values={options.max_output_token_options}
        defaultValue={options.max_output_tokens_default}
        format={formatTokens}
        onChange={(max_output_token_options) => set({ max_output_token_options })}
        onDefaultChange={(max_output_tokens_default) => set({ max_output_tokens_default })}
      />
    </OptionRow>

    <OptionRow
      name={t("推理")}
      description={type === "anthropic"
        ? t("开启后发送 thinking 配置。OpenAI Chat 只有 effort，没有独立开关。")
        : t("开启后发送 reasoning 配置。OpenAI Chat 只有 effort，没有独立开关。")}
      enabled={options.reasoning_enabled}
      onEnabledChange={(reasoning_enabled) => set({ reasoning_enabled })}
    >
      {options.reasoning_enabled && <label className={styles.defaultToggle}>
        <span>{t("默认开启")}</span>
        <Switch
          label={t("默认开启")}
          checked={options.reasoning_default}
          onChange={(reasoning_default) => set({ reasoning_default })}
        />
      </label>}
    </OptionRow>
  </div>;
}

function OptionRow({ name, description, enabled, onEnabledChange, children }: {
  name: string;
  description: string;
  enabled: boolean;
  onEnabledChange: (enabled: boolean) => void;
  children?: React.ReactNode;
}) {
  return <section className={styles.row} data-enabled={enabled || undefined}>
    <div className={styles.head}>
      <div className={styles.labels}>
        <span className={styles.name}>{name}</span>
        <span className={styles.description}>{description}</span>
      </div>
      <Switch label={name} checked={enabled} onChange={onEnabledChange} />
    </div>
    {enabled && children && <div className={styles.body}>{children}</div>}
  </section>;
}

function TokenList({ label, values, format, parse, onChange }: {
  label: string;
  values: number[];
  format: (value: number) => string;
  parse: (value: string) => number | null;
  onChange: (values: number[]) => void;
}) {
  return <div className={styles.listColumn}>
    <span className={styles.listLabel}>{label}</span>
    <div className={styles.chips}>
      {values.map((value) => <span key={value} className={styles.tokenChip}>
        {format(value)}
        <button
          type="button"
          aria-label={t("移除 {value}", { value: format(value) })}
          onClick={() => onChange(values.filter((item) => item !== value))}
        >×</button>
      </span>)}
      <input
        className={styles.addInput}
        aria-label={t("添加{label}", { label })}
        placeholder={t("如 256k")}
        onKeyDown={(event) => {
          if (event.key !== "Enter") return;
          event.preventDefault();
          const parsed = parse(event.currentTarget.value);
          if (parsed === null) return;
          if (!values.includes(parsed)) onChange([...values, parsed].sort((left, right) => left - right));
          event.currentTarget.value = "";
        }}
      />
    </div>
  </div>;
}

function NumberList({ label, values, defaultValue, decimals, format, onChange, onDefaultChange }: {
  label: string;
  values: number[];
  defaultValue: number | null;
  decimals?: boolean;
  format?: (value: number) => string;
  onChange: (values: number[]) => void;
  onDefaultChange: (value: number | null) => void;
}) {
  const display = format ?? ((value: number) => String(value));
  return <div className={styles.listColumn}>
    <span className={styles.listLabel}>{label}</span>
    <div className={styles.chips}>
      {values.map((value) => <span
        key={value}
        className={styles.tokenChip}
        data-default={defaultValue === value || undefined}
      >
        <button
          type="button"
          className={styles.defaultPick}
          aria-pressed={defaultValue === value}
          title={t("设为默认")}
          onClick={() => onDefaultChange(defaultValue === value ? null : value)}
        >{display(value)}</button>
        <button
          type="button"
          aria-label={t("移除 {value}", { value: display(value) })}
          className={styles.remove}
          onClick={() => {
            onChange(values.filter((item) => item !== value));
            if (defaultValue === value) onDefaultChange(null);
          }}
        >×</button>
      </span>)}
      <input
        className={styles.addInput}
        aria-label={t("添加{label}", { label })}
        placeholder={decimals ? t("如 0.5") : t("如 8192")}
        onKeyDown={(event) => {
          if (event.key !== "Enter") return;
          event.preventDefault();
          const raw = event.currentTarget.value.trim();
          const parsed = decimals ? Number(raw) : parseTokens(raw);
          if (parsed === null || !Number.isFinite(parsed)) return;
          if (!values.includes(parsed)) onChange([...values, parsed].sort((left, right) => left - right));
          if (defaultValue === null) onDefaultChange(parsed);
          event.currentTarget.value = "";
        }}
      />
    </div>
    {defaultValue !== null && <span className={styles.defaultHint}>{t("默认 {value}", { value: display(defaultValue) })}</span>}
  </div>;
}
