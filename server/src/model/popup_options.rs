//! Declares which Cursor popup controls a model exposes, and how each
//! selection reaches the provider request.
//!
//! Cursor's model popup can only render two parameter kinds: an enum (a
//! dropdown of string values) and a boolean (a toggle). Every control declared
//! here maps to one of those kinds *and* to a field the provider adapters
//! actually send, so nothing in the popup is decorative.
use serde::{Deserialize, Serialize};

use crate::{Error, Result};

/// Effort levels offered by default, in provider order. Cursor labels `xhigh`
/// as "Extra High". Models may declare their own list instead.
pub const EFFORT_LEVELS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// Context windows offered by default, in ascending order.
pub const DEFAULT_CONTEXTS: [u64; 5] = [200_000, 356_000, 500_000, 800_000, 1_000_000];

pub const DEFAULT_TEMPERATURE_OPTIONS: [f64; 4] = [0.0, 0.35, 0.7, 1.0];

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ContextMode {
    /// One fixed window: Cursor compacts at that size and never selects another.
    Single,
    /// Cursor may pick any configured window per conversation.
    Select,
}

/// A stored object is merged onto [`PopupOptions::default`]: a row written
/// before this feature existed (`{}`) keeps every control enabled instead of
/// silently publishing an empty popup.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct PopupOptions {
    pub context_enabled: bool,
    pub context_mode: ContextMode,
    pub contexts: Vec<u64>,

    pub effort_enabled: bool,
    pub efforts: Vec<String>,

    pub fast_enabled: bool,
    /// Value sent for the Fast control (e.g. `fast`, `priority`, `flex`).
    pub fast_value: String,
    /// When false, variant names stay short (`Model`) instead of appending the
    /// selected values (`Model Extra High Fast`).
    pub verbose_variant_names: bool,

    pub temperature_enabled: bool,
    /// Sent when Cursor does not override it.
    pub temperature_default: Option<f64>,
    /// Selectable values published as an enum.
    pub temperature_options: Vec<f64>,

    pub max_output_tokens_enabled: bool,
    pub max_output_tokens_default: Option<u64>,
    pub max_output_token_options: Vec<u64>,

    pub reasoning_enabled: bool,
    /// Whether reasoning is on before the user toggles it.
    pub reasoning_default: bool,

    /// Optional per-model token pricing (USD per 1M tokens). When absent the
    /// global pricing in Settings is used for cost estimates.
    #[serde(default)]
    pub input_per_million: Option<f64>,
    #[serde(default)]
    pub output_per_million: Option<f64>,
}

impl Default for PopupOptions {
    fn default() -> Self {
        Self {
            context_enabled: true,
            context_mode: ContextMode::Select,
            contexts: DEFAULT_CONTEXTS.to_vec(),
            effort_enabled: true,
            efforts: EFFORT_LEVELS
                .iter()
                .map(|value| (*value).to_owned())
                .collect(),
            fast_enabled: true,
            fast_value: "fast".into(),
            verbose_variant_names: true,
            temperature_enabled: false,
            temperature_default: None,
            temperature_options: DEFAULT_TEMPERATURE_OPTIONS.to_vec(),
            max_output_tokens_enabled: false,
            max_output_tokens_default: None,
            max_output_token_options: Vec::new(),
            reasoning_enabled: true,
            reasoning_default: true,
            input_per_million: None,
            output_per_million: None,
        }
    }
}

impl PopupOptions {
    /// Canonicalizes a stored configuration and rejects values that could not
    /// be sent. Controls the protocol cannot express are dropped rather than
    /// published as dead UI.
    pub fn normalize(self, provider: super::ProviderType) -> Result<Self> {
        let contexts = ascending_unique(self.contexts, "context window")?;
        if self.context_enabled && contexts.is_empty() {
            return Err(Error::Config(
                "a Context control needs at least one window".into(),
            ));
        }

        // Effort values are provider-defined: OpenAI-style `low`..`max`,
        // Anthropic levels, or a vendor's own tokens. Accept any non-empty,
        // shell-safe word rather than forcing a fixed list.
        let mut efforts = Vec::new();
        for effort in self.efforts {
            let effort = effort.trim().to_ascii_lowercase();
            if effort.is_empty() {
                continue;
            }
            if !effort
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            {
                return Err(Error::Config(format!(
                    "invalid reasoning effort value: {effort}"
                )));
            }
            if !efforts.contains(&effort) {
                efforts.push(effort);
            }
        }
        if self.effort_enabled && efforts.is_empty() {
            return Err(Error::Config(
                "an Effort control needs at least one level".into(),
            ));
        }

        let supports_temperature = matches!(
            provider,
            super::ProviderType::OpenAiChat | super::ProviderType::OpenAiResponses
        );
        let temperature_enabled = self.temperature_enabled && supports_temperature;
        let temperature_default = match self.temperature_default {
            Some(value) if !(0.0..=2.0).contains(&value) => {
                return Err(Error::Config("temperature must be between 0 and 2".into()));
            }
            value => value.filter(|_| temperature_enabled),
        };
        let mut temperature_options = Vec::new();
        for value in self.temperature_options {
            if !(0.0..=2.0).contains(&value) {
                return Err(Error::Config("temperature must be between 0 and 2".into()));
            }
            if !temperature_options
                .iter()
                .any(|known: &f64| (known - value).abs() < f64::EPSILON)
            {
                temperature_options.push(value);
            }
        }
        temperature_options.sort_by(|left, right| left.total_cmp(right));

        let max_output_token_options =
            ascending_unique(self.max_output_token_options, "max output tokens")?;
        if self.max_output_tokens_default == Some(0) {
            return Err(Error::Config(
                "max output tokens must be greater than zero".into(),
            ));
        }
        let max_output_tokens_enabled = self.max_output_tokens_enabled;

        Ok(Self {
            context_enabled: self.context_enabled,
            context_mode: self.context_mode,
            contexts,
            effort_enabled: self.effort_enabled,
            efforts,
            fast_enabled: self.fast_enabled,
            fast_value: normalize_fast_value(&self.fast_value),
            verbose_variant_names: self.verbose_variant_names,
            temperature_enabled,
            temperature_default,
            temperature_options: if temperature_enabled {
                temperature_options
            } else {
                Vec::new()
            },
            max_output_tokens_enabled,
            max_output_tokens_default: self.max_output_tokens_default,
            max_output_token_options: if max_output_tokens_enabled {
                max_output_token_options
            } else {
                Vec::new()
            },
            reasoning_enabled: self.reasoning_enabled && supports_reasoning_toggle(provider),
            reasoning_default: self.reasoning_default,
            input_per_million: self.input_per_million.filter(|rate| *rate >= 0.0),
            output_per_million: self.output_per_million.filter(|rate| *rate >= 0.0),
        })
    }

    /// Context windows to publish, in catalog order.
    pub fn catalog_contexts(&self) -> Vec<u64> {
        if !self.context_enabled {
            return Vec::new();
        }
        match self.context_mode {
            ContextMode::Single => self.contexts.first().copied().into_iter().collect(),
            ContextMode::Select => self.contexts.clone(),
        }
    }

    /// The model's context window for providers that take one. A single fixed
    /// window is authoritative; otherwise the largest configured window is
    /// used so the provider-side cap never under-cuts Cursor's own budget.
    pub fn catalog_context_window_opt(&self) -> Option<u64> {
        match self.context_mode {
            ContextMode::Single => self.contexts.first().copied(),
            ContextMode::Select => self.contexts.last().copied(),
        }
        .filter(|_| self.context_enabled)
    }
}

/// Whether the provider has a reasoning switch independent of the effort
/// level. OpenAI Chat Completions only exposes `reasoning_effort`, so a
/// separate toggle there would have nothing to send.
pub fn supports_reasoning_toggle(provider: super::ProviderType) -> bool {
    matches!(
        provider,
        super::ProviderType::OpenAiResponses | super::ProviderType::Anthropic
    )
}

fn normalize_fast_value(value: &str) -> String {
    let value = value.trim().to_ascii_lowercase();
    if value.is_empty()
        || !value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        "fast".into()
    } else {
        value
    }
}

fn ascending_unique(values: Vec<u64>, label: &str) -> Result<Vec<u64>> {
    let mut sorted = Vec::with_capacity(values.len());
    for value in values {
        if value == 0 {
            return Err(Error::Config(format!("{label} must be greater than zero")));
        }
        if !sorted.contains(&value) {
            sorted.push(value);
        }
    }
    sorted.sort_unstable();
    Ok(sorted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ProviderType;

    fn normalized(options: PopupOptions, model_type: ProviderType) -> PopupOptions {
        options.normalize(model_type).expect("valid options")
    }

    #[test]
    fn single_mode_publishes_only_the_smallest_window() {
        let single = normalized(
            PopupOptions {
                context_mode: ContextMode::Single,
                ..PopupOptions::default()
            },
            ProviderType::OpenAiResponses,
        );
        assert_eq!(single.catalog_contexts(), vec![200_000]);
    }

    #[test]
    fn select_mode_publishes_every_window_in_order() {
        let select = normalized(
            PopupOptions {
                contexts: vec![800_000, 200_000, 500_000],
                ..PopupOptions::default()
            },
            ProviderType::OpenAiResponses,
        );
        assert_eq!(select.catalog_contexts(), vec![200_000, 500_000, 800_000]);
    }

    #[test]
    fn disabled_context_publishes_nothing() {
        let options = normalized(
            PopupOptions {
                context_enabled: false,
                ..PopupOptions::default()
            },
            ProviderType::OpenAiResponses,
        );
        assert!(options.catalog_contexts().is_empty());
    }

    #[test]
    fn anthropic_never_publishes_temperature() {
        let options = normalized(
            PopupOptions {
                temperature_enabled: true,
                temperature_default: Some(0.4),
                ..PopupOptions::default()
            },
            ProviderType::Anthropic,
        );
        assert!(!options.temperature_enabled);
        assert_eq!(options.temperature_default, None);
        assert!(options.temperature_options.is_empty());
    }

    #[test]
    fn rejects_out_of_range_temperature() {
        let result = PopupOptions {
            temperature_enabled: true,
            temperature_default: Some(3.0),
            ..PopupOptions::default()
        }
        .normalize(ProviderType::OpenAiResponses);
        assert!(result.is_err());
    }

    #[test]
    fn legacy_empty_object_keeps_default_controls_enabled() {
        let options: PopupOptions = serde_json::from_str("{}").expect("legacy row");
        assert!(options.context_enabled);
        assert!(options.effort_enabled);
        assert!(options.fast_enabled);
        assert!(!options.contexts.is_empty());
        assert!(!options.efforts.is_empty());
    }

    #[test]
    fn a_partial_object_only_overrides_the_keys_it_sets() {
        let options: PopupOptions =
            serde_json::from_str(r#"{"fast_enabled":false}"#).expect("partial row");
        assert!(!options.fast_enabled);
        assert!(options.context_enabled);
        assert_eq!(
            options.efforts,
            vec!["low", "medium", "high", "xhigh", "max"]
        );
    }

    #[test]
    fn accepts_model_specific_effort_levels() {
        let options = PopupOptions {
            efforts: vec!["turbo".into(), "Minimum".into(), "ultra-high".into()],
            ..PopupOptions::default()
        }
        .normalize(ProviderType::OpenAiResponses)
        .expect("custom levels are allowed");
        assert_eq!(options.efforts, vec!["turbo", "minimum", "ultra-high"]);
    }

    #[test]
    fn rejects_effort_values_with_unsafe_characters() {
        let result = PopupOptions {
            efforts: vec!["high;rm -rf".into()],
            ..PopupOptions::default()
        }
        .normalize(ProviderType::OpenAiResponses);
        assert!(result.is_err());
    }

    #[test]
    fn fast_value_falls_back_when_blank() {
        let options = PopupOptions {
            fast_value: "  ".into(),
            ..PopupOptions::default()
        }
        .normalize(ProviderType::OpenAiResponses)
        .unwrap();
        assert_eq!(options.fast_value, "fast");
    }

    #[test]
    fn effort_levels_are_deduplicated_and_ordered_as_given() {
        let options = normalized(
            PopupOptions {
                efforts: vec!["max".into(), "low".into(), "max".into()],
                ..PopupOptions::default()
            },
            ProviderType::OpenAiResponses,
        );
        assert_eq!(options.efforts, vec!["max", "low"]);
    }
}
