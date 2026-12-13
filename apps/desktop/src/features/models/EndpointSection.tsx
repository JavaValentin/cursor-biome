import { useMemo, useState } from "react";
import { api, type Model, type ModelType } from "../../shared/api";
import { Button } from "../../shared/ui/Button";
import { FormField, SecretTextInput, TextInput } from "../../shared/ui/FormControls";
import { Icon } from "../../shared/ui/Icon";
import { Modal } from "../../shared/ui/Modal";
import { Select } from "../../shared/ui/Select";
import { Switch } from "../../shared/ui/Switch";
import { addIcon, flatColorOrganizationIcon } from "../../shared/ui/icons";
import { useMessage } from "../../shared/ui/message";
import { appStore } from "../../shared/store/appStore";
import { emptyCursorModelDraft, type CursorModelDraft } from "./CursorModelEditor";
import styles from "./EndpointSection.module.scss";

/** One endpoint is one base URL + key. Its models share those, grouped by `group_name`. */
export type Endpoint = {
  key: string;
  label: string;
  base_url: string;
  models: Model[];
};

export function endpointGroups(models: Model[]): Endpoint[] {
  const groups = new Map<string, Endpoint>();
  for (const model of models) {
    const key = endpointKey(model);
    const group = groups.get(key);
    if (group) {
      group.models.push(model);
    } else {
      groups.set(key, {
        key,
        label: model.group_name?.trim() || providerHost(model.base_url),
        base_url: model.base_url,
        models: [model],
      });
    }
  }
  return [...groups.values()];
}

function endpointKey(model: Model): string {
  return `${model.type}::${model.base_url.trim().toLowerCase()}`;
}

function providerHost(baseUrl: string): string {
  try {
    return new URL(baseUrl).hostname;
  } catch {
    return baseUrl;
  }
}

export function EndpointSection({ endpoints, disabled, onAddModel, onEditModel }: {
  endpoints: Endpoint[];
  disabled: boolean;
  onAddModel: (draft: CursorModelDraft) => void;
  onEditModel: (model: Model) => void;
}) {
  const message = useMessage();
  const [addingEndpoint, setAddingEndpoint] = useState(false);
  const [editingEndpoint, setEditingEndpoint] = useState<Endpoint | null>(null);
  const [indexing, setIndexing] = useState<string | null>(null);
  const [busyModel, setBusyModel] = useState<string | null>(null);

  /** Opens the model form pre-filled with the endpoint's connection details. */
  const addModelTo = (endpoint: Endpoint) => {
    const template = endpoint.models[0];
    const draft = emptyCursorModelDraft();
    onAddModel({
      ...draft,
      providerId: `builtin/${template.type}`,
      model: {
        ...draft.model,
        type: template.type,
        base_url: template.base_url,
        use_full_url: template.use_full_url,
        api_key: template.api_key,
        openai_endpoint: template.openai_endpoint || draft.model.openai_endpoint,
        group_name: endpoint.label,
        custom_headers_enabled: template.custom_headers_enabled,
        custom_headers: { ...template.custom_headers },
      },
    });
  };

  /** Fetches every id the endpoint advertises and creates the ones missing. */
  const indexAll = async (endpoint: Endpoint) => {
    const template = endpoint.models[0];
    setIndexing(endpoint.key);
    try {
      const { models: discovered } = await api.discoverModels({
        type: template.type,
        base_url: template.base_url,
        api_key: template.api_key,
        custom_headers_enabled: template.custom_headers_enabled,
        custom_headers: template.custom_headers,
      });
      const existing = new Set(endpoint.models.map((model) => model.model_id));
      const missing = discovered.filter((id) => !existing.has(id));
      if (missing.length === 0) {
        message(t("该端点已包含全部 {count} 个模型", { count: discovered.length }));
        return;
      }
      const inputs = missing.map((id, offset) => ({
        ...stripModel(template),
        group_name: endpoint.label,
        sort_order: endpoint.models.length + offset + 1,
        model_id: id,
        display_name: id,
        tooltip_data: template.tooltip_data,
      }));
      await appStore.createModels(inputs);
      message(t("已添加 {count} 个模型", { count: missing.length }));
    } catch (cause) {
      message(cause instanceof Error ? cause.message : String(cause), { duration: 5000 });
    } finally {
      setIndexing(null);
    }
  };

  const toggleModel = async (model: Model, disabledNext: boolean) => {
    setBusyModel(model.model_hash);
    try {
      await api.updateModel(model.model_hash, {
        ...stripModel(model),
        group_name: disabledNext ? DISABLED_GROUP : (model.group_name === DISABLED_GROUP ? null : model.group_name),
      });
      await appStore.refresh();
    } catch (cause) {
      message(cause instanceof Error ? cause.message : String(cause), { duration: 5000 });
    } finally {
      setBusyModel(null);
    }
  };

  return <section className={styles.root}>
    <header className={styles.header}>
      <div className={styles.headerText}>
        <span className={styles.title}>{t("端点")}</span>
        <span className={styles.subtitle}>{t("一个端点保存地址、协议与 API Key。修改端点会同步到它下面的所有模型。")}</span>
      </div>
      <Button disabled={disabled} onClick={() => setAddingEndpoint(true)}>
        <Icon icon={addIcon} size="1em" />{t("添加端点")}
      </Button>
    </header>

    <div className={styles.list}>
      {endpoints.map((endpoint) => <article key={endpoint.key} className={styles.card}>
        <div className={styles.cardHead}>
          <Icon icon={flatColorOrganizationIcon} size="1.2em" />
          <div className={styles.cardLabels}>
            <span className={styles.cardName}>{endpoint.label}</span>
            <span className={styles.cardMeta}>
              {endpoint.base_url} · <span className={styles.keyHint}>{maskKey(endpoint.models[0].api_key)}</span>
            </span>
          </div>
          <div className={styles.cardActions}>
            <button
              type="button"
              className={styles.action}
              disabled={disabled || indexing !== null}
              onClick={() => void indexAll(endpoint)}
            >{indexing === endpoint.key ? t("获取中…") : t("索引全部模型")}</button>
            <button type="button" className={styles.action} disabled={disabled} onClick={() => addModelTo(endpoint)}>
              {t("添加模型")}
            </button>
            <button type="button" className={styles.action} disabled={disabled} onClick={() => setEditingEndpoint(endpoint)}>
              {t("编辑")}
            </button>
          </div>
        </div>
        <ul className={styles.models}>
          {endpoint.models.map((model) => {
            const isDisabled = model.group_name === DISABLED_GROUP;
            return <li key={model.model_hash} className={styles.modelRow}>
              <button
                type="button"
                className={styles.modelName}
                disabled={disabled}
                onClick={() => onEditModel(model)}
              >{model.display_name}</button>
              <span className={styles.modelId}>{model.model_id}</span>
              {isDisabled && <span className={styles.disabledTag}>{t("已停用")}</span>}
              <Switch
                label={t("启用 {name}", { name: model.display_name })}
                checked={!isDisabled}
                disabled={disabled || busyModel === model.model_hash}
                onChange={(next) => void toggleModel(model, !next)}
              />
            </li>;
          })}
        </ul>
      </article>)}
      {endpoints.length === 0 && <p className={styles.empty}>{t("还没有端点。添加一个端点后再配置它的模型。")}</p>}
    </div>

    <AddEndpointModal
      open={addingEndpoint}
      onClose={() => setAddingEndpoint(false)}
      onCreate={(draft) => {
        setAddingEndpoint(false);
        onAddModel(draft);
      }}
    />
    <EditEndpointModal
      endpoint={editingEndpoint}
      onClose={() => setEditingEndpoint(null)}
    />
  </section>;
}

const DISABLED_GROUP = "__disabled__";

function maskKey(key: string): string {
  if (key.length <= 8) return "••••";
  return `${key.slice(0, 4)}••••${key.slice(-4)}`;
}

function stripModel(model: Model) {
  const { model_hash: _hash, created_at_ms: _created, updated_at_ms: _updated, ...input } = model;
  return input;
}

function AddEndpointModal({ open, onClose, onCreate }: {
  open: boolean;
  onClose: () => void;
  onCreate: (draft: CursorModelDraft) => void;
}) {
  const [name, setName] = useState("");
  const [type, setType] = useState<ModelType>("openai");
  const [baseUrl, setBaseUrl] = useState("");
  const [apiKey, setApiKey] = useState("");
  const [protocol, setProtocol] = useState("/v1/chat/completions");

  const canSubmit = useMemo(() => Boolean(name.trim() && baseUrl.trim() && apiKey.trim()), [name, baseUrl, apiKey]);

  const submit = () => {
    if (!canSubmit) return;
    const draft = emptyCursorModelDraft();
    onCreate({
      ...draft,
      providerId: `builtin/${type}`,
      model: {
        ...draft.model,
        type,
        base_url: baseUrl.trim(),
        api_key: apiKey.trim(),
        openai_endpoint: type === "openai" ? protocol : "",
        group_name: name.trim(),
        display_name: "",
        model_id: "",
        tooltip_data: name.trim(),
      },
    });
    setName("");
    setBaseUrl("");
    setApiKey("");
  };

  return <Modal open={open} title={t("添加端点")} busy={false} onClose={onClose} onSubmit={submit} submitLabel={t("下一步：选择模型")}>
    <EndpointFields
      name={name}
      type={type}
      baseUrl={baseUrl}
      apiKey={apiKey}
      protocol={protocol}
      onName={setName}
      onType={setType}
      onBaseUrl={setBaseUrl}
      onApiKey={setApiKey}
      onProtocol={setProtocol}
    />
  </Modal>;
}

/** Edits a provider: its name, protocol, address and key, applied to every model. */
function EditEndpointModal({ endpoint, onClose }: {
  endpoint: Endpoint | null;
  onClose: () => void;
}) {
  const message = useMessage();
  const [busy, setBusy] = useState(false);
  const template = endpoint?.models[0];

  const [name, setName] = useState("");
  const [type, setType] = useState<ModelType>("openai");
  const [baseUrl, setBaseUrl] = useState("");
  const [apiKey, setApiKey] = useState("");
  const [protocol, setProtocol] = useState("/v1/chat/completions");

  // Re-seed the form whenever a different endpoint is opened.
  const seed = `${endpoint?.key ?? ""}|${template?.api_key ?? ""}`;
  const [seeded, setSeeded] = useState(seed);
  if (seed !== seeded) {
    setSeeded(seed);
    if (template) {
      setName(endpoint?.label ?? "");
      setType(template.type);
      setBaseUrl(template.base_url);
      setApiKey(template.api_key);
      setProtocol(template.openai_endpoint || "/v1/chat/completions");
    }
  }

  if (!endpoint || !template) return null;

  /**
   * Applies the endpoint to all of its models. A model's identity (its hash) is
   * derived from the endpoint, so this recreates each one and removes the old
   * row; per-model settings are carried over unchanged.
   */
  const save = async () => {
    if (!name.trim() || !baseUrl.trim() || !apiKey.trim()) {
      message(t("端点名称、地址与 API Key 不能为空"), { duration: 4000 });
      return;
    }
    setBusy(true);
    try {
      const nextType = type;
      const inputs = endpoint.models.map((model) => {
        const input = stripModel(model);
        return {
          ...input,
          type: nextType,
          base_url: baseUrl.trim(),
          api_key: apiKey.trim(),
          openai_endpoint: nextType === "openai" ? protocol : "",
          group_name: model.group_name === DISABLED_GROUP ? DISABLED_GROUP : name.trim(),
        };
      });
      // Create before deleting, and bail out if creation failed: deleting
      // first is how a failed sync wiped every model on the endpoint.
      const created = await appStore.createModels(inputs);
      if (!created || created.length !== inputs.length) {
        message(t("同步失败，原有模型已保留"), { duration: 6000 });
        return;
      }
      const removed = await Promise.allSettled(
        endpoint.models.map((model) => api.deleteModel(model.model_hash)),
      );
      const failed = removed.filter((result) => result.status === "rejected");
      await appStore.refresh();
      if (failed.length > 0) {
        // The new models exist, so nothing is lost; the leftovers are old rows
        // that can be cleaned up by saving the endpoint again.
        message(
          t("已同步 {count} 个模型，但有 {failed} 个旧记录未能删除", {
            count: created.length,
            failed: failed.length,
          }),
          { duration: 6000 },
        );
      } else {
        message(t("端点已更新，{count} 个模型已同步", { count: created.length }));
      }
      onClose();
    } catch (cause) {
      message(cause instanceof Error ? cause.message : String(cause), { duration: 6000 });
    } finally {
      setBusy(false);
    }
  };

  return <Modal open title={t("编辑端点")} busy={busy} onClose={onClose} onSubmit={() => void save()} submitLabel={t("保存并同步模型")}>
    <div className={styles.form}>
      <EndpointFields
        name={name}
        type={type}
        baseUrl={baseUrl}
        apiKey={apiKey}
        protocol={protocol}
        onName={setName}
        onType={setType}
        onBaseUrl={setBaseUrl}
        onApiKey={setApiKey}
        onProtocol={setProtocol}
      />
      <p className={styles.warning}>
        {t("这会更新该端点下全部 {count} 个模型使用的地址与密钥。模型名称和各项模型设置保持不变。", { count: endpoint.models.length })}
      </p>
    </div>
  </Modal>;
}

function EndpointFields({ name, type, baseUrl, apiKey, protocol, onName, onType, onBaseUrl, onApiKey, onProtocol }: {
  name: string;
  type: ModelType;
  baseUrl: string;
  apiKey: string;
  protocol: string;
  onName: (value: string) => void;
  onType: (value: ModelType) => void;
  onBaseUrl: (value: string) => void;
  onApiKey: (value: string) => void;
  onProtocol: (value: string) => void;
}) {
  return <div className={styles.form}>
    <FormField label={t("端点名称")} hint={t("作为分组名显示，也用于 Cursor 模型拾取器里的徽章。")}>
      <TextInput placeholder={t("例如 TokenRouter")} value={name} onChange={(event) => onName(event.target.value)} />
    </FormField>
    <FormField label={t("协议")}>
      <Select
        ariaLabel={t("协议")}
        value={type}
        options={[{ value: "openai", label: "OpenAI" }, { value: "anthropic", label: "Anthropic" }]}
        onChange={(value) => onType(value as ModelType)}
      />
    </FormField>
    {type === "openai" && <FormField label={t("请求协议")} hint={t("只决定请求与响应的格式，不会改变请求地址。")}>
      <Select
        ariaLabel={t("请求协议")}
        value={protocol}
        options={[
          { value: "/v1/chat/completions", label: "Chat Completions API" },
          { value: "/v1/responses", label: "Responses API" },
        ]}
        onChange={onProtocol}
      />
    </FormField>}
    <FormField label={t("服务器地址")}>
      <TextInput placeholder="https://api.example.com/v1" value={baseUrl} onChange={(event) => onBaseUrl(event.target.value)} />
    </FormField>
    <FormField label="API Key">
      <SecretTextInput autoComplete="off" placeholder="sk-…" value={apiKey} onChange={(event) => onApiKey(event.target.value)} />
    </FormField>
  </div>;
}
