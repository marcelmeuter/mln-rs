//! GLSL shared by the offline Vulkan compiler and the plugin compiler.

use mln_gfx::gpu::ShaderKey;
use mln_gfx::projection_variant::ProjectionVariant;
use mln_gfx::shaders::program::{Define, Program, Stage, Variants};
use mln_gfx::shaders::source::GlslSource;
use naga::back::spv;
use sha2::{Digest, Sha256};

use crate::Module;

/// Adreno 6xx drivers can lose the device on implicit-LOD sampling. An
/// explicit bias of zero picks the same level. Only fragments support it.
pub fn compose(source: &GlslSource, program: &Program, stage: Stage, defines: &str) -> Result<String, String> {
    match stage {
        Stage::Vertex => crate::compose(source, program, stage, defines),
        Stage::Fragment => crate::compose(
            source,
            program,
            stage,
            &format!("#define texture(sampler, uv) texture(sampler, uv, 0.0)\n{defines}"),
        ),
    }
}

/// Identifies both stages including their generated declarations and the
/// order of bits in the variant index and paint specialization constant.
/// A program supplied by a plugin can have the same name as a built-in.
pub fn fingerprint(program: &Program) -> Result<[u8; 32], String> {
    let source = program.sources.glsl.ok_or("missing GLSL")?;
    let mut digest = Sha256::new();
    for stage in [Stage::Vertex, Stage::Fragment] {
        digest.update(compose(source, program, stage, "")?.replace("\r\n", "\n"));
        digest.update([0]);
    }
    digest.update([u8::from(program.clip_layer_depth), u8::from(specializes(program))]);
    for name in program.variant_defines() {
        digest.update(name);
        digest.update([0]);
    }
    digest.update([0]);
    for property in program.properties {
        digest.update(property.name);
        digest.update([0]);
    }
    Ok(digest.finalize().into())
}

/// For small property sets, bake each vertex layout so the GPU can omit
/// unused inputs entirely. Limit this to eight layouts per projection and
/// set of program defines. Larger sets share one specialized pair.
#[must_use]
pub fn specializes(program: &Program) -> bool {
    program.properties.len() > 3
}

/// The keys that need distinct pairs of stages in the program's pack.
pub fn variants(program: &'static Program, projections: &[ProjectionVariant]) -> Result<Vec<ShaderKey>, String> {
    let switches = program.variant_defines();
    if switches.len() > Define::CAPACITY {
        return Err("too many variant defines".into());
    }
    let properties = if specializes(program) { &[] } else { program.properties };
    let layouts = 1 << properties.len();
    let mut keys = Vec::new();
    for bits in 0..1 << switches.len() {
        for &projection in projections {
            for mask in 0..layouts {
                let uniforms = properties
                    .iter()
                    .enumerate()
                    .filter_map(|(i, property)| (mask & (1 << i) != 0).then_some(property));
                let mut key = program.variant_key(uniforms, projection);
                for (i, name) in switches.iter().enumerate() {
                    if bits & (1 << i) != 0 {
                        key = key.with_named_define(name, "").map_err(|e| e.to_string())?;
                    }
                }
                keys.push(key);
            }
        }
    }
    Ok(keys)
}

/// Index of a module pair. The low bits select the projection and the
/// program's defines. The upper half selects a baked paint layout.
#[must_use]
pub fn variant(key: &ShaderKey) -> Option<u32> {
    if key.has_extra_defines() {
        return None;
    }
    let projection = key.projection();
    let mut index = u32::from(projection.is_globe()) | (u32::from(projection.stands()) << 1);
    for (i, name) in key.program().variant_defines().into_iter().enumerate() {
        if key.includes(Variants::Defined(name)) {
            index |= 1u32.checked_shl(2 + u32::try_from(i).ok()?)?;
        }
    }
    if !specializes(key.program()) {
        index |= key.uniform_mask() << 16;
    }
    Some(index)
}

/// Write SPIR-V 1.0 for a stage without specialization constants.
pub fn write(stage: Stage, module: &Module, flags: spv::WriterFlags) -> Result<Vec<u32>, String> {
    let options = spv::Options {
        lang_version: (1, 0),
        // The shaders write no fragment depth.
        flags: flags | spv::WriterFlags::LABEL_VARYINGS,
        // No checks added around loops, indexes and integer divisions.
        force_loop_bounding: false,
        emit_int_div_checks: false,
        ..spv::Options::default()
    };
    let pipeline_options =
        spv::PipelineOptions { shader_stage: crate::naga_stage(stage), entry_point: "main".to_owned() };
    spv::write_vec(&module.module, &module.info, &options, Some(&pipeline_options))
        .map_err(|error| format!("{error:?}"))
}
