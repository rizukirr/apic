//! Minimal Postman Collection v1.0.0 model.
//!
//! Only the fields `apic convert` actually reads are declared; serde ignores
//! every other key in the export. v1 stores requests in a flat `requests`
//! array; folders reference them by id through their `order` list.

use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub(crate) struct Spec {
    #[serde(default)]
    pub(crate) requests: Vec<Request>,
    #[serde(default)]
    pub(crate) folders: Option<Vec<Folder>>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Folder {
    #[serde(default)]
    pub(crate) name: String,

    /// Request ids belonging to this folder, in order.
    #[serde(default)]
    pub(crate) order: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Request {
    #[serde(default)]
    pub(crate) id: String,
    #[serde(default)]
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) method: String,

    /// Newline-separated `Key: Value` header blob.
    #[serde(default)]
    pub(crate) headers: String,
    #[serde(default)]
    pub(crate) url: String,
    pub(crate) description: Option<String>,

    /// Raw request body text. Any JSON shape is accepted, only a string is
    /// read as text.
    #[serde(rename = "rawModeData")]
    pub(crate) raw_mode_data: Option<serde_json::Value>,

    /// Form entries, or the raw text in older exports.
    pub(crate) data: Option<serde_json::Value>,

    /// How the body is sent: `raw`, `params`, `urlencoded`, `graphql`.
    #[serde(rename = "dataMode")]
    pub(crate) data_mode: Option<serde_json::Value>,

    /// Postman's body options, such as the raw language.
    #[serde(rename = "dataOptions")]
    pub(crate) data_options: Option<serde_json::Value>,

    /// A GraphQL body: its `query` and `variables`.
    #[serde(rename = "graphqlModeData")]
    pub(crate) graphql_mode_data: Option<serde_json::Value>,
}
