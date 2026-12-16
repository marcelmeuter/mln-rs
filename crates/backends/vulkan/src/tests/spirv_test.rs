use mln_builtins::shaders::{every_program, map_programs, projection_variants};
use mln_gfx::gpu::ShaderKey;
use mln_gfx::shaders::program::Program;
use mln_gfx::shaders::source::GlslSource;
use mln_glsl::variants::variants;
use mln_glsl::{Module, Stage, vulkan};
use naga::{Expression, SampleLevel};

use crate::offline;
use crate::shaders::{compile_program, compose};

/// Every program the renderer draws with that has GLSL, with its GLSL.
fn programs() -> impl Iterator<Item = (&'static Program, &'static GlslSource)> {
    every_program().filter_map(|program| Some((program, program.sources.glsl?)))
}

/// The first word of a SPIR-V module.
const SPIRV_MAGIC: u32 = 0x0723_0203;

// Every stage compiles to a SPIR-V module, with every property per vertex,
// every property as a uniform, and each property alone as a uniform, in both
// projections.
#[test]
fn every_program_compiles_to_spirv() {
    let mut failures = Vec::new();
    let mut compiled = 0;
    for (program, source) in programs() {
        for variant in variants(program, projection_variants(program), true) {
            for stage in [Stage::Vertex, Stage::Fragment] {
                let at = format!("{} ({}, {stage:?})", program.name, variant.name);
                match compose(source, program, stage, &variant.defines)
                    .and_then(|composed| compile_program(stage, &composed))
                {
                    Ok(compiled_stage) if compiled_stage.spirv.first() == Some(&SPIRV_MAGIC) => compiled += 1,
                    Ok(_) => failures.push(format!("{at}: no SPIR-V")),
                    Err(error) => failures.push(format!("{at}:\n{error}")),
                }
            }
        }
    }
    assert!(failures.is_empty(), "{} of {} stages failed:\n{}", failures.len(), compiled + failures.len(), {
        failures.join("\n\n")
    });
}

// Every fragment stage samples with an explicit LOD bias, as Adreno 6xx
// drivers can lose the device on implicit-LOD sampling.
#[test]
fn fragment_stages_sample_with_an_explicit_lod_bias() {
    let mut failures = Vec::new();
    for (program, source) in programs() {
        for variant in variants(program, projection_variants(program), true) {
            let at = format!("{} ({})", program.name, variant.name);
            let module = match compose(source, program, Stage::Fragment, &variant.defines)
                .and_then(|composed| Module::parse(Stage::Fragment, &composed))
            {
                Ok(module) => module.module,
                Err(error) => {
                    failures.push(format!("{at}:\n{error}"));
                    continue;
                }
            };
            let functions = module.functions.iter().map(|(_, function)| function);
            let implicit = functions.chain(module.entry_points.iter().map(|entry| &entry.function)).any(|function| {
                function.expressions.iter().any(|(_, expression)| {
                    matches!(expression, Expression::ImageSample { level: SampleLevel::Auto, .. })
                })
            });
            if implicit {
                failures.push(format!("{at}: samples with an implicit LOD"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

#[test]
fn every_map_variant_has_current_spirv() {
    for program in map_programs().filter(|p| p.sources.glsl.is_some()) {
        let mut indices = std::collections::BTreeSet::new();
        for key in vulkan::variants(program, projection_variants(program)).unwrap() {
            assert!(indices.insert(vulkan::variant(&key).unwrap()), "duplicate variant {key:?}");
            let pair = offline::load(&key).unwrap();
            let Some(stages) = pair.as_ref() else { panic!("{key:?} needs mise run generate:spirv") };
            check_stage(program.name, &stages.vertex);
            check_stage(program.name, &stages.fragment);
        }
    }
}

// Check the optimized instructions as well as the plugin compiler's IR.
// The header is five words. Each instruction starts with its size and opcode.
fn check_stage(name: &str, words: &[u32]) {
    assert_eq!(words[0], SPIRV_MAGIC, "{name}");
    assert_eq!(words[1], 0x0001_0000, "{name} requires newer SPIR-V");
    let mut instructions = &words[5..];
    while let Some(&first) = instructions.first() {
        let count = (first >> 16) as usize;
        assert_ne!(count, 0);
        let (instruction, rest) = instructions.split_at(count);
        let opcode = first & 0xffff;
        // Only capabilities guaranteed by Vulkan 1.0. A new feature
        // needs a corresponding device check before we can use it.
        if opcode == spirv::Op::Capability as u32 {
            let capability = instruction[1];
            assert!(
                [spirv::Capability::Shader, spirv::Capability::ImageQuery, spirv::Capability::Sampled1D]
                    .iter()
                    .any(|&allowed| capability == allowed as u32),
                "{name} requires capability {capability}"
            );
        }
        if opcode == spirv::Op::Extension as u32 {
            let bytes: Vec<_> = instruction[1..].iter().copied().flat_map(u32::to_le_bytes).collect();
            let extension = std::ffi::CStr::from_bytes_until_nul(&bytes).unwrap();
            assert_eq!(extension, c"SPV_KHR_storage_buffer_storage_class", "{name}");
        }
        if opcode == spirv::Op::ImageSampleImplicitLod as u32 {
            let operands = instruction.get(5).copied().unwrap_or_default();
            assert_ne!(operands & spirv::ImageOperands::BIAS.bits(), 0, "{name} samples without a bias");
        }
        instructions = rest;
    }
}

#[test]
fn paint_choices_specialize_the_same_modules_in_property_order() {
    let program = map_programs().find(|p| vulkan::specializes(p) && p.sources.glsl.is_some()).unwrap();
    let key = ShaderKey::new(program);
    let mixed = program.variant_key([&program.properties[0], &program.properties[2]], key.projection());
    assert_eq!(key.uniform_mask(), 0);
    assert_eq!(mixed.uniform_mask(), 0b101);
    let stages = offline::load(&mixed).unwrap();
    assert!(stages.is_some());
    assert!(std::sync::Arc::ptr_eq(&stages, &offline::load(&key).unwrap()));
}

#[test]
fn a_plugin_cannot_select_a_builtin_by_name() {
    let program = map_programs().find(|p| p.sources.glsl.is_some()).unwrap();
    let mut sources = program.sources;
    sources.glsl = Some(&GlslSource { vertex: "void main() {}", fragment: "void main() {}" });
    let plugin = Box::leak(Box::new(Program { sources, ..*program }));
    let key = ShaderKey::new(plugin);
    assert!(offline::load(&key).unwrap().is_none());
    let extra = ShaderKey::new(program).with_named_define("PLUGIN", "1").unwrap();
    assert!(offline::load(&extra).unwrap().is_none());
}
