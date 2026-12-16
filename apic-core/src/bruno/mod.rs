//! Bruno collection import: both on-disk formats (`.bru` and YAML
//! OpenCollection) parse into the types below, which the walker maps to
//! contracts.

// vibekit: removed in Task 3 once the walker uses every type
#![allow(dead_code)]

pub(crate) mod bru;
pub(crate) mod yml;

/// One `name: value` entry of a Bruno list, with whether it is enabled.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Pair {
    pub(crate) name: String,
    pub(crate) value: String,
    pub(crate) enabled: bool,
}

/// One multipart form entry. A file entry's `value` is its first path.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FormPart {
    pub(crate) name: String,
    pub(crate) value: String,
    pub(crate) is_file: bool,
    pub(crate) content_type: Option<String>,
    pub(crate) enabled: bool,
}

/// A request body.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Body {
    None,
    /// A JSON body, as written.
    Json(String),
    /// A text, XML or SPARQL body, as written.
    Text(String),
    Multipart(Vec<FormPart>),
    /// A GraphQL body. `variables` is JSON text, empty for none.
    Graphql {
        query: String,
        variables: String,
    },
    /// A body kind apic has no model for, named, e.g. `form-urlencoded`.
    Unsupported(String),
}

/// Request, folder or collection auth.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Auth {
    None,
    Inherit,
    Bearer(String),
    /// Any other mode, named, e.g. `basic`.
    Other(String),
}

/// What kind of item a request file holds.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Kind {
    Http,
    Graphql,
    /// Not a request apic can model, named, e.g. `grpc`.
    Skip(String),
}

/// One request, in either format.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BrunoRequest {
    pub(crate) name: Option<String>,
    pub(crate) kind: Kind,
    pub(crate) method: String,
    pub(crate) url: String,
    pub(crate) query: Vec<Pair>,
    pub(crate) headers: Vec<Pair>,
    pub(crate) body: Body,
    pub(crate) auth: Auth,
    pub(crate) docs: Option<String>,
    /// Features present on the request that apic drops, e.g. `scripts`.
    pub(crate) dropped: Vec<String>,
}

/// The headers and auth a collection or folder passes down.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Level {
    pub(crate) headers: Vec<Pair>,
    pub(crate) auth: Auth,
}

/// One environment: its plain variables and the names of its secret ones.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct BrunoEnv {
    pub(crate) vars: Vec<Pair>,
    pub(crate) secrets: Vec<String>,
}
