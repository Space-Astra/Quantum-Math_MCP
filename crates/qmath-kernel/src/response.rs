//! Wolfram|Alpha-inspired structured response & Pod formatting for the QuantumMath Rust kernel.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::time::Instant;

/// A Wolfram|Alpha-style structured information pod.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pod {
    pub title: String,
    pub content: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latex: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wolfram: Option<String>,
}

impl Pod {
    pub fn new(title: impl Into<String>, content: impl Into<Value>) -> Self {
        Self {
            title: title.into(),
            content: content.into(),
            latex: None,
            wolfram: None,
        }
    }

    pub fn with_latex(mut self, latex: impl Into<String>) -> Self {
        self.latex = Some(latex.into());
        self
    }

    pub fn with_wolfram(mut self, wolfram: impl Into<String>) -> Self {
        self.wolfram = Some(wolfram.into());
        self
    }
}

/// Uniform structured envelope returned by every kernel operation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KernelResponse {
    pub ok: bool,
    pub engine: String,
    pub operation: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exact: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approx: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latex: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wolfram: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub pods: Vec<Pod>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub steps: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub warnings: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_ref: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elapsed_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub svg_path: Option<String>,
    /// Internal field consumed by MCP layer to attach ImageContent; omitted from text JSON if desired.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_png_base64: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra: Option<Map<String, Value>>,
}

impl KernelResponse {
    pub fn ok(
        engine: impl Into<String>,
        operation: impl Into<String>,
        result: impl Into<Value>,
    ) -> Self {
        Self {
            ok: true,
            engine: engine.into(),
            operation: operation.into(),
            input: None,
            result: Some(result.into()),
            exact: None,
            approx: None,
            latex: None,
            wolfram: None,
            pods: Vec::new(),
            steps: Vec::new(),
            warnings: Vec::new(),
            session_ref: None,
            error: None,
            hint: None,
            elapsed_ms: None,
            image_path: None,
            svg_path: None,
            image_png_base64: None,
            extra: None,
        }
    }

    pub fn err(
        engine: impl Into<String>,
        operation: impl Into<String>,
        error: impl Into<String>,
    ) -> Self {
        Self {
            ok: false,
            engine: engine.into(),
            operation: operation.into(),
            input: None,
            result: None,
            exact: None,
            approx: None,
            latex: None,
            wolfram: None,
            pods: Vec::new(),
            steps: Vec::new(),
            warnings: Vec::new(),
            session_ref: None,
            error: Some(error.into()),
            hint: None,
            elapsed_ms: None,
            image_path: None,
            svg_path: None,
            image_png_base64: None,
            extra: None,
        }
    }

    pub fn with_input(mut self, input: impl Into<Value>) -> Self {
        self.input = Some(input.into());
        self
    }

    pub fn with_exact(mut self, exact: impl Into<Value>) -> Self {
        self.exact = Some(exact.into());
        self
    }

    pub fn with_approx(mut self, approx: impl Into<Value>) -> Self {
        self.approx = Some(approx.into());
        self
    }

    pub fn with_latex(mut self, latex: impl Into<String>) -> Self {
        self.latex = Some(latex.into());
        self
    }

    pub fn with_wolfram(mut self, wolfram: impl Into<String>) -> Self {
        self.wolfram = Some(wolfram.into());
        self
    }

    pub fn with_pod(mut self, pod: Pod) -> Self {
        self.pods.push(pod);
        self
    }

    pub fn with_pods(mut self, pods: Vec<Pod>) -> Self {
        self.pods = pods;
        self
    }

    pub fn with_steps(mut self, steps: Vec<String>) -> Self {
        self.steps = steps;
        self
    }

    pub fn with_warning(mut self, warning: impl Into<String>) -> Self {
        self.warnings.push(warning.into());
        self
    }

    pub fn with_session_ref(mut self, sref: impl Into<String>) -> Self {
        self.session_ref = Some(sref.into());
        self
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn with_elapsed(mut self, start: Instant) -> Self {
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        self.elapsed_ms = Some((ms * 100.0).round() / 100.0);
        self
    }

    pub fn with_extra(mut self, key: impl Into<String>, value: impl Into<Value>) -> Self {
        self.extra
            .get_or_insert_with(Map::new)
            .insert(key.into(), value.into());
        self
    }

    /// Convert to JSON Value for text content, stripping large raw base64 payload (which is sent separately as MCP ImageContent).
    pub fn to_mcp_text_json(&self) -> Value {
        let mut clone = self.clone();
        clone.image_png_base64 = None;
        serde_json::to_value(clone).unwrap_or_else(|_| serde_json::json!({"ok": false, "error": "serialization error"}))
    }
}

/// Safe f64 -> JSON Value handling NaN and Infinity cleanly.
pub fn f64_to_json(v: f64) -> Value {
    if v.is_nan() {
        Value::String("NaN".to_string())
    } else if v.is_infinite() {
        Value::String(if v.is_sign_positive() {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        })
    } else {
        // Normalize -0.0 to 0.0
        let clean = if v == 0.0 { 0.0 } else { v };
        serde_json::json!(clean)
    }
}
