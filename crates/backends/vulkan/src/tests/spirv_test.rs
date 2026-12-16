use mln_builtins::shaders::{every_program, projection_variants};
use mln_gfx::shaders::program::Program;
use mln_gfx::shaders::source::GlslSource;
use mln_glsl::variants::variants;
use mln_glsl::{Module, Stage};
use naga::{Expression, SampleLevel};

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
