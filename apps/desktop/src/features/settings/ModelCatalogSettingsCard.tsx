import { useEffect, useState } from "react";
import { api } from "../../shared/api";
import { Switch } from "../../shared/ui/Switch";
import { TitledCard } from "../../shared/ui/TitledCard";
import { useMessage } from "../../shared/ui/message";
import styles from "./ModelCatalogSettingsCard.module.scss";

/**
 * Controls what Cursor's model picker lists. `hide_builtin_models` makes the
 * gateway publish only its own models, so Cursor's built-in entries disappear.
 */
export function ModelCatalogSettingsCard() {
  const message = useMessage();
  const [hideBuiltin, setHideBuiltin] = useState(false);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    let disposed = false;
    void api.modelCatalogSettings()
      .then((settings) => {
        if (!disposed) setHideBuiltin(settings.hide_builtin_models);
      })
      .catch((cause) => message(cause instanceof Error ? cause.message : String(cause)))
      .finally(() => {
        if (!disposed) setLoading(false);
      });
    return () => { disposed = true; };
  }, [message]);

  const update = async (hide_builtin_models: boolean) => {
    const previous = hideBuiltin;
    setHideBuiltin(hide_builtin_models);
    setSaving(true);
    try {
      const settings = await api.setModelCatalogSettings({ hide_builtin_models });
      setHideBuiltin(settings.hide_builtin_models);
      message(t("模型列表设置已保存"));
    } catch (cause) {
      setHideBuiltin(previous);
      message(cause instanceof Error ? cause.message : String(cause), { duration: 5000 });
    } finally {
      setSaving(false);
    }
  };

  return <TitledCard title={t("模型列表")}>
    <div className={styles.row}>
      <div className={styles.labels}>
        <span className={styles.name}>{t("隐藏 Cursor 自带模型")}</span>
        <span className={styles.description}>
          {t("开启后模型列表中只显示本网关配置的模型。")}
        </span>
      </div>
      <Switch
        label={t("隐藏 Cursor 自带模型")}
        checked={hideBuiltin}
        disabled={loading || saving}
        onChange={(next) => void update(next)}
      />
    </div>
    <p className={styles.note}>
      {t("在 Cursor 中重新打开模型选择器即可看到变化。")}
    </p>
  </TitledCard>;
}
