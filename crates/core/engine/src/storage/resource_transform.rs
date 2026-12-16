//! The resource transform: a host's hook that rewrites a network request's
//! URL, adds HTTP headers to it, or fails it, before the online file source
//! sends it.

use std::sync::Arc;

use crate::storage::resource::Kind;
use crate::storage::response::ResourceError;

/// Header names and values, in the order they are sent.
pub type HttpHeaders = Vec<(String, String)>;

/// What a resource transform changes of a request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Transformed {
    /// The URL to load instead, or `None` to keep the request's.
    pub url: Option<String>,
    /// Headers to add to the HTTP request.
    ///
    /// The names are HTTP field names that neither the file source nor a
    /// transport manages (not `Range`, `If-None-Match`, `If-Modified-Since`,
    /// `Accept-Encoding`, `Host`, `Connection`, `Content-Length`,
    /// `Transfer-Encoding`, ...), and the values are field values. `Accept`
    /// and `User-Agent` replace the defaults the file source sends. A
    /// redirect to another origin drops these headers.
    pub headers: HttpHeaders,
}

/// What a resource transform answers: the changes to the request, or the
/// error to fail it with. A failed request is never sent.
pub type TransformResult = Result<Transformed, ResourceError>;

/// The callback a resource transform answers through, once.
pub type FinishedCallback = Box<dyn FnOnce(TransformResult) + Send>;

/// Changes requests (asynchronously) before the online file source sends
/// them, or fails them. It gets the resource's kind and the URL as
/// requested, before every attempt of a request: the first, each retry, and
/// each revalidation. It runs on the online file source's thread, hence
/// `Send + Sync`.
pub type ResourceTransform = Arc<dyn Fn(Kind, &str, FinishedCallback) + Send + Sync>;
