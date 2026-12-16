//! Direct in-process host adapter for [`mln_plugin`] plugins.
//!
//! Registers [`mln_plugin::LayerPlugin`], [`mln_plugin::ExpressionPlugin`], and
//! [`mln_plugin::ProjectionPlugin`] directly on [`crate::RegistryBuilder`]
//! without crossing the C Plugin ABI, enabling the same plugin crate to run
//! natively, on Wasm, and over the C ABI (`mln_plugin_c`).

mod expression;
mod extension;
mod layer;
mod program;
mod projection;

pub(crate) use expression::register_expression_plugin;
pub(crate) use extension::{build_feature_transform_plugin, build_member_plugin, build_router_plugin};
pub use layer::{ValidatedLayerDesc, build_layer_type, validate_layer_desc};
pub use program::{create_program_static, resolve_attribute_name, resolve_uniform_block, to_attribute_format};
pub(crate) use projection::register_projection_plugin;

/// How many textures a plugin's program can sample: fewer than the
/// engine's programs, which have room for the feature rows' texture.
pub const PLUGIN_MAX_TEXTURES: usize = mln_plugin::MAX_TEXTURES;

/// Borrows an engine [`View`](crate::camera::View) as an [`mln_plugin::View`]
/// for the duration of `f` (useful in plugin unit tests).
pub fn with_view<R>(view: &crate::camera::View, f: impl FnOnce(mln_plugin::View<'_>) -> R) -> R {
    layer::with_view(view, f)
}
