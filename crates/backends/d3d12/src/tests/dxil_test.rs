use mln_builtins::shaders::{every_program, projection_variants};
use mln_gfx::shaders::program::Stage;

use crate::ShaderCompiler;

/// The first bytes of a DXIL container.
const DXIL_MAGIC: &[u8] = b"DXBC";

/// A compiler without the disk cache, so that every program compiles.
fn compiler() -> ShaderCompiler {
    mln_gfx::disk_cache::set_directory(None);
    ShaderCompiler::new().unwrap_or_else(|error| panic!("{error}: put DXC's dxcompiler.dll on the DLL search path"))
}

#[test]
fn every_program_compiles_to_dxil() {
    let compiler = compiler();
    let mut failures = Vec::new();
    for program in every_program() {
        for &projection in projection_variants(program) {
            let per_vertex = program.variant_key([], projection);
            let mut keys = vec![per_vertex.clone(), program.variant_key(program.properties, projection)];
            keys.extend(program.properties.iter().map(|property| program.variant_key([property], projection)));
            for name in program.variant_defines() {
                keys.push(per_vertex.clone().with_named_define(name, "").unwrap());
            }
            for key in keys {
                match compiler.compile(&key) {
                    Ok(compiled) => {
                        assert!(compiled.vertex.starts_with(DXIL_MAGIC));
                        assert!(compiled.fragment.starts_with(DXIL_MAGIC));
                    }
                    Err(error) => {
                        failures.push(format!("{} {projection:?} {:?}: {error}", program.name, key.define_values()));
                        break;
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

#[test]
fn host_shaders_accept_hlsl_2018_vector_conditionals() {
    let source = r"
        float4 overlay(float4 color : COLOR) : SV_Target {
            return color > 0.5 ? color : 0.0;
        }
    ";
    let dxil = compiler().compile_hlsl(Stage::Fragment, source, "overlay").expect("HLSL 2018 overlay");
    assert!(dxil.starts_with(DXIL_MAGIC));
}

// What a compiler compiles is in the disk cache, which the compilers of the
// next process load the same DXIL from, and a damaged entry compiles again.
#[test]
fn dxil_is_kept_in_the_disk_cache() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    mln_gfx::disk_cache::set_directory(Some(dir.path().to_owned()));
    let source = "float4 main(uint id : SV_VertexID) : SV_Position { return float4(id, 0, 0, 1); }";
    let compile = || {
        ShaderCompiler::new()
            .and_then(|compiler| compiler.compile_hlsl(Stage::Vertex, source, "main"))
            .expect("the DXIL")
    };
    let entries = || -> Vec<_> {
        std::fs::read_dir(dir.path().join("d3d12"))
            .expect("the cache's directory")
            .map(|entry| entry.expect("an entry").path())
            .collect()
    };
    let compiled = compile();
    assert!(compiled.starts_with(DXIL_MAGIC));
    let [entry] = &entries()[..] else { panic!("one entry: {:?}", entries()) };
    assert_eq!(compile(), compiled, "loaded");

    std::fs::write(entry, b"damaged").expect("the damaged entry");
    assert_eq!(compile(), compiled, "compiled again");
    assert_ne!(std::fs::read(entry).expect("the entry"), b"damaged");
}
